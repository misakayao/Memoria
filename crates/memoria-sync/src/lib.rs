//! # memoria-sync
//!
//! 本地 Daemon 与企业服务端之间的同步与联合检索协议。
//!
//! 原则：仅同步经过筛选、脱敏和授权的结构化 `PromotionPackage`，不同步原始 L0 和完整 L1。

use std::time::Duration;

use chrono::{DateTime, Utc};
use memoria_core::text::tokenize_for_query;
use memoria_core::util::content_hash;
use memoria_core::{EvidenceSource, MemoryType, MemoryUnit, Pool, VerificationStatus};
use memoria_retrieval::RetrievalContext;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("remote server not configured")]
    NotConfigured,
    #[error("remote request failed: {0}")]
    Transport(String),
    #[error("invalid response: {0}")]
    Decode(String),
}

/// 脱敏后的证据摘要（不包含个人原始轨迹）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedEvidence {
    pub source_type: EvidenceSource,
    pub source_id: String,
    pub task_id: String,
    pub independence_key: String,
    pub verification_status: VerificationStatus,
    #[serde(default)]
    pub summary: Option<String>,
}

/// 标准化晋升包协议（幂等提交）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromotionPackage {
    /// 幂等事件 ID（通常为本地 promotion_candidates.id）。
    pub idempotency_key: String,
    pub source_memory_id: String,
    pub source_pool: Pool,
    pub target_pool: Pool,
    pub organization_id: String,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub repo_id: Option<String>,
    pub memory_type: MemoryType,
    pub title: String,
    pub problem: String,
    #[serde(default)]
    pub root_cause: Option<String>,
    pub solution: String,
    #[serde(default)]
    pub anti_pattern: Option<String>,
    #[serde(default)]
    pub applicability: Vec<String>,
    #[serde(default)]
    pub limitations: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub path_globs: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub error_codes: Vec<String>,
    #[serde(default)]
    pub tech_stack: Vec<String>,
    pub content_hash: String,
    pub version: i64,
    /// 问题指纹 + 解法指纹，用于服务端共识聚类。
    pub problem_fingerprint: String,
    pub solution_fingerprint: String,
    pub contributor_hash: String,
    #[serde(default)]
    pub evidences: Vec<SanitizedEvidence>,
    pub submitted_at: DateTime<Utc>,
}

/// 基于规范化关键词生成稳定的问题/解法聚类指纹（设计文档 6.5）。
pub fn cluster_fingerprint(text: &str) -> String {
    let mut toks = tokenize_for_query(text);
    toks.sort();
    toks.dedup();
    let key = toks.into_iter().take(12).collect::<Vec<_>>().join(" ");
    content_hash(&key)[..16].to_string()
}

/// 双重聚类键：只有问题与解法同时一致才归入同一共识簇。
pub fn dual_cluster_key(problem: &str, solution: &str) -> String {
    format!("{}:{}", cluster_fingerprint(problem), cluster_fingerprint(solution))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRetrieveRequest {
    pub organization_id: String,
    #[serde(default)]
    pub team_id: Option<String>,
    pub context: RetrievalContext,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHit {
    pub memory: MemoryUnit,
    pub score: f64,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteRetrieveResponse {
    pub trace_id: String,
    pub hits: Vec<RemoteHit>,
    pub latency_ms: f64,
}

/// 面向企业服务端的 HTTP 客户端（短超时，便于 Daemon 在故障时自动降级 L1）。
#[derive(Debug, Clone)]
pub struct RemoteClient {
    base_url: String,
    bearer_token: String,
    timeout: Duration,
}

impl RemoteClient {
    pub fn new(base_url: impl Into<String>, bearer_token: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            bearer_token: bearer_token.into(),
            timeout: Duration::from_millis(800),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout_connect(self.timeout)
            .timeout(self.timeout * 2)
            .build()
    }

    pub fn health(&self) -> Result<bool, SyncError> {
        let resp = self
            .agent()
            .get(&format!("{}/health", self.base_url))
            .call()
            .map_err(|e| SyncError::Transport(e.to_string()))?;
        Ok(resp.status() == 200)
    }

    pub fn submit_promotion(&self, pkg: &PromotionPackage) -> Result<serde_json::Value, SyncError> {
        let resp = self
            .agent()
            .post(&format!("{}/api/v1/promotions", self.base_url))
            .set("Authorization", &format!("Bearer {}", self.bearer_token))
            .send_json(serde_json::to_value(pkg).map_err(|e| SyncError::Decode(e.to_string()))?)
            .map_err(|e| SyncError::Transport(e.to_string()))?;
        resp.into_json()
            .map_err(|e| SyncError::Decode(e.to_string()))
    }

    pub fn retrieve(&self, req: &RemoteRetrieveRequest) -> Result<RemoteRetrieveResponse, SyncError> {
        let resp = self
            .agent()
            .post(&format!("{}/api/v1/retrieve", self.base_url))
            .set("Authorization", &format!("Bearer {}", self.bearer_token))
            .send_json(serde_json::to_value(req).map_err(|e| SyncError::Decode(e.to_string()))?)
            .map_err(|e| SyncError::Transport(e.to_string()))?;
        resp.into_json()
            .map_err(|e| SyncError::Decode(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_cluster_matches_reordered_terms() {
        let a = dual_cluster_key("HikariPool 连接池 超时", "finally 关闭连接");
        let b = dual_cluster_key("连接池 超时 HikariPool", "关闭连接 finally");
        let c = dual_cluster_key("HikariPool 连接池 超时", "增大连接池大小");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }
}
