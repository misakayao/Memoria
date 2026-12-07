//! RBAC + ABAC 授权引擎（设计文档 11.3）。
//!
//! 核心隔离约束：
//! - Org Admin 不自动拥有其他组织权限；
//! - Team Admin 不可管理其他团队；
//! - Repo Maintainer 只能管理授权仓库；
//! - Member 不能修改组织级强制规范；
//! - Platform Admin 不默认获得个人 L1 内容可见权限。

use std::collections::HashSet;

use memoria_core::Pool;
use serde::{Deserialize, Serialize};

use crate::model::{ResourceGrant, Role, RoleBinding, ScopeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Action {
    ManagePlatform,
    ManageOrg,
    ManageTeam,
    ManageRepo,
    ReadMemory,
    WriteMemory,
    CurateMemory,
    ApprovePromotion,
    ViewAudit,
    SubmitPromotion,
}

#[derive(Debug, Clone, Default)]
pub struct Principal {
    pub user_id: String,
    pub bindings: Vec<RoleBinding>,
    /// 用户作为 ACTIVE 成员所属的组织 ID
    pub org_ids: HashSet<String>,
    /// 用户作为 ACTIVE 成员所属的团队 ID
    pub team_ids: HashSet<String>,
    /// 跨团队仓库共享授权（repo_id -> permission）
    pub granted_repos: Vec<ResourceGrant>,
}

impl Principal {
    pub fn has_role(&self, role: Role, kind: ScopeKind, scope_id: &str) -> bool {
        self.bindings.iter().any(|b| {
            b.role == role
                && b.scope_kind == kind
                && (b.scope_id == scope_id || (kind == ScopeKind::Platform && b.scope_id == "*"))
        })
    }

    pub fn is_platform_admin(&self) -> bool {
        self.has_role(Role::PlatformAdmin, ScopeKind::Platform, "*")
    }

    pub fn is_org_admin(&self, org_id: &str) -> bool {
        self.has_role(Role::OrgAdmin, ScopeKind::Organization, org_id)
    }

    pub fn is_org_knowledge_admin(&self, org_id: &str) -> bool {
        self.has_role(Role::OrgKnowledgeAdmin, ScopeKind::Organization, org_id)
            || self.is_org_admin(org_id)
    }

    pub fn is_team_admin(&self, org_id: &str, team_id: &str) -> bool {
        self.has_role(Role::TeamAdmin, ScopeKind::Team, team_id) || self.is_org_admin(org_id)
    }

    pub fn is_team_curator(&self, org_id: &str, team_id: &str) -> bool {
        self.has_role(Role::TeamKnowledgeCurator, ScopeKind::Team, team_id)
            || self.is_team_admin(org_id, team_id)
    }

    pub fn is_repo_maintainer(&self, org_id: &str, owner_team_id: Option<&str>, repo_id: &str) -> bool {
        if self.has_role(Role::RepoMaintainer, ScopeKind::Repository, repo_id) {
            return true;
        }
        if let Some(tid) = owner_team_id {
            if self.is_team_curator(org_id, tid) {
                return true;
            }
        }
        self.is_org_admin(org_id)
    }

    pub fn can_access_repo(&self, owner_team_id: Option<&str>, repo_id: &str) -> bool {
        if let Some(tid) = owner_team_id {
            if self.team_ids.contains(tid) {
                return true;
            }
        }
        self.granted_repos
            .iter()
            .any(|g| g.repo_id == repo_id && self.team_ids.contains(&g.grantee_team_id))
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResourceRef<'a> {
    pub org_id: Option<&'a str>,
    pub team_id: Option<&'a str>,
    pub repo_id: Option<&'a str>,
    pub pool: Option<Pool>,
}

/// 确定性资源级授权判断。
pub fn authorize(p: &Principal, action: Action, res: &ResourceRef<'_>) -> Result<(), String> {
    // 平台管理员也不默认访问个人 L1
    if let Some(pool) = res.pool {
        if pool.is_local() {
            return Err("L1 personal/repo memories are strictly local to the owner".into());
        }
    }

    match action {
        Action::ManagePlatform => {
            if p.is_platform_admin() {
                Ok(())
            } else {
                Err("requires PLATFORM_ADMIN".into())
            }
        }
        Action::ManageOrg => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            if p.is_platform_admin() || p.is_org_admin(org_id) {
                Ok(())
            } else {
                Err(format!("requires ORG_ADMIN for org {org_id}"))
            }
        }
        Action::ManageTeam => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            let team_id = res.team_id.ok_or("missing team_id")?;
            if p.is_platform_admin() || p.is_team_admin(org_id, team_id) {
                Ok(())
            } else {
                Err(format!("requires TEAM_ADMIN for team {team_id}"))
            }
        }
        Action::ManageRepo => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            let repo_id = res.repo_id.ok_or("missing repo_id")?;
            if p.is_platform_admin() || p.is_repo_maintainer(org_id, res.team_id, repo_id) {
                Ok(())
            } else {
                Err(format!("requires REPO_MAINTAINER or TEAM_ADMIN for repo {repo_id}"))
            }
        }
        Action::ReadMemory => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            if p.is_platform_admin() || p.is_org_admin(org_id) {
                return Ok(());
            }
            match res.pool.unwrap_or(Pool::L2Team) {
                Pool::L3Org => {
                    if p.org_ids.contains(org_id) {
                        Ok(())
                    } else {
                        Err("not a member of organization".into())
                    }
                }
                Pool::L2Team => {
                    let team_id = res.team_id.ok_or("missing team_id for L2-Team")?;
                    if p.team_ids.contains(team_id) {
                        Ok(())
                    } else {
                        Err("not a member of team".into())
                    }
                }
                Pool::L2Repo => {
                    let repo_id = res.repo_id.ok_or("missing repo_id for L2-Repo")?;
                    if p.can_access_repo(res.team_id, repo_id)
                        || p.is_repo_maintainer(org_id, res.team_id, repo_id)
                    {
                        Ok(())
                    } else {
                        Err("no access to repository".into())
                    }
                }
                Pool::L1Personal | Pool::L1Repo => Err("L1 is local only".into()),
            }
        }
        Action::SubmitPromotion => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            if p.org_ids.contains(org_id) || p.is_org_admin(org_id) || p.is_platform_admin() {
                // Viewer 只读，不能提交
                let only_viewer = !p.bindings.is_empty()
                    && p.bindings.iter().all(|b| b.role == Role::Viewer);
                if only_viewer {
                    return Err("VIEWER is read-only".into());
                }
                Ok(())
            } else {
                Err("not a member of organization".into())
            }
        }
        Action::WriteMemory | Action::CurateMemory | Action::ApprovePromotion => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            match res.pool.unwrap_or(Pool::L2Team) {
                Pool::L3Org => {
                    if p.is_platform_admin() || p.is_org_knowledge_admin(org_id) {
                        Ok(())
                    } else {
                        Err("requires ORG_KNOWLEDGE_ADMIN or ORG_ADMIN for L3-Org".into())
                    }
                }
                Pool::L2Team => {
                    let team_id = res.team_id.ok_or("missing team_id")?;
                    if p.is_platform_admin() || p.is_team_curator(org_id, team_id) {
                        Ok(())
                    } else {
                        Err("requires TEAM_KNOWLEDGE_CURATOR or TEAM_ADMIN".into())
                    }
                }
                Pool::L2Repo => {
                    let repo_id = res.repo_id.ok_or("missing repo_id")?;
                    if p.is_platform_admin() || p.is_repo_maintainer(org_id, res.team_id, repo_id) {
                        Ok(())
                    } else {
                        Err("requires REPO_MAINTAINER or TEAM_KNOWLEDGE_CURATOR".into())
                    }
                }
                Pool::L1Personal | Pool::L1Repo => Err("L1 is local only".into()),
            }
        }
        Action::ViewAudit => {
            let org_id = res.org_id.ok_or("missing organization_id")?;
            if p.is_platform_admin()
                || p.is_org_admin(org_id)
                || p.has_role(Role::OrgAuditor, ScopeKind::Organization, org_id)
            {
                Ok(())
            } else {
                Err("requires ORG_AUDITOR or ORG_ADMIN".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn binding(user: &str, role: Role, kind: ScopeKind, scope_id: &str) -> RoleBinding {
        RoleBinding {
            id: "rb".into(),
            user_id: user.into(),
            role,
            scope_kind: kind,
            scope_id: scope_id.into(),
            created_at: Utc::now(),
        }
    }

    #[test]
    fn org_admin_isolated_across_orgs() {
        let p = Principal {
            user_id: "u1".into(),
            bindings: vec![binding("u1", Role::OrgAdmin, ScopeKind::Organization, "org-a")],
            org_ids: HashSet::from(["org-a".into()]),
            ..Default::default()
        };
        assert!(authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some("org-a"), ..Default::default() }).is_ok());
        assert!(authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some("org-b"), ..Default::default() }).is_err());
    }

    #[test]
    fn team_admin_cannot_manage_other_team() {
        let p = Principal {
            user_id: "u2".into(),
            bindings: vec![binding("u2", Role::TeamAdmin, ScopeKind::Team, "team-1")],
            org_ids: HashSet::from(["org-a".into()]),
            team_ids: HashSet::from(["team-1".into()]),
            ..Default::default()
        };
        assert!(authorize(&p, Action::ManageTeam, &ResourceRef { org_id: Some("org-a"), team_id: Some("team-1"), ..Default::default() }).is_ok());
        assert!(authorize(&p, Action::ManageTeam, &ResourceRef { org_id: Some("org-a"), team_id: Some("team-2"), ..Default::default() }).is_err());
    }

    #[test]
    fn cross_team_repo_grant_allows_read() {
        let p = Principal {
            user_id: "u3".into(),
            org_ids: HashSet::from(["org-a".into()]),
            team_ids: HashSet::from(["team-2".into()]),
            granted_repos: vec![ResourceGrant {
                id: "g1".into(),
                repo_id: "repo-1".into(),
                grantee_team_id: "team-2".into(),
                permission: "READ".into(),
                created_at: Utc::now(),
            }],
            ..Default::default()
        };
        let res = ResourceRef {
            org_id: Some("org-a"),
            team_id: Some("team-1"),
            repo_id: Some("repo-1"),
            pool: Some(Pool::L2Repo),
        };
        assert!(authorize(&p, Action::ReadMemory, &res).is_ok());
        assert!(authorize(&p, Action::WriteMemory, &res).is_err());
    }

    #[test]
    fn platform_admin_cannot_read_l1() {
        let p = Principal {
            user_id: "root".into(),
            bindings: vec![binding("root", Role::PlatformAdmin, ScopeKind::Platform, "*")],
            ..Default::default()
        };
        let res = ResourceRef {
            pool: Some(Pool::L1Personal),
            ..Default::default()
        };
        assert!(authorize(&p, Action::ReadMemory, &res).is_err());
    }
}
