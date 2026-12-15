//! # memoria-storage
//!
//! 知微本地持久化层：SQLite + FTS5 + 向量 BLOB + Outbox。
//!
//! 实现 [`memoria_retrieval::MemoryCorpus`]，确保查询阶段执行 user_id 隔离。

pub mod enterprise;
pub mod postgres;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use memoria_core::text::tokenize_for_index;
use memoria_core::util::new_id;
use memoria_core::{
    AgentEvent, EvidenceRecord, LifecycleState, MemoryRelation, MemoryType, MemoryUnit, Pool,
    RelationKind,
};
use memoria_embedding::{bytes_to_vec, vec_to_bytes};
use memoria_retrieval::{CorpusError, MemoryCorpus};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const INIT_SQL: &str = include_str!("../../../migrations/sqlite/0001_init.sql");

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("lock poisoned")]
    Poisoned,
}

pub type StorageResult<T> = Result<T, StorageError>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryFilter {
    pub pool: Option<Pool>,
    pub repo_id: Option<String>,
    pub memory_type: Option<MemoryType>,
    pub state: Option<LifecycleState>,
    pub query: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryVersionSnapshot {
    pub memory_id: String,
    pub version: i64,
    pub body: MemoryUnit,
    pub changed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionRecord {
    pub id: String,
    pub memory_id: String,
    pub user_id: String,
    pub target_pool: Pool,
    pub status: String,
    pub report: serde_json::Value,
    pub package: serde_json::Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardStats {
    pub l1_personal_count: i64,
    pub l1_repo_count: i64,
    pub new_this_week: i64,
    pub hits_this_week: i64,
    pub pending_promotions: i64,
    pub l0_events_count: i64,
    pub vector_count: i64,
    pub db_size_bytes: u64,
    pub effective_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxItem {
    pub id: String,
    pub kind: String,
    pub payload: serde_json::Value,
    pub status: String,
    pub attempts: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub session_id: String,
    pub repo_id: Option<String>,
    pub agent_type: String,
    pub event_count: i64,
    pub distilled: bool,
    pub started_at: String,
    pub ended_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanCheckpoint {
    pub source: String,
    pub session_id: String,
    pub content_hash: String,
    /// `"llm"` 或 `"rule"`
    pub engine: String,
    pub proposal_count: i64,
    pub scanned_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanCheckpointStats {
    pub total_scanned: i64,
    pub llm_scanned: i64,
    pub rule_scanned: i64,
}

/// 线程安全的本地 SQLite 存储封装。
#[derive(Clone)]
pub struct LocalStore {
    conn: Arc<Mutex<Connection>>,
    path: Option<PathBuf>,
}

impl LocalStore {
    pub fn open(path: impl AsRef<Path>) -> StorageResult<Self> {
        let p = path.as_ref().to_path_buf();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&p)?;
        Self::init_conn(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: Some(p),
        })
    }

    pub fn open_in_memory() -> StorageResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_conn(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: None,
        })
    }

    fn init_conn(conn: &Connection) -> StorageResult<()> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.execute_batch(INIT_SQL)?;
        Ok(())
    }

    pub fn db_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn lock(&self) -> StorageResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| StorageError::Poisoned)
    }

    // ==================== L0 Events ====================

    pub fn insert_event(&self, ev: &AgentEvent) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR IGNORE INTO l0_events
             (event_id, user_id, team_id, repo_id, session_id, task_id, agent_type, event_type, ts, payload, distilled)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0)",
            params![
                ev.event_id,
                ev.user_id,
                ev.team_id,
                ev.repo_id,
                ev.session_id,
                ev.task_id,
                ev.agent_type,
                ev.event_type.as_str(),
                ev.timestamp.to_rfc3339(),
                serde_json::to_string(&ev.payload)?,
            ],
        )?;
        Ok(())
    }

    pub fn list_session_events(&self, session_id: &str) -> StorageResult<Vec<AgentEvent>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT event_id, user_id, team_id, repo_id, session_id, task_id, agent_type, event_type, ts, payload
             FROM l0_events WHERE session_id = ?1 ORDER BY ts ASC",
        )?;
        let rows = stmt.query_map(params![session_id], |r| {
            let et_str: String = r.get(7)?;
            let ts_str: String = r.get(8)?;
            let payload_str: String = r.get(9)?;
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                et_str,
                ts_str,
                payload_str,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (event_id, user_id, team_id, repo_id, session_id, task_id, agent_type, et_str, ts_str, payload_str) = row?;
            let Ok(event_type) = et_str.parse() else { continue };
            let timestamp = DateTime::parse_from_rfc3339(&ts_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let payload = serde_json::from_str(&payload_str).unwrap_or(serde_json::Value::Null);
            out.push(AgentEvent {
                event_id,
                user_id,
                team_id,
                repo_id,
                session_id,
                task_id,
                agent_type,
                event_type,
                timestamp,
                payload,
            });
        }
        Ok(out)
    }

    pub fn mark_session_distilled(&self, session_id: &str) -> StorageResult<usize> {
        let conn = self.lock()?;
        let n = conn.execute(
            "UPDATE l0_events SET distilled = 1 WHERE session_id = ?1",
            params![session_id],
        )?;
        Ok(n)
    }

    pub fn list_sessions(&self, user_id: &str, limit: usize) -> StorageResult<Vec<SessionSummary>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT session_id, MAX(repo_id), MAX(agent_type), COUNT(*), MIN(distilled), MIN(ts), MAX(ts)
             FROM l0_events
             WHERE user_id = ?1
             GROUP BY session_id
             ORDER BY MAX(ts) DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![user_id, limit as i64], |r| {
            Ok(SessionSummary {
                session_id: r.get(0)?,
                repo_id: r.get(1)?,
                agent_type: r.get(2)?,
                event_count: r.get(3)?,
                distilled: r.get::<_, i64>(4)? != 0,
                started_at: r.get(5)?,
                ended_at: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn purge_old_events(&self, older_than_days: i64) -> StorageResult<usize> {
        let cutoff = (Utc::now() - Duration::days(older_than_days.max(0))).to_rfc3339();
        let conn = self.lock()?;
        let n = conn.execute("DELETE FROM l0_events WHERE ts < ?1", params![cutoff])?;
        Ok(n)
    }

    // ==================== L1 Memories ====================

    pub fn upsert_memory(&self, m: &MemoryUnit) -> StorageResult<()> {
        let conn = self.lock()?;
        let body = serde_json::to_string(m)?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO l1_memories
             (id, user_id, repo_id, pool, memory_type, state, trust, priority, title, content_hash, version, hit_count, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
                repo_id = excluded.repo_id,
                pool = excluded.pool,
                memory_type = excluded.memory_type,
                state = excluded.state,
                trust = excluded.trust,
                priority = excluded.priority,
                title = excluded.title,
                content_hash = excluded.content_hash,
                version = excluded.version,
                hit_count = excluded.hit_count,
                body = excluded.body,
                updated_at = excluded.updated_at",
            params![
                m.id,
                m.scope.user_id,
                m.scope.repo_id,
                m.pool.as_str(),
                m.memory_type.as_str(),
                m.state.as_str(),
                m.trust.as_str(),
                m.priority.as_str(),
                m.title,
                m.content_hash,
                m.version,
                m.hit_count,
                body,
                m.created_at.to_rfc3339(),
                m.updated_at.to_rfc3339(),
            ],
        )?;
        // 版本快照
        tx.execute(
            "INSERT OR REPLACE INTO memory_versions (memory_id, version, body, changed_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![m.id, m.version, body, m.updated_at.to_rfc3339()],
        )?;
        // FTS5 预分词索引
        let tokens = tokenize_for_index(&m.index_text()).join(" ");
        tx.execute("DELETE FROM memory_fts WHERE memory_id = ?1", params![m.id])?;
        tx.execute(
            "INSERT INTO memory_fts (memory_id, user_id, tokens) VALUES (?1, ?2, ?3)",
            params![m.id, m.scope.user_id, tokens],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_memory(&self, user_id: &str, id: &str) -> StorageResult<Option<MemoryUnit>> {
        let conn = self.lock()?;
        let body: Option<String> = conn
            .query_row(
                "SELECT body FROM l1_memories WHERE id = ?1 AND user_id = ?2",
                params![id, user_id],
                |r| r.get(0),
            )
            .optional()?;
        match body {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn find_by_content_hash(&self, user_id: &str, hash: &str) -> StorageResult<Option<MemoryUnit>> {
        let conn = self.lock()?;
        let body: Option<String> = conn
            .query_row(
                "SELECT body FROM l1_memories WHERE user_id = ?1 AND content_hash = ?2 AND state <> 'ARCHIVED' LIMIT 1",
                params![user_id, hash],
                |r| r.get(0),
            )
            .optional()?;
        match body {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn list_memories(&self, user_id: &str, filter: &MemoryFilter) -> StorageResult<Vec<MemoryUnit>> {
        let conn = self.lock()?;
        let mut sql = String::from("SELECT body FROM l1_memories WHERE user_id = ?1");
        let mut binds: Vec<rusqlite::types::Value> = vec![user_id.to_string().into()];

        if let Some(pool) = filter.pool {
            sql.push_str(&format!(" AND pool = ?{}", binds.len() + 1));
            binds.push(pool.as_str().to_string().into());
        }
        if let Some(repo) = &filter.repo_id {
            sql.push_str(&format!(" AND repo_id = ?{}", binds.len() + 1));
            binds.push(repo.clone().into());
        }
        if let Some(mt) = filter.memory_type {
            sql.push_str(&format!(" AND memory_type = ?{}", binds.len() + 1));
            binds.push(mt.as_str().to_string().into());
        }
        if let Some(st) = filter.state {
            sql.push_str(&format!(" AND state = ?{}", binds.len() + 1));
            binds.push(st.as_str().to_string().into());
        } else {
            sql.push_str(" AND state <> 'ARCHIVED'");
        }
        if let Some(q) = filter.query.as_deref().filter(|s| !s.trim().is_empty()) {
            let pat = format!("%{}%", q.trim());
            sql.push_str(&format!(" AND (title LIKE ?{0} OR body LIKE ?{0})", binds.len() + 1));
            binds.push(pat.into());
        }
        sql.push_str(" ORDER BY updated_at DESC");
        let limit = filter.limit.unwrap_or(200).min(1000) as i64;
        let offset = filter.offset.unwrap_or(0) as i64;
        sql.push_str(&format!(" LIMIT ?{} OFFSET ?{}", binds.len() + 1, binds.len() + 2));
        binds.push(limit.into());
        binds.push(offset.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(binds.iter()), |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row?)?);
        }
        Ok(out)
    }

    pub fn delete_memory(&self, user_id: &str, id: &str) -> StorageResult<bool> {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let n = tx.execute(
            "DELETE FROM l1_memories WHERE id = ?1 AND user_id = ?2",
            params![id, user_id],
        )?;
        if n > 0 {
            tx.execute("DELETE FROM memory_fts WHERE memory_id = ?1", params![id])?;
            tx.execute("DELETE FROM embedding_vectors WHERE memory_id = ?1", params![id])?;
            tx.execute("DELETE FROM local_evidence WHERE memory_id = ?1", params![id])?;
            tx.execute("DELETE FROM memory_relations WHERE from_id = ?1 OR to_id = ?1", params![id])?;
        }
        tx.commit()?;
        Ok(n > 0)
    }

    pub fn list_versions(&self, memory_id: &str) -> StorageResult<Vec<MemoryVersionSnapshot>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT version, body, changed_at FROM memory_versions WHERE memory_id = ?1 ORDER BY version DESC",
        )?;
        let rows = stmt.query_map(params![memory_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (version, body_str, ts_str) = r?;
            let body: MemoryUnit = serde_json::from_str(&body_str)?;
            let changed_at = DateTime::parse_from_rfc3339(&ts_str)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(MemoryVersionSnapshot {
                memory_id: memory_id.to_string(),
                version,
                body,
                changed_at,
            });
        }
        Ok(out)
    }

    pub fn record_hits(&self, user_id: &str, ids: &[String]) -> StorageResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let now = Utc::now();
        for id in ids {
            if let Some(mut m) = self.get_memory(user_id, id)? {
                m.hit_count += 1;
                m.last_hit_at = Some(now);
                self.upsert_memory(&m)?;
            }
        }
        Ok(())
    }

    /// P1：记录正/负反馈并在触发阈值时执行确定性自动熔断（Quarantine Circuit Breaker）。
    ///
    /// 返回 `(更新后的记忆, 是否触发了自动熔断)`。
    pub fn record_feedback(
        &self,
        user_id: &str,
        id: &str,
        positive: bool,
        reason: &str,
    ) -> StorageResult<Option<(MemoryUnit, bool)>> {
        let Some(mut m) = self.get_memory(user_id, id)? else {
            return Ok(None);
        };
        if positive {
            m.positive_feedback += 1;
        } else {
            m.negative_feedback += 1;
        }
        let mut quarantined = false;
        if !positive
            && m.negative_feedback >= 3
            && m.negative_feedback > m.positive_feedback * 2
            && m.trust != memoria_core::TrustLevel::Authoritative
            && m.priority != memoria_core::Priority::P0
        {
            if let Ok(next) = m.state.transition(LifecycleState::Quarantined) {
                let from = m.state;
                m.state = next;
                quarantined = true;
                let _ = self.log_lifecycle(
                    &m.id,
                    Some(from),
                    next,
                    &format!("auto-quarantined by feedback circuit breaker: {reason}"),
                );
            }
        }
        m.updated_at = Utc::now();
        self.upsert_memory(&m)?;
        Ok(Some((m, quarantined)))
    }

    /// 提取同一会话中所有 `MemoryInjected` 事件关联的记忆 ID，供隐式效果归因使用。
    pub fn session_injected_memory_ids(&self, session_id: &str) -> StorageResult<Vec<String>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT payload FROM l0_events WHERE session_id = ?1 AND event_type = 'MemoryInjected'",
        )?;
        let rows = stmt.query_map(params![session_id], |r| r.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for r in rows {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&r?) {
                if let Some(arr) = v.get("memoryIds").and_then(|a| a.as_array()) {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            if !ids.contains(&s.to_string()) {
                                ids.push(s.to_string());
                            }
                        }
                    }
                }
            }
        }
        Ok(ids)
    }

    // ==================== Evidence & Relations ====================

    pub fn add_evidence(&self, ev: &EvidenceRecord) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO local_evidence (id, memory_id, source_type, status, body, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                ev.id,
                ev.memory_id,
                ev.source_type.as_str(),
                ev.verification_status.as_str(),
                serde_json::to_string(ev)?,
                ev.created_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_evidence(&self, memory_id: &str) -> StorageResult<Vec<EvidenceRecord>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT body FROM local_evidence WHERE memory_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![memory_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }

    pub fn add_relation(&self, rel: &MemoryRelation) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR IGNORE INTO memory_relations (id, from_id, to_id, kind, evidence_ref, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                rel.id,
                rel.from_id,
                rel.to_id,
                rel.kind.as_str(),
                rel.evidence_ref,
                rel.created_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn has_unresolved_conflict(&self, memory_id: &str) -> StorageResult<bool> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM memory_relations WHERE kind = 'CONTRADICTS' AND (from_id = ?1 OR to_id = ?1)",
            params![memory_id],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    // ==================== Embedding Vectors ====================

    pub fn upsert_vector(
        &self,
        user_id: &str,
        memory_id: &str,
        namespace: &str,
        content_hash: &str,
        vector: &[f32],
    ) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO embedding_vectors (memory_id, namespace, user_id, dim, vector, content_hash, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(memory_id, namespace) DO UPDATE SET
                dim = excluded.dim,
                vector = excluded.vector,
                content_hash = excluded.content_hash,
                updated_at = excluded.updated_at",
            params![
                memory_id,
                namespace,
                user_id,
                vector.len() as i64,
                vec_to_bytes(vector),
                content_hash,
                Utc::now().to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn vector_count(&self, user_id: &str, namespace: Option<&str>) -> StorageResult<i64> {
        let conn = self.lock()?;
        let n = match namespace {
            Some(ns) => conn.query_row(
                "SELECT COUNT(*) FROM embedding_vectors WHERE user_id = ?1 AND namespace = ?2",
                params![user_id, ns],
                |r| r.get(0),
            )?,
            None => conn.query_row(
                "SELECT COUNT(*) FROM embedding_vectors WHERE user_id = ?1",
                params![user_id],
                |r| r.get(0),
            )?,
        };
        Ok(n)
    }

    // ==================== Promotions & Outbox ====================

    pub fn save_promotion(&self, rec: &PromotionRecord) -> StorageResult<()> {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO promotion_candidates (id, memory_id, user_id, target_pool, status, report, package, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                status = excluded.status,
                report = excluded.report,
                package = excluded.package,
                updated_at = excluded.updated_at",
            params![
                rec.id,
                rec.memory_id,
                rec.user_id,
                rec.target_pool.as_str(),
                rec.status,
                serde_json::to_string(&rec.report)?,
                serde_json::to_string(&rec.package)?,
                rec.created_at.to_rfc3339(),
                rec.updated_at.to_rfc3339(),
            ],
        )?;
        // 写入持久化 Outbox（服务端不可达时保留重试）
        tx.execute(
            "INSERT OR IGNORE INTO event_outbox (id, kind, payload, status, attempts, created_at)
             VALUES (?1, 'PROMOTION_SUBMIT', ?2, 'PENDING', 0, ?3)",
            params![
                rec.id,
                serde_json::to_string(&rec.package)?,
                rec.created_at.to_rfc3339(),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_promotions(&self, user_id: &str) -> StorageResult<Vec<PromotionRecord>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, memory_id, user_id, target_pool, status, report, package, created_at, updated_at
             FROM promotion_candidates WHERE user_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, memory_id, user_id, tp, status, report_s, pkg_s, c_s, u_s) = r?;
            let target_pool = tp.parse().unwrap_or(Pool::L2Repo);
            let created_at = DateTime::parse_from_rfc3339(&c_s)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            let updated_at = DateTime::parse_from_rfc3339(&u_s)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(PromotionRecord {
                id,
                memory_id,
                user_id,
                target_pool,
                status,
                report: serde_json::from_str(&report_s).unwrap_or(serde_json::Value::Null),
                package: serde_json::from_str(&pkg_s).unwrap_or(serde_json::Value::Null),
                created_at,
                updated_at,
            });
        }
        Ok(out)
    }

    pub fn pending_outbox(&self) -> StorageResult<Vec<OutboxItem>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, kind, payload, status, attempts, created_at FROM event_outbox WHERE status = 'PENDING' ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, kind, p, status, attempts, c_s) = r?;
            let created_at = DateTime::parse_from_rfc3339(&c_s)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(OutboxItem {
                id,
                kind,
                payload: serde_json::from_str(&p).unwrap_or(serde_json::Value::Null),
                status,
                attempts,
                created_at,
            });
        }
        Ok(out)
    }

    /// 查询已到重试时间的 PENDING Outbox 任务（指数退避）。
    pub fn due_outbox(&self) -> StorageResult<Vec<OutboxItem>> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, kind, payload, status, attempts, created_at FROM event_outbox
             WHERE status = 'PENDING' AND (next_attempt_at IS NULL OR next_attempt_at <= ?1)
             ORDER BY created_at ASC LIMIT 20",
        )?;
        let rows = stmt.query_map(params![now], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, kind, p, status, attempts, c_s) = r?;
            let created_at = DateTime::parse_from_rfc3339(&c_s)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(OutboxItem {
                id,
                kind,
                payload: serde_json::from_str(&p).unwrap_or(serde_json::Value::Null),
                status,
                attempts,
                created_at,
            });
        }
        Ok(out)
    }

    pub fn mark_outbox_sent(&self, id: &str) -> StorageResult<()> {
        let conn = self.lock()?;
        let now = Utc::now().to_rfc3339();
        conn.execute("UPDATE event_outbox SET status = 'SENT' WHERE id = ?1", params![id])?;
        conn.execute(
            "UPDATE promotion_candidates SET status = 'SUBMITTED', updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        Ok(())
    }

    pub fn mark_outbox_retry(&self, id: &str, attempts: i64, err: &str) -> StorageResult<()> {
        let conn = self.lock()?;
        // 指数退避：15s, 30s, 60s, 120s, 240s；超过 6 次进入死信队列 (DEAD)
        if attempts >= 6 {
            conn.execute(
                "UPDATE event_outbox SET status = 'DEAD', attempts = ?1, last_error = ?2 WHERE id = ?3",
                params![attempts, err, id],
            )?;
            conn.execute(
                "UPDATE promotion_candidates SET status = 'FAILED', updated_at = ?1 WHERE id = ?2",
                params![Utc::now().to_rfc3339(), id],
            )?;
        } else {
            let backoff_secs = 15i64 * (1i64 << (attempts.saturating_sub(1).min(5)));
            let next = (Utc::now() + Duration::seconds(backoff_secs)).to_rfc3339();
            conn.execute(
                "UPDATE event_outbox SET attempts = ?1, next_attempt_at = ?2, last_error = ?3 WHERE id = ?4",
                params![attempts, next, err, id],
            )?;
        }
        Ok(())
    }

    // ==================== Observability & Dashboard ====================

    pub fn log_retrieval(
        &self,
        trace_id: &str,
        user_id: &str,
        repo_id: Option<&str>,
        query: &str,
        hit_ids: &[String],
        tokens: usize,
        latency_ms: f64,
        source: &str,
    ) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO retrieval_log
             (trace_id, user_id, repo_id, query, hit_ids, tokens, latency_ms, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                trace_id,
                user_id,
                repo_id,
                query,
                serde_json::to_string(hit_ids)?,
                tokens as i64,
                latency_ms,
                source,
                Utc::now().to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn get_scan_checkpoint(
        &self,
        source: &str,
        session_id: &str,
    ) -> StorageResult<Option<ScanCheckpoint>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT source, session_id, content_hash, engine, proposal_count, scanned_at
                 FROM scan_checkpoints WHERE source = ?1 AND session_id = ?2",
                params![source, session_id],
                |r| {
                    Ok(ScanCheckpoint {
                        source: r.get(0)?,
                        session_id: r.get(1)?,
                        content_hash: r.get(2)?,
                        engine: r.get(3)?,
                        proposal_count: r.get(4)?,
                        scanned_at: r.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_scan_checkpoint(&self, cp: &ScanCheckpoint) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO scan_checkpoints (source, session_id, content_hash, engine, proposal_count, scanned_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(source, session_id) DO UPDATE SET
               content_hash = excluded.content_hash,
               engine = excluded.engine,
               proposal_count = excluded.proposal_count,
               scanned_at = excluded.scanned_at",
            params![
                cp.source,
                cp.session_id,
                cp.content_hash,
                cp.engine,
                cp.proposal_count,
                cp.scanned_at,
            ],
        )?;
        Ok(())
    }

    pub fn scan_checkpoint_stats(&self) -> StorageResult<ScanCheckpointStats> {
        let conn = self.lock()?;
        let total_scanned: i64 =
            conn.query_row("SELECT COUNT(*) FROM scan_checkpoints", [], |r| r.get(0))?;
        let llm_scanned: i64 = conn.query_row(
            "SELECT COUNT(*) FROM scan_checkpoints WHERE engine = 'llm'",
            [],
            |r| r.get(0),
        )?;
        let rule_scanned = total_scanned.saturating_sub(llm_scanned);
        Ok(ScanCheckpointStats {
            total_scanned,
            llm_scanned,
            rule_scanned,
        })
    }

    pub fn clear_scan_checkpoints(&self, only_rule: bool) -> StorageResult<usize> {
        let conn = self.lock()?;
        let n = if only_rule {
            conn.execute("DELETE FROM scan_checkpoints WHERE engine <> 'llm'", [])?
        } else {
            conn.execute("DELETE FROM scan_checkpoints", [])?
        };
        Ok(n)
    }

    pub fn log_lifecycle(
        &self,
        memory_id: &str,
        from: Option<LifecycleState>,
        to: LifecycleState,
        reason: &str,
    ) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO lifecycle_events (id, memory_id, from_state, to_state, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                new_id(),
                memory_id,
                from.map(|s| s.as_str()),
                to.as_str(),
                reason,
                Utc::now().to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn dashboard_stats(&self, user_id: &str) -> StorageResult<DashboardStats> {
        let conn = self.lock()?;
        let week_ago = (Utc::now() - Duration::days(7)).to_rfc3339();

        let l1_personal_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM l1_memories WHERE user_id = ?1 AND pool = 'L1-Personal' AND state <> 'ARCHIVED'",
            params![user_id],
            |r| r.get(0),
        )?;
        let l1_repo_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM l1_memories WHERE user_id = ?1 AND pool = 'L1-Repo' AND state <> 'ARCHIVED'",
            params![user_id],
            |r| r.get(0),
        )?;
        let new_this_week: i64 = conn.query_row(
            "SELECT COUNT(*) FROM l1_memories WHERE user_id = ?1 AND created_at >= ?2 AND state <> 'ARCHIVED'",
            params![user_id, week_ago],
            |r| r.get(0),
        )?;
        let hits_this_week: i64 = conn.query_row(
            "SELECT COUNT(*) FROM retrieval_log WHERE user_id = ?1 AND created_at >= ?2 AND hit_ids <> '[]'",
            params![user_id, week_ago],
            |r| r.get(0),
        )?;
        let total_queries_week: i64 = conn.query_row(
            "SELECT COUNT(*) FROM retrieval_log WHERE user_id = ?1 AND created_at >= ?2",
            params![user_id, week_ago],
            |r| r.get(0),
        )?;
        let pending_promotions: i64 = conn.query_row(
            "SELECT COUNT(*) FROM promotion_candidates WHERE user_id = ?1 AND status IN ('PENDING', 'QUEUED')",
            params![user_id],
            |r| r.get(0),
        )?;
        let l0_events_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM l0_events WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )?;
        let vector_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM embedding_vectors WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )?;
        let db_size_bytes = self
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0);
        let effective_rate = if total_queries_week == 0 {
            0.0
        } else {
            hits_this_week as f64 / total_queries_week as f64
        };

        Ok(DashboardStats {
            l1_personal_count,
            l1_repo_count,
            new_this_week,
            hits_this_week,
            pending_promotions,
            l0_events_count,
            vector_count,
            db_size_bytes,
            effective_rate,
        })
    }

    pub fn export_all(&self, user_id: &str) -> StorageResult<Vec<MemoryUnit>> {
        self.list_memories(
            user_id,
            &MemoryFilter {
                limit: Some(10_000),
                ..Default::default()
            },
        )
    }

    pub fn get_meta(&self, key: &str) -> StorageResult<Option<String>> {
        let conn = self.lock()?;
        conn.query_row("SELECT value FROM sync_metadata WHERE key = ?1", params![key], |r| r.get(0))
            .optional()
            .map_err(Into::into)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO sync_metadata (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

impl MemoryCorpus for LocalStore {
    fn visible_memories(&self, user_id: &str) -> Result<Vec<MemoryUnit>, CorpusError> {
        let conn = self.lock().map_err(|e| CorpusError(e.to_string()))?;
        let mut stmt = conn
            .prepare("SELECT body FROM l1_memories WHERE user_id = ?1 AND state <> 'ARCHIVED'")
            .map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(params![user_id], |r| r.get::<_, String>(0))
            .map_err(|e| CorpusError(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            let s = r.map_err(|e| CorpusError(e.to_string()))?;
            let m: MemoryUnit = serde_json::from_str(&s).map_err(|e| CorpusError(e.to_string()))?;
            out.push(m);
        }
        Ok(out)
    }

    fn bm25_search(
        &self,
        user_id: &str,
        tokens: &[String],
        limit: usize,
    ) -> Result<Vec<(String, f64)>, CorpusError> {
        if tokens.is_empty() {
            return Ok(Vec::new());
        }
        // FTS5 OR 查询，避免单字或引号注入语法错误
        let fts_query = tokens
            .iter()
            .filter(|t| !t.is_empty())
            .take(32)
            .map(|t| format!("\"{}\"", t.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" OR ");
        if fts_query.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.lock().map_err(|e| CorpusError(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT memory_id, bm25(memory_fts) AS rank
                 FROM memory_fts
                 WHERE user_id = ?1 AND memory_fts MATCH ?2
                 ORDER BY rank ASC
                 LIMIT ?3",
            )
            .map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(params![user_id, fts_query, limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            })
            .map_err(|e| CorpusError(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, rank) = r.map_err(|e| CorpusError(e.to_string()))?;
            // FTS5 bm25 越小越相关（通常为负），转为正分
            out.push((id, -rank));
        }
        Ok(out)
    }

    fn vectors(&self, user_id: &str, namespace: &str) -> Result<HashMap<String, Vec<f32>>, CorpusError> {
        let conn = self.lock().map_err(|e| CorpusError(e.to_string()))?;
        let mut stmt = conn
            .prepare("SELECT memory_id, vector FROM embedding_vectors WHERE user_id = ?1 AND namespace = ?2")
            .map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(params![user_id, namespace], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| CorpusError(e.to_string()))?;
        let mut map = HashMap::new();
        for r in rows {
            let (id, blob) = r.map_err(|e| CorpusError(e.to_string()))?;
            map.insert(id, bytes_to_vec(&blob));
        }
        Ok(map)
    }

    fn relations_among(&self, ids: &[String]) -> Result<Vec<MemoryRelation>, CorpusError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.lock().map_err(|e| CorpusError(e.to_string()))?;
        let placeholders = (1..=ids.len())
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!(
            "SELECT id, from_id, to_id, kind, evidence_ref, created_at
             FROM memory_relations
             WHERE from_id IN ({placeholders}) OR to_id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(ids.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| CorpusError(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, from_id, to_id, kind_s, evidence_ref, ts_s) =
                r.map_err(|e| CorpusError(e.to_string()))?;
            let Ok(kind) = kind_s.parse::<RelationKind>() else { continue };
            let created_at = DateTime::parse_from_rfc3339(&ts_s)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            out.push(MemoryRelation {
                id,
                from_id,
                to_id,
                kind,
                evidence_ref,
                created_at,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::MemoryDraft;
    use memoria_embedding::EmbeddingWorker;
    use memoria_retrieval::{RetrievalContext, RetrievalEngine};

    #[test]
    fn crud_and_hybrid_retrieval() {
        let store = LocalStore::open_in_memory().unwrap();
        let worker = EmbeddingWorker::builtin(true);
        let ns = worker.info().namespace();

        let m1 = MemoryDraft {
            title: "HikariPool 连接池耗尽".into(),
            problem: "高并发下获取数据库连接超时".into(),
            solution: "使用 try-with-resources 确保连接关闭".into(),
            repo_id: Some("repo-a".into()),
            error_codes: vec!["SQLTransientConnectionException".into()],
            tech_stack: vec!["spring-boot@3".into()],
            ..Default::default()
        }
        .into_unit("u1")
        .unwrap();
        store.upsert_memory(&m1).unwrap();
        let v1 = worker.embed_one(&m1.canonical_text()).unwrap();
        store.upsert_vector("u1", &m1.id, &ns, &m1.content_hash, &v1).unwrap();

        let m2 = MemoryDraft {
            title: "Rust 借用检查 E0382".into(),
            problem: "borrow of moved value".into(),
            solution: "传递引用或实现 Clone".into(),
            pool: Some(Pool::L1Personal),
            error_codes: vec!["E0382".into()],
            ..Default::default()
        }
        .into_unit("u1")
        .unwrap();
        store.upsert_memory(&m2).unwrap();
        let v2 = worker.embed_one(&m2.canonical_text()).unwrap();
        store.upsert_vector("u1", &m2.id, &ns, &m2.content_hash, &v2).unwrap();

        let engine = RetrievalEngine::new(&store, Some(&worker));
        let res = engine
            .retrieve(
                "u1",
                &RetrievalContext {
                    query: "数据库连接池超时".into(),
                    repo_id: Some("repo-a".into()),
                    tech_stack: vec!["spring-boot@3.2".into()],
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(res.items.len(), 1);
        assert_eq!(res.items[0].memory.id, m1.id);
        assert!(res.injection.contains("<memoria-context"));

        // 仓库隔离：不同仓库不应命中 repo-a 的 L1-Repo 记忆
        let other_repo = engine
            .retrieve(
                "u1",
                &RetrievalContext {
                    query: "数据库连接池超时".into(),
                    repo_id: Some("repo-b".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(other_repo.items.is_empty());
        assert!(other_repo.filtered.iter().any(|f| f.stage == "SCOPE"));
    }

    #[test]
    fn scan_checkpoints_roundtrip_and_selective_clear() {
        let store = LocalStore::open_in_memory().unwrap();
        store
            .upsert_scan_checkpoint(&ScanCheckpoint {
                source: "OpenCode".into(),
                session_id: "s1".into(),
                content_hash: "h1".into(),
                engine: "rule".into(),
                proposal_count: 1,
                scanned_at: Utc::now().to_rfc3339(),
            })
            .unwrap();
        store
            .upsert_scan_checkpoint(&ScanCheckpoint {
                source: "OpenCode".into(),
                session_id: "s2".into(),
                content_hash: "h2".into(),
                engine: "llm".into(),
                proposal_count: 3,
                scanned_at: Utc::now().to_rfc3339(),
            })
            .unwrap();
        let st = store.scan_checkpoint_stats().unwrap();
        assert_eq!(st.total_scanned, 2);
        assert_eq!(st.llm_scanned, 1);
        assert_eq!(st.rule_scanned, 1);

        let cleared = store.clear_scan_checkpoints(true).unwrap();
        assert_eq!(cleared, 1);
        assert!(store.get_scan_checkpoint("OpenCode", "s1").unwrap().is_none());
        assert!(store.get_scan_checkpoint("OpenCode", "s2").unwrap().is_some());
    }
}
