//! 记忆关系（借鉴 Graphiti 的时序关系演进）。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RelationKind {
    Supersedes,
    Contradicts,
    Supports,
    DerivedFrom,
    AppliesTo,
}

impl RelationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RelationKind::Supersedes => "SUPERSEDES",
            RelationKind::Contradicts => "CONTRADICTS",
            RelationKind::Supports => "SUPPORTS",
            RelationKind::DerivedFrom => "DERIVED_FROM",
            RelationKind::AppliesTo => "APPLIES_TO",
        }
    }
}

impl FromStr for RelationKind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().as_str() {
            "SUPERSEDES" => Ok(RelationKind::Supersedes),
            "CONTRADICTS" => Ok(RelationKind::Contradicts),
            "SUPPORTS" => Ok(RelationKind::Supports),
            "DERIVED_FROM" => Ok(RelationKind::DerivedFrom),
            "APPLIES_TO" => Ok(RelationKind::AppliesTo),
            _ => Err(format!("unknown relation: {s}")),
        }
    }
}

/// 关系必须关联证据；不能仅凭语义相似认定取代。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRelation {
    pub id: String,
    pub from_id: String,
    pub to_id: String,
    pub kind: RelationKind,
    #[serde(default)]
    pub evidence_ref: Option<String>,
    pub created_at: DateTime<Utc>,
}
