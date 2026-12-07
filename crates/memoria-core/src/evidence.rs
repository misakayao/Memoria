//! 证据记录与独立性。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

use crate::util::content_hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvidenceSource {
    Pr,
    Ci,
    Review,
    Dts,
    Trace,
    Adr,
}

impl EvidenceSource {
    pub fn as_str(self) -> &'static str {
        match self {
            EvidenceSource::Pr => "PR",
            EvidenceSource::Ci => "CI",
            EvidenceSource::Review => "REVIEW",
            EvidenceSource::Dts => "DTS",
            EvidenceSource::Trace => "TRACE",
            EvidenceSource::Adr => "ADR",
        }
    }

    /// 工程验证类证据（相对于单纯的执行轨迹）。
    pub fn is_engineering_validation(self) -> bool {
        !matches!(self, EvidenceSource::Trace)
    }
}

impl FromStr for EvidenceSource {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "PR" => Ok(EvidenceSource::Pr),
            "CI" => Ok(EvidenceSource::Ci),
            "REVIEW" => Ok(EvidenceSource::Review),
            "DTS" => Ok(EvidenceSource::Dts),
            "TRACE" => Ok(EvidenceSource::Trace),
            "ADR" => Ok(EvidenceSource::Adr),
            _ => Err(format!("unknown evidence source: {s}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationStatus {
    Pass,
    Fail,
    Unknown,
}

impl VerificationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            VerificationStatus::Pass => "PASS",
            VerificationStatus::Fail => "FAIL",
            VerificationStatus::Unknown => "UNKNOWN",
        }
    }
}

impl FromStr for VerificationStatus {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "PASS" => Ok(VerificationStatus::Pass),
            "FAIL" => Ok(VerificationStatus::Fail),
            _ => Ok(VerificationStatus::Unknown),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRecord {
    pub id: String,
    pub memory_id: String,
    #[serde(default)]
    pub organization_id: Option<String>,
    #[serde(default)]
    pub team_id: Option<String>,
    #[serde(default)]
    pub repo_id: Option<String>,
    pub contributor_hash: String,
    pub task_id: String,
    pub source_type: EvidenceSource,
    pub source_id: String,
    #[serde(default)]
    pub source_version: Option<String>,
    pub independence_key: String,
    pub verification_status: VerificationStatus,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub verified_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// 独立性键：同一贡献者 + 同一任务（或同一 PR）只算一份。
///
/// - 同一用户、同一任务重复运行 → 相同 key
/// - 同一 PR 多轮修改 → 以 PR 维度合并
pub fn independence_key(
    contributor_hash: &str,
    task_id: &str,
    source_type: EvidenceSource,
    source_id: &str,
) -> String {
    let anchor = match source_type {
        EvidenceSource::Pr | EvidenceSource::Review => format!("pr:{source_id}"),
        _ => format!("task:{task_id}"),
    };
    content_hash(&format!("{contributor_hash}|{anchor}"))[..24].to_string()
}

/// 共享层使用的受控脱敏贡献者标识。
pub fn contributor_hash(user_id: &str, salt: &str) -> String {
    content_hash(&format!("contributor|{salt}|{user_id}"))[..24].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_user_same_task_is_not_independent() {
        let a = independence_key("u1", "t1", EvidenceSource::Ci, "run-1");
        let b = independence_key("u1", "t1", EvidenceSource::Ci, "run-2");
        assert_eq!(a, b);
        let c = independence_key("u2", "t1", EvidenceSource::Ci, "run-3");
        assert_ne!(a, c);
    }

    #[test]
    fn same_pr_rounds_merge() {
        let a = independence_key("u1", "t1", EvidenceSource::Pr, "pr-9");
        let b = independence_key("u1", "t2", EvidenceSource::Pr, "pr-9");
        assert_eq!(a, b);
    }
}
