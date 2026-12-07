//! 组织策略继承：Platform → Organization → Team → Repository。
//!
//! 子级可以收紧规则（例如更高门槛、更小 Token Budget、开启强制审批），但不能放宽上级强制约束。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::ScopeKind;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyDocument {
    pub id: String,
    pub scope_kind: ScopeKind,
    pub scope_id: String,
    pub version: i64,
    #[serde(default)]
    pub min_contributors_l1_to_l2: Option<usize>,
    #[serde(default)]
    pub min_repos_l2_repo_to_team: Option<usize>,
    #[serde(default)]
    pub min_teams_l2_to_l3: Option<usize>,
    #[serde(default)]
    pub dlp_enabled: Option<bool>,
    #[serde(default)]
    pub require_owner_approval_high_risk: Option<bool>,
    #[serde(default)]
    pub canary_ratio: Option<f64>,
    #[serde(default)]
    pub max_token_budget: Option<usize>,
    #[serde(default)]
    pub allow_cross_team_sharing: Option<bool>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectivePolicy {
    pub min_contributors_l1_to_l2: usize,
    pub min_repos_l2_repo_to_team: usize,
    pub min_teams_l2_to_l3: usize,
    pub dlp_enabled: bool,
    pub require_owner_approval_high_risk: bool,
    pub canary_ratio: f64,
    pub max_token_budget: usize,
    pub allow_cross_team_sharing: bool,
}

impl Default for EffectivePolicy {
    fn default() -> Self {
        Self {
            min_contributors_l1_to_l2: 2,
            min_repos_l2_repo_to_team: 2,
            min_teams_l2_to_l3: 3,
            dlp_enabled: true,
            require_owner_approval_high_risk: true,
            canary_ratio: 0.15,
            max_token_budget: 2048,
            allow_cross_team_sharing: true,
        }
    }
}

/// 按 Platform → Org → Team → Repo 顺序合并策略：子级只能收紧，不能放宽安全底线。
pub fn resolve_policy(chain: &[PolicyDocument]) -> EffectivePolicy {
    let mut eff = EffectivePolicy::default();
    for doc in chain {
        if let Some(v) = doc.min_contributors_l1_to_l2 {
            eff.min_contributors_l1_to_l2 = eff.min_contributors_l1_to_l2.max(v);
        }
        if let Some(v) = doc.min_repos_l2_repo_to_team {
            eff.min_repos_l2_repo_to_team = eff.min_repos_l2_repo_to_team.max(v);
        }
        if let Some(v) = doc.min_teams_l2_to_l3 {
            eff.min_teams_l2_to_l3 = eff.min_teams_l2_to_l3.max(v);
        }
        if let Some(true) = doc.dlp_enabled {
            eff.dlp_enabled = true;
        }
        if let Some(true) = doc.require_owner_approval_high_risk {
            eff.require_owner_approval_high_risk = true;
        }
        if let Some(v) = doc.canary_ratio {
            eff.canary_ratio = v.clamp(0.05, 1.0);
        }
        if let Some(v) = doc.max_token_budget {
            eff.max_token_budget = eff.max_token_budget.min(v.max(256));
        }
        if let Some(false) = doc.allow_cross_team_sharing {
            eff.allow_cross_team_sharing = false;
        }
    }
    eff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_can_tighten_but_not_relax() {
        let org = PolicyDocument {
            id: "p1".into(),
            scope_kind: ScopeKind::Organization,
            scope_id: "org-1".into(),
            version: 1,
            min_contributors_l1_to_l2: Some(3),
            min_repos_l2_repo_to_team: None,
            min_teams_l2_to_l3: None,
            dlp_enabled: Some(true),
            require_owner_approval_high_risk: Some(true),
            canary_ratio: Some(0.2),
            max_token_budget: Some(2048),
            allow_cross_team_sharing: Some(false),
            updated_at: Utc::now(),
        };
        let team = PolicyDocument {
            id: "p2".into(),
            scope_kind: ScopeKind::Team,
            scope_id: "t1".into(),
            version: 1,
            min_contributors_l1_to_l2: Some(1), // 试图放宽，应被忽略
            min_repos_l2_repo_to_team: Some(3), // 收紧，生效
            min_teams_l2_to_l3: None,
            dlp_enabled: Some(false), // 试图关闭 DLP，应被忽略
            require_owner_approval_high_risk: None,
            canary_ratio: Some(0.1),
            max_token_budget: Some(1536), // 收紧，生效
            allow_cross_team_sharing: Some(true), // 试图放宽，应被忽略
            updated_at: Utc::now(),
        };
        let eff = resolve_policy(&[org, team]);
        assert_eq!(eff.min_contributors_l1_to_l2, 3);
        assert_eq!(eff.min_repos_l2_repo_to_team, 3);
        assert!(eff.dlp_enabled);
        assert_eq!(eff.max_token_budget, 1536);
        assert!(!eff.allow_cross_team_sharing);
    }
}
