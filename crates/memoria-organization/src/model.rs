//! Organization / Team / Repository / Membership / RoleBinding / ResourceGrant / AuditLog。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EntityStatus {
    Active,
    Disabled,
}

impl EntityStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            EntityStatus::Active => "ACTIVE",
            EntityStatus::Disabled => "DISABLED",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MembershipStatus {
    Active,
    Invited,
    Revoked,
}

impl MembershipStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MembershipStatus::Active => "ACTIVE",
            MembershipStatus::Invited => "INVITED",
            MembershipStatus::Revoked => "REVOKED",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub status: EntityStatus,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Organization {
    pub id: String,
    pub name: String,
    pub code: String,
    pub status: EntityStatus,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub id: String,
    pub organization_id: String,
    pub name: String,
    pub code: String,
    pub status: EntityStatus,
    pub created_at: DateTime<Utc>,
}

/// 仓库优先使用 Git 平台稳定 external_repo_id，而非仅凭名称。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub id: String,
    pub organization_id: String,
    pub owner_team_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_repo_id: Option<String>,
    pub status: EntityStatus,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Membership {
    pub id: String,
    pub user_id: String,
    pub organization_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    pub status: MembershipStatus,
    pub created_at: DateTime<Utc>,
}

/// 9 类内置角色（设计文档 11.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Role {
    PlatformAdmin,
    OrgAdmin,
    OrgKnowledgeAdmin,
    OrgAuditor,
    TeamAdmin,
    TeamKnowledgeCurator,
    RepoMaintainer,
    Member,
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::PlatformAdmin => "PLATFORM_ADMIN",
            Role::OrgAdmin => "ORG_ADMIN",
            Role::OrgKnowledgeAdmin => "ORG_KNOWLEDGE_ADMIN",
            Role::OrgAuditor => "ORG_AUDITOR",
            Role::TeamAdmin => "TEAM_ADMIN",
            Role::TeamKnowledgeCurator => "TEAM_KNOWLEDGE_CURATOR",
            Role::RepoMaintainer => "REPO_MAINTAINER",
            Role::Member => "MEMBER",
            Role::Viewer => "VIEWER",
        }
    }
}

impl FromStr for Role {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_uppercase().replace('-', "_").as_str() {
            "PLATFORM_ADMIN" => Ok(Role::PlatformAdmin),
            "ORG_ADMIN" => Ok(Role::OrgAdmin),
            "ORG_KNOWLEDGE_ADMIN" => Ok(Role::OrgKnowledgeAdmin),
            "ORG_AUDITOR" => Ok(Role::OrgAuditor),
            "TEAM_ADMIN" => Ok(Role::TeamAdmin),
            "TEAM_KNOWLEDGE_CURATOR" => Ok(Role::TeamKnowledgeCurator),
            "REPO_MAINTAINER" => Ok(Role::RepoMaintainer),
            "MEMBER" => Ok(Role::Member),
            "VIEWER" => Ok(Role::Viewer),
            _ => Err(format!("unknown role: {s}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ScopeKind {
    Platform,
    Organization,
    Team,
    Repository,
}

impl ScopeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ScopeKind::Platform => "PLATFORM",
            ScopeKind::Organization => "ORGANIZATION",
            ScopeKind::Team => "TEAM",
            ScopeKind::Repository => "REPOSITORY",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleBinding {
    pub id: String,
    pub user_id: String,
    pub role: Role,
    pub scope_kind: ScopeKind,
    /// Platform 作用域下为 `"*"`；其余为对应 org/team/repo ID。
    pub scope_id: String,
    pub created_at: DateTime<Utc>,
}

/// 跨团队仓库共享授权（一个仓库有主属团队，也可通过 ResourceGrant 授权其他团队访问）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceGrant {
    pub id: String,
    pub repo_id: String,
    pub grantee_team_id: String,
    /// `READ` 或 `WRITE`
    pub permission: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLog {
    pub id: String,
    pub actor_user_id: String,
    #[serde(default)]
    pub organization_id: Option<String>,
    pub action: String,
    pub resource_type: String,
    pub resource_id: String,
    pub detail: serde_json::Value,
    pub created_at: DateTime<Utc>,
}
