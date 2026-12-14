//! # memoria-distill
//!
//! 自动记忆提取与蒸馏引擎：
//! - 借鉴 OpenViking：Session → Case → Trajectory → Experience → Memory Candidate；
//! - 借鉴 Mem0：结合已有记忆执行 ADD / UPDATE / DELETE / NOOP / CONFLICT 提议；
//! - 确定性优先：只在明确工程状态跃迁（Fail → Pass、DTS 闭环、Review 修复）时提取高价值记忆。

pub mod conflict;
pub mod llm;
pub mod skill;
pub mod transcript;

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use memoria_context::{extract_error_codes, extract_symbols};
use memoria_core::text::tokenize_for_query;
use memoria_core::util::content_hash;
use memoria_core::{
    AgentEvent, EventType, LifecycleState, MemoryDraft, MemoryType, MemoryUnit, Pool, SourceKind,
    TrustLevel,
};
use serde::{Deserialize, Serialize};

/// 记忆提取操作提议（模型或规则提议，正式变更由治理层校验）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DistillOp {
    Add,
    Update,
    Delete,
    Noop,
    Conflict,
}

/// 一次具体问题及解决过程（Case）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseRecord {
    pub session_id: String,
    pub repo_id: Option<String>,
    pub failure_summary: String,
    pub changed_files: Vec<String>,
    pub solution_hint: Option<String>,
    pub error_codes: Vec<String>,
    pub symbols: Vec<String>,
    pub verified_by_pass: bool,
    pub event_ids: Vec<String>,
    pub started_at: DateTime<Utc>,
    pub resolved_at: DateTime<Utc>,
}

/// 问题与解法双重指纹（设计文档 6.5）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprints {
    pub problem: String,
    pub root_cause: String,
    pub solution: String,
}

/// 提取出的候选记忆提议。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistillProposal {
    pub operation: DistillOp,
    /// UPDATE / CONFLICT 时指向已有记忆 ID。
    pub target_memory_id: Option<String>,
    pub draft: MemoryDraft,
    pub fingerprints: Fingerprints,
    pub confidence: f64,
    pub reason: String,
}

/// 记忆提取器抽象：默认提供 [`RuleExtractor`]，后续可接入 LLM Extractor。
pub trait MemoryExtractor: Send + Sync {
    fn extract(&self, events: &[AgentEvent], existing: &[MemoryUnit]) -> Vec<DistillProposal>;
}

/// 确定性规则提取器：识别 Fail → Change → Pass、DTSResolved、PRReviewed 等工程状态跃迁。
#[derive(Debug, Default)]
pub struct RuleExtractor;

impl RuleExtractor {
    pub fn new() -> Self {
        Self
    }

    fn detect_cases(events: &[AgentEvent]) -> Vec<CaseRecord> {
        let mut cases = Vec::new();
        let mut pending_fail: Option<(DateTime<Utc>, String, Vec<String>, Vec<String>)> = None;
        let mut changed_files: Vec<String> = Vec::new();
        let mut symbols: Vec<String> = Vec::new();

        for ev in events {
            match ev.event_type {
                EventType::TestCompleted | EventType::ToolCompleted => {
                    let output = ev
                        .payload_str("stderr")
                        .or_else(|| ev.payload_str("output"))
                        .or_else(|| ev.payload_str("error"))
                        .or_else(|| ev.payload_str("message"))
                        .unwrap_or("");
                    match ev.outcome_passed() {
                        Some(false) => {
                            let codes = extract_error_codes(output);
                            let summary = first_meaningful_line(output)
                                .unwrap_or_else(|| format!("{} 执行失败", ev.event_type.as_str()));
                            pending_fail = Some((
                                ev.timestamp,
                                summary,
                                codes,
                                vec![ev.event_id.clone()],
                            ));
                            changed_files.clear();
                            symbols.clear();
                        }
                        Some(true) => {
                            if let Some((started_at, failure_summary, error_codes, mut event_ids)) =
                                pending_fail.take()
                            {
                                event_ids.push(ev.event_id.clone());
                                cases.push(CaseRecord {
                                    session_id: ev.session_id.clone(),
                                    repo_id: ev.repo_id.clone(),
                                    failure_summary,
                                    changed_files: changed_files.clone(),
                                    solution_hint: ev
                                        .payload_str("solution")
                                        .map(|s| s.trim().to_string())
                                        .filter(|s| !s.is_empty()),
                                    error_codes,
                                    symbols: symbols.clone(),
                                    verified_by_pass: true,
                                    event_ids,
                                    started_at,
                                    resolved_at: ev.timestamp,
                                });
                                changed_files.clear();
                                symbols.clear();
                            }
                        }
                        None => {}
                    }
                }
                EventType::FileChanged => {
                    if let Some(p) = ev.payload_str("path").or_else(|| ev.payload_str("filePath")) {
                        if !changed_files.contains(&p.to_string()) {
                            changed_files.push(p.to_string());
                        }
                    }
                    if let Some(diff) = ev.payload_str("diff") {
                        for s in extract_symbols(diff) {
                            if !symbols.contains(&s) {
                                symbols.push(s);
                            }
                        }
                    }
                    if let Some((_, _, _, ref mut ids)) = pending_fail {
                        ids.push(ev.event_id.clone());
                    }
                }
                EventType::DTSResolved => {
                    let problem = ev
                        .payload_str("problem")
                        .or_else(|| ev.payload_str("title"))
                        .unwrap_or("缺陷修复")
                        .to_string();
                    let codes = extract_error_codes(&problem);
                    cases.push(CaseRecord {
                        session_id: ev.session_id.clone(),
                        repo_id: ev.repo_id.clone(),
                        failure_summary: problem,
                        changed_files: ev
                            .payload_str("path")
                            .map(|p| vec![p.to_string()])
                            .unwrap_or_default(),
                        solution_hint: ev
                            .payload_str("solution")
                            .or_else(|| ev.payload_str("fix"))
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty()),
                        error_codes: codes,
                        symbols: Vec::new(),
                        verified_by_pass: true,
                        event_ids: vec![ev.event_id.clone()],
                        started_at: ev.timestamp,
                        resolved_at: ev.timestamp,
                    });
                }
                _ => {}
            }
        }
        cases
    }
}

impl MemoryExtractor for RuleExtractor {
    fn extract(&self, events: &[AgentEvent], existing: &[MemoryUnit]) -> Vec<DistillProposal> {
        let cases = Self::detect_cases(events);
        let mut out = Vec::new();

        for c in cases {
            // 宁缺毋滥：若既没有改动文件也没有明确解法说明，绝不生成“经过修改并验证通过”的空壳排障记忆
            let Some(solution) = (if let Some(hint) = &c.solution_hint {
                Some(hint.clone())
            } else if !c.changed_files.is_empty() {
                Some(format!(
                    "通过修改 {} 解决并重新验证通过。",
                    c.changed_files.iter().take(4).cloned().collect::<Vec<_>>().join("、")
                ))
            } else {
                None
            }) else {
                continue;
            };
            let title = if !c.error_codes.is_empty() {
                format!("排障：{}（{}）", c.error_codes[0], truncate(&c.failure_summary, 40))
            } else {
                format!("排障：{}", truncate(&c.failure_summary, 52))
            };
            let pool = if c.repo_id.is_some() {
                Pool::L1Repo
            } else {
                Pool::L1Personal
            };
            let draft = MemoryDraft {
                pool: Some(pool),
                memory_type: Some(MemoryType::Troubleshooting),
                title,
                problem: c.failure_summary.clone(),
                root_cause: None,
                solution,
                anti_pattern: None,
                applicability: Vec::new(),
                limitations: Vec::new(),
                tags: vec!["auto-distilled".into()],
                repo_id: c.repo_id.clone(),
                path_globs: c.changed_files.clone(),
                symbols: c.symbols.clone(),
                error_codes: c.error_codes.clone(),
                tech_stack: Vec::new(),
                trust: Some(if c.verified_by_pass {
                    TrustLevel::Observed
                } else {
                    TrustLevel::Unverified
                }),
                priority: None,
                source_kind: Some(SourceKind::Trajectory),
                evidence_refs: c.event_ids.clone(),
                state: Some(LifecycleState::Candidate),
            };

            let fingerprints = Fingerprints {
                problem: content_hash(&draft.problem)[..16].to_string(),
                root_cause: content_hash(draft.root_cause.as_deref().unwrap_or(""))[..16].to_string(),
                solution: content_hash(&draft.solution)[..16].to_string(),
            };

            let (op, target, reason) = decide_dedup(&draft, existing);
            out.push(DistillProposal {
                operation: op,
                target_memory_id: target,
                draft,
                fingerprints,
                confidence: if c.verified_by_pass { 0.8 } else { 0.45 },
                reason,
            });
        }
        out
    }
}

/// 借鉴 Mem0 的去重决策：完全一致 → NOOP；高度相似 → UPDATE；否则 → ADD。
pub(crate) fn decide_dedup(draft: &MemoryDraft, existing: &[MemoryUnit]) -> (DistillOp, Option<String>, String) {
    let draft_tokens: HashSet<String> = tokenize_for_query(&format!("{} {}", draft.title, draft.problem))
        .into_iter()
        .collect();
    if draft_tokens.is_empty() {
        return (DistillOp::Noop, None, "内容过短，跳过".into());
    }

    let mut best: Option<(&MemoryUnit, f64)> = None;
    for m in existing {
        if m.scope.repo_id != draft.repo_id {
            continue;
        }
        let m_tokens: HashSet<String> = tokenize_for_query(&format!("{} {}", m.title, m.problem))
            .into_iter()
            .collect();
        let inter = draft_tokens.intersection(&m_tokens).count() as f64;
        let union = draft_tokens.union(&m_tokens).count().max(1) as f64;
        let jaccard = inter / union;
        if best.map(|(_, s)| jaccard > s).unwrap_or(true) {
            best = Some((m, jaccard));
        }
    }

    if let Some((m, sim)) = best {
        if sim >= 0.85 {
            return (
                DistillOp::Noop,
                Some(m.id.clone()),
                format!("与已有记忆 {} 高度重复（相似度 {:.2}）", m.id, sim),
            );
        }
        if sim >= 0.55 {
            return (
                DistillOp::Update,
                Some(m.id.clone()),
                format!("与已有记忆 {} 问题相似（相似度 {:.2}），建议合并补充", m.id, sim),
            );
        }
    }

    (DistillOp::Add, None, "检测到 Fail → Pass 工程状态跃迁，新增候选记忆".into())
}

fn first_meaningful_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && l.len() >= 4)
        .map(|l| truncate(l, 200))
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::util::new_id;
    use serde_json::json;

    fn ev(et: EventType, payload: serde_json::Value) -> AgentEvent {
        AgentEvent {
            event_id: new_id(),
            user_id: "u1".into(),
            team_id: None,
            repo_id: Some("repo-1".into()),
            session_id: "s1".into(),
            task_id: None,
            agent_type: "claude-code".into(),
            event_type: et,
            timestamp: Utc::now(),
            payload,
        }
    }

    #[test]
    fn detects_fail_change_pass_transition() {
        let events = vec![
            ev(
                EventType::TestCompleted,
                json!({ "status": "FAIL", "stderr": "error[E0382]: borrow of moved value `conn`" }),
            ),
            ev(
                EventType::FileChanged,
                json!({ "path": "src/db.rs", "diff": "+pub fn release_conn(c: &Conn) {}" }),
            ),
            ev(EventType::TestCompleted, json!({ "status": "PASS" })),
        ];
        let proposals = RuleExtractor::new().extract(&events, &[]);
        assert_eq!(proposals.len(), 1);
        assert_eq!(proposals[0].operation, DistillOp::Add);
        assert!(proposals[0].draft.error_codes.contains(&"E0382".to_string()));
        assert!(proposals[0].draft.symbols.contains(&"release_conn".to_string()));
        assert_eq!(proposals[0].draft.trust, Some(TrustLevel::Observed));
    }

    #[test]
    fn skips_duplicate_memory() {
        let events = vec![
            ev(
                EventType::TestCompleted,
                json!({ "status": "FAIL", "stderr": "error[E0382]: borrow of moved value" }),
            ),
            ev(
                EventType::FileChanged,
                json!({ "path": "src/main.rs", "diff": "+let sid = session_id.clone();" }),
            ),
            ev(EventType::TestCompleted, json!({ "status": "PASS" })),
        ];
        let first = RuleExtractor::new().extract(&events, &[]);
        assert_eq!(first.len(), 1);
        let existing = first[0].draft.clone().into_unit("u1").unwrap();
        let second = RuleExtractor::new().extract(&events, &[existing]);
        assert_eq!(second[0].operation, DistillOp::Noop);
    }

    #[test]
    fn drops_empty_shell_without_concrete_fix() {
        let events = vec![
            ev(
                EventType::TestCompleted,
                json!({ "status": "FAIL", "stderr": "CommandNotFoundException: node not found" }),
            ),
            ev(EventType::TestCompleted, json!({ "status": "PASS" })),
        ];
        let proposals = RuleExtractor::new().extract(&events, &[]);
        assert!(proposals.is_empty());
    }
}
