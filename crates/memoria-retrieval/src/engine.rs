//! 检索引擎：多路召回 → RRF → 过滤 → 冲突裁决 → Token Budget。

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use chrono::Utc;
use memoria_core::text::{tokenize_for_index, tokenize_for_query};
use memoria_core::util::{estimate_tokens, new_id};
use memoria_core::{MemoryRelation, MemoryUnit, Pool, RelationKind};
use memoria_embedding::{cosine, EmbeddingWorker, Reranker};
use memoria_governance::{memory_value, resolve_conflicts, ConflictOutcome, Contender};
use serde::Serialize;
use thiserror::Error;

use crate::assemble::{footer, header, render_injection, render_memory, Zone};
use crate::context::RetrievalContext;
use crate::exact::{exact_score, version_conflict};
use crate::fusion::rrf_fuse;

#[derive(Debug, Error)]
#[error("corpus error: {0}")]
pub struct CorpusError(pub String);

/// 记忆语料抽象，由存储层实现。实现方必须只返回当前用户可见的数据（ACL 下推）。
pub trait MemoryCorpus {
    /// 当前用户全部未归档的 L1 记忆。
    fn visible_memories(&self, user_id: &str) -> Result<Vec<MemoryUnit>, CorpusError>;
    /// BM25 检索（返回 id 与分数，分数越大越相关）。
    fn bm25_search(
        &self,
        user_id: &str,
        tokens: &[String],
        limit: usize,
    ) -> Result<Vec<(String, f64)>, CorpusError>;
    /// 指定向量命名空间下的全部向量。
    fn vectors(&self, user_id: &str, namespace: &str) -> Result<HashMap<String, Vec<f32>>, CorpusError>;
    /// 给定记忆之间的关系。
    fn relations_among(&self, ids: &[String]) -> Result<Vec<MemoryRelation>, CorpusError>;
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievalConfig {
    pub rrf_k: f64,
    pub default_top_k: usize,
    pub default_token_budget: usize,
    pub channel_limit: usize,
    /// BM25 命中的最小查询词覆盖率（拒答阈值）
    pub min_bm25_coverage: f64,
    /// Dense 命中的最小余弦相似度（拒答阈值）
    pub min_dense_similarity: f32,
}

impl Default for RetrievalConfig {
    fn default() -> Self {
        Self {
            rrf_k: 60.0,
            default_top_k: 8,
            default_token_budget: 2048,
            channel_limit: 50,
            min_bm25_coverage: 0.34,
            min_dense_similarity: 0.45,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelHit {
    pub id: String,
    pub title: String,
    pub rank: usize,
    pub score: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FusedHit {
    pub id: String,
    pub title: String,
    pub pool: Pool,
    pub rrf: f64,
    pub exact_rank: Option<usize>,
    pub bm25_rank: Option<usize>,
    pub dense_rank: Option<usize>,
    pub value: f64,
    pub final_score: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilteredHit {
    pub id: String,
    pub title: String,
    pub stage: &'static str,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackedMemory {
    pub memory: MemoryUnit,
    pub score: f64,
    pub zone: Zone,
    pub tokens: usize,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Channels {
    pub exact: Vec<ChannelHit>,
    pub bm25: Vec<ChannelHit>,
    pub dense: Vec<ChannelHit>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievalResult {
    pub trace_id: String,
    pub query_tokens: Vec<String>,
    pub channels: Channels,
    pub fused: Vec<FusedHit>,
    pub filtered: Vec<FilteredHit>,
    pub conflicts: Vec<ConflictOutcome>,
    pub items: Vec<PackedMemory>,
    pub injection: String,
    pub tokens_used: usize,
    pub token_budget: usize,
    pub dense_enabled: bool,
    pub embedding_namespace: Option<String>,
    pub degraded: Vec<String>,
    pub latency_ms: f64,
}

pub struct RetrievalEngine<'a> {
    corpus: &'a dyn MemoryCorpus,
    embedder: Option<&'a EmbeddingWorker>,
    reranker: Option<&'a dyn Reranker>,
    config: RetrievalConfig,
}

impl<'a> RetrievalEngine<'a> {
    pub fn new(corpus: &'a dyn MemoryCorpus, embedder: Option<&'a EmbeddingWorker>) -> Self {
        Self {
            corpus,
            embedder,
            reranker: None,
            config: RetrievalConfig::default(),
        }
    }

    pub fn with_reranker(mut self, reranker: Option<&'a dyn Reranker>) -> Self {
        self.reranker = reranker;
        self
    }

    pub fn with_config(mut self, config: RetrievalConfig) -> Self {
        self.config = config;
        self
    }

    pub fn retrieve(&self, user_id: &str, ctx: &RetrievalContext) -> Result<RetrievalResult, CorpusError> {
        let started = Instant::now();
        let cfg = &self.config;
        let now = Utc::now();
        let top_k = ctx.top_k.unwrap_or(cfg.default_top_k).clamp(1, 50);
        let budget = ctx.token_budget.unwrap_or(cfg.default_token_budget).clamp(128, 16384);
        let mut degraded = Vec::new();

        let all = self.corpus.visible_memories(user_id)?;
        let by_id: HashMap<&str, &MemoryUnit> = all.iter().map(|m| (m.id.as_str(), m)).collect();
        let title_of = |id: &str| by_id.get(id).map(|m| m.title.clone()).unwrap_or_default();

        let query_text = ctx.query_text();
        let query_tokens = tokenize_for_query(&query_text);

        // ---------- Exact ----------
        let mut exact: Vec<(String, f64, Vec<String>)> = all
            .iter()
            .filter_map(|m| {
                let (s, r) = exact_score(m, ctx);
                (s > 0.0).then(|| (m.id.clone(), s, r))
            })
            .collect();
        exact.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        exact.truncate(cfg.channel_limit);

        // ---------- BM25 ----------
        let bm25: Vec<(String, f64)> = if query_tokens.is_empty() {
            Vec::new()
        } else {
            match self.corpus.bm25_search(user_id, &query_tokens, cfg.channel_limit) {
                Ok(v) => v.into_iter().filter(|(id, _)| by_id.contains_key(id.as_str())).collect(),
                Err(e) => {
                    degraded.push(format!("BM25 检索失败：{}", e.0));
                    Vec::new()
                }
            }
        };

        // ---------- Dense ----------
        let mut dense: Vec<(String, f64)> = Vec::new();
        let mut dense_sim: HashMap<String, f32> = HashMap::new();
        let mut dense_enabled = false;
        let mut namespace = None;
        if let Some(worker) = self.embedder.filter(|w| w.is_enabled()) {
            let ns = worker.info().namespace();
            namespace = Some(ns.clone());
            if !query_text.trim().is_empty() {
                match worker.embed_one(&query_text) {
                    Ok(qv) => {
                        dense_enabled = true;
                        let vectors = self.corpus.vectors(user_id, &ns)?;
                        for (id, v) in vectors {
                            if !by_id.contains_key(id.as_str()) {
                                continue;
                            }
                            let sim = cosine(&qv, &v);
                            dense_sim.insert(id.clone(), sim);
                            if sim > 0.15 {
                                dense.push((id, sim as f64));
                            }
                        }
                        dense.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                        dense.truncate(cfg.channel_limit);
                    }
                    Err(e) => degraded.push(format!("Dense 不可用，已回退 BM25：{e}")),
                }
            }
        } else {
            degraded.push("轻量模式：未启用 Embedding，仅 Exact + BM25".into());
        }

        // ---------- RRF ----------
        let exact_ids: Vec<String> = exact.iter().map(|x| x.0.clone()).collect();
        let bm25_ids: Vec<String> = bm25.iter().map(|x| x.0.clone()).collect();
        let dense_ids: Vec<String> = dense.iter().map(|x| x.0.clone()).collect();
        let fused_raw = rrf_fuse(&[&exact_ids, &bm25_ids, &dense_ids], cfg.rrf_k);

        let exact_reasons: HashMap<&str, &Vec<String>> =
            exact.iter().map(|(id, _, r)| (id.as_str(), r)).collect();
        let query_set: HashSet<&str> = query_tokens.iter().map(|s| s.as_str()).collect();

        let mut fused = Vec::new();
        let mut filtered = Vec::new();
        let mut survivors: Vec<(&MemoryUnit, f64, Vec<String>)> = Vec::new();

        for (id, rrf, ranks) in &fused_raw {
            let Some(m) = by_id.get(id.as_str()).copied() else { continue };
            let value = memory_value(m, m.evidence_refs.len(), now);
            let priority_bonus = (5 - m.priority.rank().min(5)) as f64 * 0.0008;
            let final_score = rrf * (0.6 + 0.4 * value) + priority_bonus;
            fused.push(FusedHit {
                id: id.clone(),
                title: m.title.clone(),
                pool: m.pool,
                rrf: *rrf,
                exact_rank: ranks[0],
                bm25_rank: ranks[1],
                dense_rank: ranks[2],
                value,
                final_score,
            });

            // 作用域 / 状态 / 版本过滤
            let reject = |stage: &'static str, reason: String, filtered: &mut Vec<FilteredHit>| {
                filtered.push(FilteredHit {
                    id: id.clone(),
                    title: m.title.clone(),
                    stage,
                    reason,
                });
            };
            if !m.state.is_retrievable_locally() {
                reject("STATE", format!("状态 {} 不参与召回", m.state), &mut filtered);
                continue;
            }
            if m.is_expired_at(now) {
                reject("STATE", "已过期".into(), &mut filtered);
                continue;
            }
            if m.pool == Pool::L1Repo && m.scope.repo_id.as_deref() != ctx.repo_id.as_deref() {
                reject(
                    "SCOPE",
                    format!(
                        "仓库作用域不匹配（记忆属于 {}，当前 {}）",
                        m.scope.repo_id.as_deref().unwrap_or("-"),
                        ctx.repo_id.as_deref().unwrap_or("无仓库")
                    ),
                    &mut filtered,
                );
                continue;
            }
            if let Some(reason) = version_conflict(&m.scope.tech_stack, &ctx.tech_stack) {
                reject("VERSION", reason, &mut filtered);
                continue;
            }

            // 相关性门限（负样本拒答）
            let mut reasons: Vec<String> = exact_reasons
                .get(id.as_str())
                .map(|r| (*r).clone())
                .unwrap_or_default();
            let exact_hit = ranks[0].is_some();
            let mut bm25_ok = false;
            if ranks[1].is_some() && !query_set.is_empty() {
                let idx: HashSet<String> = tokenize_for_index(&m.index_text()).into_iter().collect();
                let matched: Vec<&str> = query_set.iter().copied().filter(|t| idx.contains(*t)).collect();
                let coverage = matched.len() as f64 / query_set.len() as f64;
                let min_matched = if query_set.len() <= 2 { 1 } else { 2 };
                bm25_ok = coverage >= cfg.min_bm25_coverage && matched.len() >= min_matched;
                if bm25_ok {
                    let mut sample: Vec<&str> = matched.clone();
                    sample.sort();
                    sample.truncate(6);
                    reasons.push(format!("关键词覆盖 {:.0}%（{}）", coverage * 100.0, sample.join(" ")));
                }
            }
            let sim = dense_sim.get(id).copied().unwrap_or(0.0);
            let dense_ok = ranks[2].is_some() && sim >= cfg.min_dense_similarity;
            if dense_ok {
                reasons.push(format!("语义相似度 {sim:.2}"));
            }
            if !(exact_hit || bm25_ok || dense_ok) {
                reject(
                    "RELEVANCE",
                    format!("相关性不足（语义 {sim:.2}，未达拒答阈值）"),
                    &mut filtered,
                );
                continue;
            }
            survivors.push((m, final_score, reasons));
        }

        // ---------- 冲突裁决 ----------
        let ids: Vec<String> = survivors.iter().map(|s| s.0.id.clone()).collect();
        let relations = if ids.is_empty() {
            Vec::new()
        } else {
            self.corpus.relations_among(&ids)?
        };
        let contradicts: Vec<(String, String)> = relations
            .iter()
            .filter(|r| r.kind == RelationKind::Contradicts)
            .map(|r| (r.from_id.clone(), r.to_id.clone()))
            .collect();
        let supersedes: Vec<(String, String)> = relations
            .iter()
            .filter(|r| r.kind == RelationKind::Supersedes)
            .map(|r| (r.from_id.clone(), r.to_id.clone()))
            .collect();
        let contenders: Vec<Contender> = survivors
            .iter()
            .map(|(m, s, _)| Contender { memory: m, score: *s })
            .collect();
        let (kept, conflicts) = resolve_conflicts(&contenders, &contradicts, &supersedes);
        let kept: HashSet<String> = kept.into_iter().collect();
        for c in &conflicts {
            filtered.push(FilteredHit {
                id: c.dropped_id.clone(),
                title: title_of(&c.dropped_id),
                stage: "CONFLICT",
                reason: c.reason.clone(),
            });
        }

        let mut ranked: Vec<(&MemoryUnit, f64, Vec<String>)> =
            survivors.into_iter().filter(|s| kept.contains(&s.0.id)).collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // ---------- 可选 Reranker（Enhanced 模式：对 Top-20 进行二次精排，失败回退 RRF）----------
        if let Some(rr) = self.reranker {
            if ranked.len() > 1 && !query_text.trim().is_empty() {
                let top_n = ranked.len().min(20);
                let docs: Vec<String> = ranked[..top_n]
                    .iter()
                    .map(|(m, _, _)| m.canonical_text())
                    .collect();
                match rr.rerank(&query_text, &docs) {
                    Ok(order) if !order.is_empty() => {
                        let mut reordered = Vec::with_capacity(ranked.len());
                        let mut used_idx = HashSet::new();
                        for (idx, rr_score) in order {
                            if idx < top_n && used_idx.insert(idx) {
                                let (m, old_s, mut r) = ranked[idx].clone();
                                r.push(format!("Reranker 精排 {rr_score:.2}"));
                                reordered.push((m, 0.7 * rr_score + 0.3 * old_s, r));
                            }
                        }
                        for (i, item) in ranked.into_iter().enumerate() {
                            if !used_idx.contains(&i) {
                                reordered.push(item);
                            }
                        }
                        ranked = reordered;
                    }
                    Ok(_) => {}
                    Err(e) => degraded.push(format!("Reranker 不可用，已回退 RRF：{e}")),
                }
            }
        }

        // ---------- Token Budget ----------
        let overhead = estimate_tokens(&header()) + estimate_tokens(&footer());
        let mut used = overhead;
        let mut items: Vec<PackedMemory> = Vec::new();
        for (m, score, reasons) in ranked {
            if items.len() >= top_k {
                filtered.push(FilteredHit {
                    id: m.id.clone(),
                    title: m.title.clone(),
                    stage: "TOP_K",
                    reason: format!("超出 Top-{top_k}"),
                });
                continue;
            }
            let block = render_memory(m);
            let t = estimate_tokens(&block) + 1;
            if used + t > budget {
                filtered.push(FilteredHit {
                    id: m.id.clone(),
                    title: m.title.clone(),
                    stage: "BUDGET",
                    reason: format!("超出 Token 预算（需要 {t}，剩余 {}）", budget.saturating_sub(used)),
                });
                continue;
            }
            used += t;
            items.push(PackedMemory {
                memory: m.clone(),
                score,
                zone: Zone::of(m),
                tokens: t,
                reasons,
            });
        }

        let mut ordered: Vec<&PackedMemory> = items.iter().collect();
        ordered.sort_by(|a, b| {
            a.zone
                .cmp(&b.zone)
                .then(b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal))
        });
        let blocks: Vec<String> = ordered.iter().map(|p| render_memory(&p.memory)).collect();
        let injection = render_injection(&blocks);
        let tokens_used = if items.is_empty() { 0 } else { used };

        let to_hits = |list: &[(String, f64)]| -> Vec<ChannelHit> {
            list.iter()
                .enumerate()
                .map(|(i, (id, s))| ChannelHit {
                    id: id.clone(),
                    title: title_of(id),
                    rank: i + 1,
                    score: *s,
                    reasons: Vec::new(),
                })
                .collect()
        };

        Ok(RetrievalResult {
            trace_id: new_id(),
            query_tokens,
            channels: Channels {
                exact: exact
                    .iter()
                    .enumerate()
                    .map(|(i, (id, s, r))| ChannelHit {
                        id: id.clone(),
                        title: title_of(id),
                        rank: i + 1,
                        score: *s,
                        reasons: r.clone(),
                    })
                    .collect(),
                bm25: to_hits(&bm25),
                dense: to_hits(&dense),
            },
            fused,
            filtered,
            conflicts,
            items,
            injection,
            tokens_used,
            token_budget: budget,
            dense_enabled,
            embedding_namespace: namespace,
            degraded,
            latency_ms: started.elapsed().as_secs_f64() * 1000.0,
        })
    }
}
