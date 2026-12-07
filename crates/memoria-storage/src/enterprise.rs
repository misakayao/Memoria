//! 企业服务端存储层：多租户组织模型、L2/L3 共享知识、双重聚类晋升、Canary 灰度与审计。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use memoria_core::text::tokenize_for_index;
use memoria_core::util::new_id;
use memoria_core::{
    EvidenceRecord, LifecycleState, MemoryRelation, MemoryUnit, Pool, RelationKind,
};
use memoria_distill::skill::SkillAsset;
use memoria_embedding::{bytes_to_vec, vec_to_bytes};
use memoria_organization::{
    authorize, Action, AuditLog, EntityStatus, Membership, MembershipStatus, Organization,
    PolicyDocument, Principal, Repository, ResourceGrant, ResourceRef, Role, RoleBinding,
    ScopeKind, Team, User,
};
use memoria_retrieval::{CorpusError, MemoryCorpus};
use memoria_sync::{dual_cluster_key, PromotionPackage};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{StorageError, StorageResult};

const ENTERPRISE_SQL: &str = include_str!("../../../migrations/sqlite/0002_enterprise_dev.sql");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPromotionRecord {
    pub id: String,
    pub idempotency_key: String,
    pub organization_id: String,
    pub team_id: Option<String>,
    pub repo_id: Option<String>,
    pub source_pool: Pool,
    pub target_pool: Pool,
    pub cluster_key: String,
    pub status: String,
    pub target_memory_id: Option<String>,
    pub contributor_hash: String,
    pub package: PromotionPackage,
    pub reviewer_user_id: Option<String>,
    pub review_note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterStats {
    pub cluster_key: String,
    pub total_submissions: usize,
    pub independent_contributors: usize,
    pub independent_repos: usize,
    pub independent_teams: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnterpriseAnalytics {
    pub organizations: i64,
    pub teams: i64,
    pub repositories: i64,
    pub l2_repo_memories: i64,
    pub l2_team_memories: i64,
    pub l3_org_memories: i64,
    pub canary_memories: i64,
    pub quarantined_memories: i64,
    pub pending_promotions: i64,
    pub approved_promotions: i64,
    pub retrieval_calls: i64,
}

#[derive(Clone)]
pub struct EnterpriseStore {
    conn: Arc<Mutex<Connection>>,
    path: Option<PathBuf>,
}

impl EnterpriseStore {
    pub fn open(path: impl AsRef<Path>) -> StorageResult<Self> {
        let p = path.as_ref().to_path_buf();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&p)?;
        Self::init(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: Some(p),
        })
    }

    pub fn open_in_memory() -> StorageResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            path: None,
        })
    }

    fn init(conn: &Connection) -> StorageResult<()> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.execute_batch(ENTERPRISE_SQL)?;
        Ok(())
    }

    pub fn db_path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn lock(&self) -> StorageResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| StorageError::Poisoned)
    }

    // ==================== IAM & Organization ====================

    pub fn upsert_user(&self, u: &User) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO users (id, email, display_name, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET display_name = excluded.display_name, status = excluded.status",
            params![u.id, u.email, u.display_name, u.status.as_str(), u.created_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn create_org(&self, org: &Organization) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO organizations (id, name, code, status, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![org.id, org.name, org.code, org.status.as_str(), org.created_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_orgs(&self) -> StorageResult<Vec<Organization>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT id, name, code, status, created_at FROM organizations ORDER BY created_at DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, name, code, st, ts) = r?;
            out.push(Organization {
                id,
                name,
                code,
                status: if st == "DISABLED" { EntityStatus::Disabled } else { EntityStatus::Active },
                created_at: parse_ts(&ts),
            });
        }
        Ok(out)
    }

    pub fn get_org(&self, id: &str) -> StorageResult<Option<Organization>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, name, code, status, created_at FROM organizations WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(id, name, code, st, ts)| Organization {
            id,
            name,
            code,
            status: if st == "DISABLED" { EntityStatus::Disabled } else { EntityStatus::Active },
            created_at: parse_ts(&ts),
        }))
    }

    pub fn update_org(&self, id: &str, name: Option<&str>, status: Option<EntityStatus>) -> StorageResult<Organization> {
        let Some(mut org) = self.get_org(id)? else {
            return Err(StorageError::NotFound(format!("org {id}")));
        };
        if let Some(n) = name {
            org.name = n.to_string();
        }
        if let Some(s) = status {
            org.status = s;
        }
        let conn = self.lock()?;
        conn.execute(
            "UPDATE organizations SET name = ?1, status = ?2 WHERE id = ?3",
            params![org.name, org.status.as_str(), org.id],
        )?;
        Ok(org)
    }

    pub fn create_team(&self, team: &Team) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO teams (id, organization_id, name, code, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                team.id,
                team.organization_id,
                team.name,
                team.code,
                team.status.as_str(),
                team.created_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn list_teams(&self, org_id: &str) -> StorageResult<Vec<Team>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, organization_id, name, code, status, created_at FROM teams WHERE organization_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![org_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, organization_id, name, code, st, ts) = r?;
            out.push(Team {
                id,
                organization_id,
                name,
                code,
                status: if st == "DISABLED" { EntityStatus::Disabled } else { EntityStatus::Active },
                created_at: parse_ts(&ts),
            });
        }
        Ok(out)
    }

    pub fn get_team(&self, team_id: &str) -> StorageResult<Option<Team>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, organization_id, name, code, status, created_at FROM teams WHERE id = ?1",
                params![team_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(id, organization_id, name, code, st, ts)| Team {
            id,
            organization_id,
            name,
            code,
            status: if st == "DISABLED" { EntityStatus::Disabled } else { EntityStatus::Active },
            created_at: parse_ts(&ts),
        }))
    }

    pub fn create_repo(&self, repo: &Repository) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO repositories (id, organization_id, owner_team_id, name, external_repo_id, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                repo.id,
                repo.organization_id,
                repo.owner_team_id,
                repo.name,
                repo.external_repo_id,
                repo.status.as_str(),
                repo.created_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn list_repos(&self, team_id: &str) -> StorageResult<Vec<Repository>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, organization_id, owner_team_id, name, external_repo_id, status, created_at
             FROM repositories WHERE owner_team_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![team_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, organization_id, owner_team_id, name, external_repo_id, st, ts) = r?;
            out.push(Repository {
                id,
                organization_id,
                owner_team_id,
                name,
                external_repo_id,
                status: if st == "DISABLED" { EntityStatus::Disabled } else { EntityStatus::Active },
                created_at: parse_ts(&ts),
            });
        }
        Ok(out)
    }

    pub fn get_repo(&self, repo_id: &str) -> StorageResult<Option<Repository>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, organization_id, owner_team_id, name, external_repo_id, status, created_at
                 FROM repositories WHERE id = ?1 OR external_repo_id = ?1 LIMIT 1",
                params![repo_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?;
        Ok(row.map(|(id, organization_id, owner_team_id, name, external_repo_id, st, ts)| Repository {
            id,
            organization_id,
            owner_team_id,
            name,
            external_repo_id,
            status: if st == "DISABLED" { EntityStatus::Disabled } else { EntityStatus::Active },
            created_at: parse_ts(&ts),
        }))
    }

    pub fn add_membership(&self, m: &Membership) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO memberships (id, user_id, organization_id, team_id, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                m.id,
                m.user_id,
                m.organization_id,
                m.team_id,
                m.status.as_str(),
                m.created_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn list_members(&self, org_id: &str, team_id: Option<&str>) -> StorageResult<Vec<Membership>> {
        let conn = self.lock()?;
        let mut out = Vec::new();
        if let Some(tid) = team_id {
            let mut stmt = conn.prepare(
                "SELECT id, user_id, organization_id, team_id, status, created_at
                 FROM memberships WHERE organization_id = ?1 AND team_id = ?2",
            )?;
            let rows = stmt.query_map(params![org_id, tid], map_membership)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, user_id, organization_id, team_id, status, created_at
                 FROM memberships WHERE organization_id = ?1",
            )?;
            let rows = stmt.query_map(params![org_id], map_membership)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn add_role_binding(&self, rb: &RoleBinding) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR IGNORE INTO role_bindings (id, user_id, role, scope_kind, scope_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                rb.id,
                rb.user_id,
                rb.role.as_str(),
                rb.scope_kind.as_str(),
                rb.scope_id,
                rb.created_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn add_resource_grant(&self, g: &ResourceGrant) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO resource_grants (id, repo_id, grantee_team_id, permission, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![g.id, g.repo_id, g.grantee_team_id, g.permission, g.created_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn load_principal(&self, user_id: &str) -> StorageResult<Principal> {
        let conn = self.lock()?;
        let mut bindings = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, user_id, role, scope_kind, scope_id, created_at FROM role_bindings WHERE user_id = ?1",
            )?;
            let rows = stmt.query_map(params![user_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?;
            for r in rows {
                let (id, uid, role_s, kind_s, scope_id, ts) = r?;
                let Ok(role) = role_s.parse::<Role>() else { continue };
                let scope_kind = match kind_s.as_str() {
                    "PLATFORM" => ScopeKind::Platform,
                    "ORGANIZATION" => ScopeKind::Organization,
                    "TEAM" => ScopeKind::Team,
                    "REPOSITORY" => ScopeKind::Repository,
                    _ => continue,
                };
                bindings.push(RoleBinding {
                    id,
                    user_id: uid,
                    role,
                    scope_kind,
                    scope_id,
                    created_at: parse_ts(&ts),
                });
            }
        }

        let mut org_ids = HashSet::new();
        let mut team_ids = HashSet::new();
        {
            let mut stmt = conn.prepare(
                "SELECT organization_id, team_id FROM memberships WHERE user_id = ?1 AND status = 'ACTIVE'",
            )?;
            let rows = stmt.query_map(params![user_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?;
            for r in rows {
                let (oid, tid) = r?;
                org_ids.insert(oid);
                if let Some(t) = tid {
                    team_ids.insert(t);
                }
            }
        }

        let mut granted_repos = Vec::new();
        if !team_ids.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT id, repo_id, grantee_team_id, permission, created_at FROM resource_grants",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            for r in rows {
                let (id, repo_id, grantee_team_id, permission, ts) = r?;
                if team_ids.contains(&grantee_team_id) {
                    granted_repos.push(ResourceGrant {
                        id,
                        repo_id,
                        grantee_team_id,
                        permission,
                        created_at: parse_ts(&ts),
                    });
                }
            }
        }

        Ok(Principal {
            user_id: user_id.to_string(),
            bindings,
            org_ids,
            team_ids,
            granted_repos,
        })
    }

    pub fn upsert_policy(&self, p: &PolicyDocument) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO policies (id, scope_kind, scope_id, version, body, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(scope_kind, scope_id) DO UPDATE SET
               version = excluded.version,
               body = excluded.body,
               updated_at = excluded.updated_at",
            params![
                p.id,
                p.scope_kind.as_str(),
                p.scope_id,
                p.version,
                serde_json::to_string(p)?,
                p.updated_at.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn get_policy(&self, kind: ScopeKind, scope_id: &str) -> StorageResult<Option<PolicyDocument>> {
        let conn = self.lock()?;
        let body: Option<String> = conn
            .query_row(
                "SELECT body FROM policies WHERE scope_kind = ?1 AND scope_id = ?2",
                params![kind.as_str(), scope_id],
                |r| r.get(0),
            )
            .optional()?;
        match body {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    // ==================== Shared Memories (L2 / L3) ====================

    pub fn upsert_memory(&self, m: &MemoryUnit, canary_ratio: f64) -> StorageResult<()> {
        let org_id = m
            .scope
            .organization_id
            .as_deref()
            .ok_or_else(|| StorageError::NotFound("memory missing organization_id".into()))?;
        let body = serde_json::to_string(m)?;
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO memories
             (id, organization_id, team_id, repo_id, pool, memory_type, state, trust, priority, title, content_hash, version, canary_ratio, hit_count, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(id) DO UPDATE SET
               team_id = excluded.team_id,
               repo_id = excluded.repo_id,
               pool = excluded.pool,
               state = excluded.state,
               trust = excluded.trust,
               priority = excluded.priority,
               title = excluded.title,
               content_hash = excluded.content_hash,
               version = excluded.version,
               canary_ratio = excluded.canary_ratio,
               hit_count = excluded.hit_count,
               body = excluded.body,
               updated_at = excluded.updated_at",
            params![
                m.id,
                org_id,
                m.scope.team_id,
                m.scope.repo_id,
                m.pool.as_str(),
                m.memory_type.as_str(),
                m.state.as_str(),
                m.trust.as_str(),
                m.priority.as_str(),
                m.title,
                m.content_hash,
                m.version,
                canary_ratio,
                m.hit_count,
                body,
                m.created_at.to_rfc3339(),
                m.updated_at.to_rfc3339(),
            ],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO memory_versions (memory_id, version, body, changed_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![m.id, m.version, body, m.updated_at.to_rfc3339()],
        )?;
        let tokens = tokenize_for_index(&m.index_text()).join(" ");
        tx.execute("DELETE FROM enterprise_fts WHERE memory_id = ?1", params![m.id])?;
        tx.execute(
            "INSERT INTO enterprise_fts (memory_id, organization_id, tokens) VALUES (?1, ?2, ?3)",
            params![m.id, org_id, tokens],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn upsert_vector(&self, org_id: &str, memory_id: &str, namespace: &str, vector: &[f32]) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO enterprise_vectors (memory_id, namespace, organization_id, dim, vector, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(memory_id, namespace) DO UPDATE SET
               dim = excluded.dim, vector = excluded.vector, updated_at = excluded.updated_at",
            params![memory_id, namespace, org_id, vector.len() as i64, vec_to_bytes(vector), Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn get_memory(&self, id: &str) -> StorageResult<Option<MemoryUnit>> {
        let conn = self.lock()?;
        let body: Option<String> = conn
            .query_row("SELECT body FROM memories WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        match body {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn list_memories(&self, org_id: &str, pool: Option<Pool>, team_id: Option<&str>, repo_id: Option<&str>) -> StorageResult<Vec<MemoryUnit>> {
        let conn = self.lock()?;
        let mut sql = String::from("SELECT body FROM memories WHERE organization_id = ?1 AND state <> 'ARCHIVED'");
        let mut binds: Vec<rusqlite::types::Value> = vec![org_id.to_string().into()];
        if let Some(p) = pool {
            sql.push_str(&format!(" AND pool = ?{}", binds.len() + 1));
            binds.push(p.as_str().to_string().into());
        }
        if let Some(t) = team_id {
            sql.push_str(&format!(" AND team_id = ?{}", binds.len() + 1));
            binds.push(t.to_string().into());
        }
        if let Some(r) = repo_id {
            sql.push_str(&format!(" AND repo_id = ?{}", binds.len() + 1));
            binds.push(r.to_string().into());
        }
        sql.push_str(" ORDER BY updated_at DESC LIMIT 500");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(binds.iter()), |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }

    pub fn add_evidence(&self, ev: &EvidenceRecord) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR IGNORE INTO evidence_records
             (id, memory_id, organization_id, team_id, repo_id, contributor_hash, task_id, source_type, source_id, independence_key, verification_status, body, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                ev.id,
                ev.memory_id,
                ev.organization_id.as_deref().unwrap_or(""),
                ev.team_id,
                ev.repo_id,
                ev.contributor_hash,
                ev.task_id,
                ev.source_type.as_str(),
                ev.source_id,
                ev.independence_key,
                ev.verification_status.as_str(),
                serde_json::to_string(ev)?,
                ev.created_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn add_relation(&self, rel: &MemoryRelation) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR IGNORE INTO memory_relations (id, from_id, to_id, kind, evidence_ref, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![rel.id, rel.from_id, rel.to_id, rel.kind.as_str(), rel.evidence_ref, rel.created_at.to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn list_all_relations(&self) -> StorageResult<Vec<MemoryRelation>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, from_id, to_id, kind, evidence_ref, created_at FROM memory_relations",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (id, from_id, to_id, kind_s, evidence_ref, ts_s) = r?;
            let Ok(kind) = kind_s.parse::<RelationKind>() else { continue };
            out.push(MemoryRelation {
                id,
                from_id,
                to_id,
                kind,
                evidence_ref,
                created_at: parse_ts(&ts_s),
            });
        }
        Ok(out)
    }

    // ==================== Phase 3: Skills & Expiration & Cross-Team Stats ====================

    pub fn save_skill(&self, skill: &SkillAsset) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO skills (id, slug, organization_id, team_id, source_memory_id, status, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               status = excluded.status,
               body = excluded.body,
               updated_at = excluded.updated_at",
            params![
                skill.id,
                skill.slug,
                skill.organization_id.as_deref().unwrap_or(""),
                skill.team_id,
                skill.source_memory_id,
                skill.status,
                serde_json::to_string(skill)?,
                skill.created_at.to_rfc3339(),
                skill.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn get_skill(&self, id: &str) -> StorageResult<Option<SkillAsset>> {
        let conn = self.lock()?;
        let body: Option<String> = conn
            .query_row("SELECT body FROM skills WHERE id = ?1", params![id], |r| r.get(0))
            .optional()?;
        match body {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn list_skills(&self, org_id: &str) -> StorageResult<Vec<SkillAsset>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT body FROM skills WHERE organization_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![org_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(serde_json::from_str(&r?)?);
        }
        Ok(out)
    }

    pub fn sweep_expired(&self, org_id: &str) -> StorageResult<Vec<String>> {
        let all = self.list_memories(org_id, None, None, None)?;
        let now = Utc::now();
        let mut expired_ids = Vec::new();
        for mut m in all {
            if matches!(m.state, LifecycleState::Active | LifecycleState::Canary) && m.is_expired_at(now) {
                if let Ok(next) = m.state.transition(LifecycleState::Expired) {
                    let from = m.state;
                    m.state = next;
                    m.updated_at = now;
                    self.upsert_memory(&m, 0.0)?;
                    let _ = self.record_lifecycle(org_id, &m.id, Some(from), next, "system", "valid_until elapsed");
                    expired_ids.push(m.id);
                }
            }
        }
        Ok(expired_ids)
    }

    pub fn cross_team_stats(&self, org_id: &str) -> StorageResult<serde_json::Value> {
        let mems = self.list_memories(org_id, None, None, None)?;
        let skills = self.list_skills(org_id)?;
        let rels = self.list_all_relations()?;
        let mut by_team: HashMap<String, usize> = HashMap::new();
        let mut l3_count = 0usize;
        let mut expired_count = 0usize;
        let mut total_hits = 0i64;
        for m in &mems {
            total_hits += m.hit_count;
            if m.pool == Pool::L3Org {
                l3_count += 1;
            }
            if m.state == LifecycleState::Expired {
                expired_count += 1;
            }
            if let Some(tid) = &m.scope.team_id {
                *by_team.entry(tid.clone()).or_insert(0) += 1;
            }
        }
        let derived_links = rels.iter().filter(|r| r.kind == RelationKind::DerivedFrom).count();
        let published_skills = skills.iter().filter(|s| s.status == "PUBLISHED").count();
        Ok(serde_json::json!({
            "organizationId": org_id,
            "totalSharedMemories": mems.len(),
            "l3OrgWisdomCount": l3_count,
            "expiredMemories": expired_count,
            "totalHits": total_hits,
            "memoriesByTeam": by_team,
            "derivedLineageLinks": derived_links,
            "totalSkills": skills.len(),
            "publishedSkills": published_skills,
        }))
    }

    // ==================== Promotions & Dual Clustering ====================

    pub fn submit_promotion(&self, pkg: &PromotionPackage) -> StorageResult<(ServerPromotionRecord, ClusterStats)> {
        // 幂等检查
        if let Some(existing) = self.get_promotion_by_idempotency(&pkg.idempotency_key)? {
            let stats = self.cluster_stats(&existing.organization_id, &existing.cluster_key)?;
            return Ok((existing, stats));
        }
        let cluster_key = dual_cluster_key(&pkg.problem, &pkg.solution);
        let now = Utc::now();
        let rec = ServerPromotionRecord {
            id: new_id(),
            idempotency_key: pkg.idempotency_key.clone(),
            organization_id: pkg.organization_id.clone(),
            team_id: pkg.team_id.clone(),
            repo_id: pkg.repo_id.clone(),
            source_pool: pkg.source_pool,
            target_pool: pkg.target_pool,
            cluster_key: cluster_key.clone(),
            status: "PENDING".into(),
            target_memory_id: None,
            contributor_hash: pkg.contributor_hash.clone(),
            package: pkg.clone(),
            reviewer_user_id: None,
            review_note: None,
            created_at: now,
            updated_at: now,
        };
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO promotion_records
             (id, idempotency_key, organization_id, team_id, repo_id, source_pool, target_pool, cluster_key, status, target_memory_id, contributor_hash, package, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                rec.id,
                rec.idempotency_key,
                rec.organization_id,
                rec.team_id,
                rec.repo_id,
                rec.source_pool.as_str(),
                rec.target_pool.as_str(),
                rec.cluster_key,
                rec.status,
                rec.target_memory_id,
                rec.contributor_hash,
                serde_json::to_string(&rec.package)?,
                rec.created_at.to_rfc3339(),
                rec.updated_at.to_rfc3339(),
            ],
        )?;
        drop(conn);
        let stats = self.cluster_stats(&rec.organization_id, &cluster_key)?;
        Ok((rec, stats))
    }

    pub fn get_promotion(&self, id: &str) -> StorageResult<Option<ServerPromotionRecord>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, idempotency_key, organization_id, team_id, repo_id, source_pool, target_pool, cluster_key, status, target_memory_id, contributor_hash, package, reviewer_user_id, review_note, created_at, updated_at
                 FROM promotion_records WHERE id = ?1",
                params![id],
                map_promotion,
            )
            .optional()?;
        Ok(row)
    }

    pub fn get_promotion_by_idempotency(&self, key: &str) -> StorageResult<Option<ServerPromotionRecord>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, idempotency_key, organization_id, team_id, repo_id, source_pool, target_pool, cluster_key, status, target_memory_id, contributor_hash, package, reviewer_user_id, review_note, created_at, updated_at
                 FROM promotion_records WHERE idempotency_key = ?1",
                params![key],
                map_promotion,
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_promotions(&self, org_id: &str, status: Option<&str>) -> StorageResult<Vec<ServerPromotionRecord>> {
        let conn = self.lock()?;
        let mut out = Vec::new();
        if let Some(st) = status {
            let mut stmt = conn.prepare(
                "SELECT id, idempotency_key, organization_id, team_id, repo_id, source_pool, target_pool, cluster_key, status, target_memory_id, contributor_hash, package, reviewer_user_id, review_note, created_at, updated_at
                 FROM promotion_records WHERE organization_id = ?1 AND status = ?2 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(params![org_id, st], map_promotion)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, idempotency_key, organization_id, team_id, repo_id, source_pool, target_pool, cluster_key, status, target_memory_id, contributor_hash, package, reviewer_user_id, review_note, created_at, updated_at
                 FROM promotion_records WHERE organization_id = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map(params![org_id], map_promotion)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn update_promotion_status(
        &self,
        id: &str,
        status: &str,
        target_memory_id: Option<&str>,
        reviewer: &str,
        note: Option<&str>,
    ) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE promotion_records SET status = ?1, target_memory_id = ?2, reviewer_user_id = ?3, review_note = ?4, updated_at = ?5 WHERE id = ?6",
            params![status, target_memory_id, reviewer, note, Utc::now().to_rfc3339(), id],
        )?;
        Ok(())
    }

    /// 统计同一双重聚类簇的独立贡献者 / 仓库 / 团队数。
    pub fn cluster_stats(&self, org_id: &str, cluster_key: &str) -> StorageResult<ClusterStats> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT contributor_hash, repo_id, team_id FROM promotion_records
             WHERE organization_id = ?1 AND cluster_key = ?2 AND status <> 'REJECTED'",
        )?;
        let rows = stmt.query_map(params![org_id, cluster_key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut total = 0;
        let mut contribs = HashSet::new();
        let mut repos = HashSet::new();
        let mut teams = HashSet::new();
        for r in rows {
            let (c, repo, team) = r?;
            total += 1;
            contribs.insert(c);
            if let Some(rp) = repo {
                repos.insert(rp);
            }
            if let Some(tm) = team {
                teams.insert(tm);
            }
        }
        Ok(ClusterStats {
            cluster_key: cluster_key.to_string(),
            total_submissions: total,
            independent_contributors: contribs.len(),
            independent_repos: repos.len(),
            independent_teams: teams.len(),
        })
    }

    // ==================== Audit & Analytics ====================

    pub fn record_audit(&self, log: &AuditLog) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO audit_logs (id, actor_user_id, organization_id, action, resource_type, resource_id, detail, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                log.id,
                log.actor_user_id,
                log.organization_id,
                log.action,
                log.resource_type,
                log.resource_id,
                serde_json::to_string(&log.detail)?,
                log.created_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    pub fn list_audit_logs(&self, org_id: Option<&str>, limit: usize) -> StorageResult<Vec<AuditLog>> {
        let conn = self.lock()?;
        let mut out = Vec::new();
        if let Some(oid) = org_id {
            let mut stmt = conn.prepare(
                "SELECT id, actor_user_id, organization_id, action, resource_type, resource_id, detail, created_at
                 FROM audit_logs WHERE organization_id = ?1 ORDER BY created_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![oid, limit as i64], map_audit)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, actor_user_id, organization_id, action, resource_type, resource_id, detail, created_at
                 FROM audit_logs ORDER BY created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], map_audit)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn record_lifecycle(
        &self,
        org_id: &str,
        memory_id: &str,
        from: Option<LifecycleState>,
        to: LifecycleState,
        actor: &str,
        reason: &str,
    ) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO lifecycle_events (id, organization_id, memory_id, from_state, to_state, actor_user_id, reason, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                new_id(),
                org_id,
                memory_id,
                from.map(|s| s.as_str()),
                to.as_str(),
                actor,
                reason,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn log_retrieval_stat(
        &self,
        trace_id: &str,
        org_id: &str,
        team_id: Option<&str>,
        repo_id: Option<&str>,
        hit_count: usize,
        latency_ms: f64,
    ) -> StorageResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO retrieval_stats (trace_id, organization_id, team_id, repo_id, hit_count, latency_ms, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![trace_id, org_id, team_id, repo_id, hit_count as i64, latency_ms, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn analytics(&self, org_id: Option<&str>) -> StorageResult<EnterpriseAnalytics> {
        let conn = self.lock()?;
        let count_q = |sql: &str, oid: Option<&str>| -> rusqlite::Result<i64> {
            match oid {
                Some(o) => conn.query_row(sql, params![o], |r| r.get(0)),
                None => conn.query_row(sql, [], |r| r.get(0)),
            }
        };
        let organizations = conn.query_row("SELECT COUNT(*) FROM organizations", [], |r| r.get(0))?;
        let (teams, repositories, l2_repo, l2_team, l3_org, canary, quarantined, pending_p, approved_p, ret) =
            if let Some(o) = org_id {
                (
                    count_q("SELECT COUNT(*) FROM teams WHERE organization_id = ?1", Some(o))?,
                    count_q("SELECT COUNT(*) FROM repositories WHERE organization_id = ?1", Some(o))?,
                    count_q("SELECT COUNT(*) FROM memories WHERE organization_id = ?1 AND pool = 'L2-Repo' AND state <> 'ARCHIVED'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM memories WHERE organization_id = ?1 AND pool = 'L2-Team' AND state <> 'ARCHIVED'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM memories WHERE organization_id = ?1 AND pool = 'L3-Org' AND state <> 'ARCHIVED'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM memories WHERE organization_id = ?1 AND state = 'CANARY'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM memories WHERE organization_id = ?1 AND state = 'QUARANTINED'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM promotion_records WHERE organization_id = ?1 AND status = 'PENDING'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM promotion_records WHERE organization_id = ?1 AND status = 'APPROVED'", Some(o))?,
                    count_q("SELECT COUNT(*) FROM retrieval_stats WHERE organization_id = ?1", Some(o))?,
                )
            } else {
                (
                    count_q("SELECT COUNT(*) FROM teams", None)?,
                    count_q("SELECT COUNT(*) FROM repositories", None)?,
                    count_q("SELECT COUNT(*) FROM memories WHERE pool = 'L2-Repo' AND state <> 'ARCHIVED'", None)?,
                    count_q("SELECT COUNT(*) FROM memories WHERE pool = 'L2-Team' AND state <> 'ARCHIVED'", None)?,
                    count_q("SELECT COUNT(*) FROM memories WHERE pool = 'L3-Org' AND state <> 'ARCHIVED'", None)?,
                    count_q("SELECT COUNT(*) FROM memories WHERE state = 'CANARY'", None)?,
                    count_q("SELECT COUNT(*) FROM memories WHERE state = 'QUARANTINED'", None)?,
                    count_q("SELECT COUNT(*) FROM promotion_records WHERE status = 'PENDING'", None)?,
                    count_q("SELECT COUNT(*) FROM promotion_records WHERE status = 'APPROVED'", None)?,
                    count_q("SELECT COUNT(*) FROM retrieval_stats", None)?,
                )
            };

        Ok(EnterpriseAnalytics {
            organizations,
            teams,
            repositories,
            l2_repo_memories: l2_repo,
            l2_team_memories: l2_team,
            l3_org_memories: l3_org,
            canary_memories: canary,
            quarantined_memories: quarantined,
            pending_promotions: pending_p,
            approved_promotions: approved_p,
            retrieval_calls: ret,
        })
    }

    /// 构造带 ACL 下推与 Canary 灰度采样的服务端检索语料视图。
    pub fn corpus_for<'a>(&'a self, org_id: &'a str, principal: &'a Principal) -> EnterpriseCorpus<'a> {
        EnterpriseCorpus {
            store: self,
            org_id,
            principal,
        }
    }
}

/// 服务端检索语料：在数据库读取阶段强制执行 RBAC + ABAC 与 Canary 采样。
pub struct EnterpriseCorpus<'a> {
    store: &'a EnterpriseStore,
    org_id: &'a str,
    principal: &'a Principal,
}

impl<'a> MemoryCorpus for EnterpriseCorpus<'a> {
    fn visible_memories(&self, user_id: &str) -> Result<Vec<MemoryUnit>, CorpusError> {
        let conn = self.store.lock().map_err(|e| CorpusError(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT body, canary_ratio FROM memories
                 WHERE organization_id = ?1 AND state IN ('ACTIVE', 'CANARY')",
            )
            .map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(params![self.org_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            })
            .map_err(|e| CorpusError(e.to_string()))?;

        let mut out = Vec::new();
        for r in rows {
            let (body, ratio) = r.map_err(|e| CorpusError(e.to_string()))?;
            let m: MemoryUnit = serde_json::from_str(&body).map_err(|e| CorpusError(e.to_string()))?;
            // 资源级 ACL 过滤
            let res = ResourceRef {
                org_id: m.scope.organization_id.as_deref(),
                team_id: m.scope.team_id.as_deref(),
                repo_id: m.scope.repo_id.as_deref(),
                pool: Some(m.pool),
            };
            if authorize(self.principal, Action::ReadMemory, &res).is_err() {
                continue;
            }
            // Canary 确定性灰度采样（同一用户对同一记忆稳定命中）
            if m.state == LifecycleState::Canary && !canary_selected(user_id, &m.id, ratio) {
                continue;
            }
            out.push(m);
        }
        Ok(out)
    }

    fn bm25_search(&self, _user_id: &str, tokens: &[String], limit: usize) -> Result<Vec<(String, f64)>, CorpusError> {
        if tokens.is_empty() {
            return Ok(Vec::new());
        }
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
        let conn = self.store.lock().map_err(|e| CorpusError(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT memory_id, bm25(enterprise_fts) AS rank
                 FROM enterprise_fts
                 WHERE organization_id = ?1 AND enterprise_fts MATCH ?2
                 ORDER BY rank ASC LIMIT ?3",
            )
            .map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(params![self.org_id, fts_query, limit as i64], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            })
            .map_err(|e| CorpusError(e.to_string()))?;
        let mut out = Vec::new();
        for r in rows {
            let (id, rank) = r.map_err(|e| CorpusError(e.to_string()))?;
            out.push((id, -rank));
        }
        Ok(out)
    }

    fn vectors(&self, _user_id: &str, namespace: &str) -> Result<HashMap<String, Vec<f32>>, CorpusError> {
        let conn = self.store.lock().map_err(|e| CorpusError(e.to_string()))?;
        let mut stmt = conn
            .prepare(
                "SELECT memory_id, vector FROM enterprise_vectors
                 WHERE organization_id = ?1 AND namespace = ?2",
            )
            .map_err(|e| CorpusError(e.to_string()))?;
        let rows = stmt
            .query_map(params![self.org_id, namespace], |r| {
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
        let conn = self.store.lock().map_err(|e| CorpusError(e.to_string()))?;
        let placeholders = (1..=ids.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(",");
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
            let (id, from_id, to_id, kind_s, evidence_ref, ts_s) = r.map_err(|e| CorpusError(e.to_string()))?;
            let Ok(kind) = kind_s.parse::<RelationKind>() else { continue };
            out.push(MemoryRelation {
                id,
                from_id,
                to_id,
                kind,
                evidence_ref,
                created_at: parse_ts(&ts_s),
            });
        }
        Ok(out)
    }
}

fn canary_selected(user_id: &str, memory_id: &str, ratio: f64) -> bool {
    if ratio >= 1.0 {
        return true;
    }
    if ratio <= 0.0 {
        return false;
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for b in user_id.bytes().chain(b"|".iter().copied()).chain(memory_id.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    let bucket = (h % 1000) as f64 / 1000.0;
    bucket < ratio
}

fn parse_ts(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now())
}

fn map_membership(r: &rusqlite::Row<'_>) -> rusqlite::Result<Membership> {
    let st: String = r.get(4)?;
    let ts: String = r.get(5)?;
    Ok(Membership {
        id: r.get(0)?,
        user_id: r.get(1)?,
        organization_id: r.get(2)?,
        team_id: r.get(3)?,
        status: match st.as_str() {
            "INVITED" => MembershipStatus::Invited,
            "REVOKED" => MembershipStatus::Revoked,
            _ => MembershipStatus::Active,
        },
        created_at: parse_ts(&ts),
    })
}

fn map_promotion(r: &rusqlite::Row<'_>) -> rusqlite::Result<ServerPromotionRecord> {
    let sp: String = r.get(5)?;
    let tp: String = r.get(6)?;
    let pkg_s: String = r.get(11)?;
    let c_s: String = r.get(14)?;
    let u_s: String = r.get(15)?;
    let package: PromotionPackage = serde_json::from_str(&pkg_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(11, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(ServerPromotionRecord {
        id: r.get(0)?,
        idempotency_key: r.get(1)?,
        organization_id: r.get(2)?,
        team_id: r.get(3)?,
        repo_id: r.get(4)?,
        source_pool: sp.parse().unwrap_or(Pool::L1Repo),
        target_pool: tp.parse().unwrap_or(Pool::L2Repo),
        cluster_key: r.get(7)?,
        status: r.get(8)?,
        target_memory_id: r.get(9)?,
        contributor_hash: r.get(10)?,
        package,
        reviewer_user_id: r.get(12)?,
        review_note: r.get(13)?,
        created_at: parse_ts(&c_s),
        updated_at: parse_ts(&u_s),
    })
}

fn map_audit(r: &rusqlite::Row<'_>) -> rusqlite::Result<AuditLog> {
    let d_s: String = r.get(6)?;
    let ts: String = r.get(7)?;
    Ok(AuditLog {
        id: r.get(0)?,
        actor_user_id: r.get(1)?,
        organization_id: r.get(2)?,
        action: r.get(3)?,
        resource_type: r.get(4)?,
        resource_id: r.get(5)?,
        detail: serde_json::from_str(&d_s).unwrap_or(serde_json::Value::Null),
        created_at: parse_ts(&ts),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_core::{MemoryScope, MemoryType, Priority, SourceKind, TrustLevel};
    use memoria_embedding::EmbeddingWorker;
    use memoria_retrieval::{RetrievalContext, RetrievalEngine};

    #[test]
    fn team_isolation_in_enterprise_retrieval() {
        let store = EnterpriseStore::open_in_memory().unwrap();
        let now = Utc::now();
        store.create_org(&Organization { id: "org-1".into(), name: "Acme".into(), code: "acme".into(), status: EntityStatus::Active, created_at: now }).unwrap();
        store.create_team(&Team { id: "team-a".into(), organization_id: "org-1".into(), name: "Alpha".into(), code: "alpha".into(), status: EntityStatus::Active, created_at: now }).unwrap();
        store.create_team(&Team { id: "team-b".into(), organization_id: "org-1".into(), name: "Beta".into(), code: "beta".into(), status: EntityStatus::Active, created_at: now }).unwrap();
        store.add_membership(&Membership { id: "m1".into(), user_id: "alice".into(), organization_id: "org-1".into(), team_id: Some("team-a".into()), status: MembershipStatus::Active, created_at: now }).unwrap();
        store.add_membership(&Membership { id: "m2".into(), user_id: "bob".into(), organization_id: "org-1".into(), team_id: Some("team-b".into()), status: MembershipStatus::Active, created_at: now }).unwrap();

        let mut mem = MemoryUnit {
            id: "mem-team-a".into(),
            pool: Pool::L2Team,
            memory_type: MemoryType::Convention,
            title: "Alpha 团队统一错误码规范".into(),
            problem: "错误码散乱".into(),
            root_cause: None,
            solution: "统一使用 ERR-1000 前缀".into(),
            anti_pattern: None,
            applicability: vec![],
            limitations: vec![],
            tags: vec![],
            scope: MemoryScope {
                user_id: "system".into(),
                repo_id: None,
                team_id: Some("team-a".into()),
                organization_id: Some("org-1".into()),
                path_globs: vec![],
                symbols: vec![],
                error_codes: vec!["ERR-1000".into()],
                tech_stack: vec![],
            },
            trust: TrustLevel::Verified,
            state: LifecycleState::Active,
            priority: Priority::P1,
            source_kind: SourceKind::Experience,
            version: 1,
            content_hash: "h1".into(),
            evidence_refs: vec![],
            hit_count: 0,
            positive_feedback: 0,
            negative_feedback: 0,
            promotable: true,
            created_at: now,
            updated_at: now,
            last_hit_at: None,
            valid_until: None,
        };
        mem.recompute_hash();
        store.upsert_memory(&mem, 1.0).unwrap();

        let worker = EmbeddingWorker::builtin(true);
        let alice = store.load_principal("alice").unwrap();
        let bob = store.load_principal("bob").unwrap();

        let ctx = RetrievalContext { query: "统一错误码 ERR-1000".into(), ..Default::default() };
        let res_alice = RetrievalEngine::new(&store.corpus_for("org-1", &alice), Some(&worker))
            .retrieve("alice", &ctx)
            .unwrap();
        let res_bob = RetrievalEngine::new(&store.corpus_for("org-1", &bob), Some(&worker))
            .retrieve("bob", &ctx)
            .unwrap();

        assert_eq!(res_alice.items.len(), 1);
        assert!(res_bob.items.is_empty(), "team-b member must not see team-a L2-Team memory");
    }
}
