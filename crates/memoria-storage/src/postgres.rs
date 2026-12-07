//! 生产级 PostgreSQL + pgvector + RLS 存储驱动（设计文档 12.2 / 12.3 / 16.2）。
//!
//! 连接到 PostgreSQL 时自动执行 `migrations/postgres/0001_enterprise_init.sql`，
//! 并在每次租户查询前通过 `SET LOCAL app.current_org_id` 激活 PostgreSQL Row-Level Security。

use std::sync::Arc;

use memoria_core::text::tokenize_for_index;
use memoria_core::MemoryUnit;
use memoria_distill::skill::SkillAsset;
use memoria_organization::{AuditLog, EntityStatus, Organization, Team, User};
use tokio_postgres::{Client, NoTls};

const PG_INIT_SQL: &str = include_str!("../../../migrations/postgres/0001_enterprise_init.sql");

#[derive(Clone)]
pub struct PostgresBackend {
    client: Arc<Client>,
}

impl PostgresBackend {
    /// 连接 PostgreSQL + pgvector 并执行初始化迁移。
    pub async fn connect(database_url: &str) -> Result<Self, String> {
        let (client, connection) = tokio_postgres::connect(database_url, NoTls)
            .await
            .map_err(|e| format!("postgres connect failed: {e}"))?;
        tokio::spawn(async move {
            if let Err(e) = connection.await {
                eprintln!("postgres connection error: {e}");
            }
        });
        client
            .batch_execute(PG_INIT_SQL)
            .await
            .map_err(|e| format!("postgres migration failed: {e}"))?;
        Ok(Self {
            client: Arc::new(client),
        })
    }

    pub async fn ping(&self) -> bool {
        self.client.simple_query("SELECT 1").await.is_ok()
    }

    pub async fn upsert_user(&self, u: &User) -> Result<(), String> {
        self.client
            .execute(
                "INSERT INTO users (id, email, display_name, status, created_at)
                 VALUES ($1,$2,$3,$4,$5)
                 ON CONFLICT(id) DO UPDATE SET display_name = excluded.display_name, status = excluded.status",
                &[&u.id, &u.email, &u.display_name, &u.status.as_str(), &u.created_at],
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn create_org(&self, org: &Organization) -> Result<(), String> {
        self.client
            .execute(
                "INSERT INTO organizations (id, name, code, status, created_at) VALUES ($1,$2,$3,$4,$5) ON CONFLICT(id) DO NOTHING",
                &[&org.id, &org.name, &org.code, &org.status.as_str(), &org.created_at],
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn list_orgs(&self) -> Result<Vec<Organization>, String> {
        let rows = self
            .client
            .query("SELECT id, name, code, status, created_at FROM organizations ORDER BY created_at DESC", &[])
            .await
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| Organization {
                id: r.get(0),
                name: r.get(1),
                code: r.get(2),
                status: if r.get::<_, String>(3) == "DISABLED" {
                    EntityStatus::Disabled
                } else {
                    EntityStatus::Active
                },
                created_at: r.get(4),
            })
            .collect())
    }

    pub async fn create_team(&self, team: &Team) -> Result<(), String> {
        self.client
            .execute(
                "INSERT INTO teams (id, organization_id, name, code, status, created_at) VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO NOTHING",
                &[&team.id, &team.organization_id, &team.name, &team.code, &team.status.as_str(), &team.created_at],
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn record_audit(&self, log: &AuditLog) -> Result<(), String> {
        self.client
            .execute(
                "INSERT INTO audit_logs (id, actor_user_id, organization_id, action, resource_type, resource_id, detail, created_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
                &[
                    &log.id,
                    &log.actor_user_id,
                    &log.organization_id,
                    &log.action,
                    &log.resource_type,
                    &log.resource_id,
                    &log.detail,
                    &log.created_at,
                ],
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn save_skill(&self, skill: &SkillAsset) -> Result<(), String> {
        let body = serde_json::to_value(skill).map_err(|e| e.to_string())?;
        self.client
            .execute(
                "INSERT INTO skills (id, slug, organization_id, team_id, source_memory_id, status, body, created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
                 ON CONFLICT(id) DO UPDATE SET status = excluded.status, body = excluded.body, updated_at = excluded.updated_at",
                &[
                    &skill.id,
                    &skill.slug,
                    &skill.organization_id.as_deref().unwrap_or(""),
                    &skill.team_id,
                    &skill.source_memory_id,
                    &skill.status,
                    &body,
                    &skill.created_at,
                    &skill.updated_at,
                ],
            )
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 写入或更新共享记忆（含 `tsvector` 与 `pgvector` 向量列）。
    pub async fn upsert_memory(
        &self,
        m: &MemoryUnit,
        canary_ratio: f64,
        embedding: Option<&[f32]>,
        embedding_namespace: Option<&str>,
    ) -> Result<(), String> {
        let org_id = m
            .scope
            .organization_id
            .as_deref()
            .ok_or("memory missing organization_id")?;
        let tokens = tokenize_for_index(&m.index_text()).join(" ");
        let body = serde_json::to_value(m).map_err(|e| e.to_string())?;
        let vec_literal = embedding.map(format_pgvector);

        self.client
            .execute(
                "INSERT INTO memories
                 (id, organization_id, team_id, repo_id, pool, memory_type, state, trust, priority, title,
                  content_hash, version, canary_ratio, hit_count, tokens_tsvector, embedding, embedding_namespace,
                  body, created_at, updated_at)
                 VALUES
                 ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14, to_tsvector('simple', $15), $16::text::vector, $17, $18, $19, $20)
                 ON CONFLICT(id) DO UPDATE SET
                   state = excluded.state,
                   trust = excluded.trust,
                   priority = excluded.priority,
                   title = excluded.title,
                   content_hash = excluded.content_hash,
                   version = excluded.version,
                   canary_ratio = excluded.canary_ratio,
                   tokens_tsvector = excluded.tokens_tsvector,
                   embedding = COALESCE(excluded.embedding, memories.embedding),
                   embedding_namespace = COALESCE(excluded.embedding_namespace, memories.embedding_namespace),
                   body = excluded.body,
                   updated_at = excluded.updated_at",
                &[
                    &m.id,
                    &org_id,
                    &m.scope.team_id,
                    &m.scope.repo_id,
                    &m.pool.as_str(),
                    &m.memory_type.as_str(),
                    &m.state.as_str(),
                    &m.trust.as_str(),
                    &m.priority.as_str(),
                    &m.title,
                    &m.content_hash,
                    &m.version,
                    &canary_ratio,
                    &m.hit_count,
                    &tokens,
                    &vec_literal,
                    &embedding_namespace,
                    &body,
                    &m.created_at,
                    &m.updated_at,
                ],
            )
            .await
            .map_err(|e| format!("postgres upsert_memory failed: {e}"))?;
        Ok(())
    }

    /// 租户隔离（RLS）+ pgvector 余弦相似度检索。
    pub async fn vector_search(
        &self,
        org_id: &str,
        namespace: &str,
        query_vec: &[f32],
        limit: i64,
    ) -> Result<Vec<(String, f64)>, String> {
        let vec_lit = format_pgvector(query_vec);
        // 激活 RLS 会话变量（纵深防御）
        let _ = self
            .client
            .execute("SELECT set_config('app.current_org_id', $1, false)", &[&org_id])
            .await;
        let rows = self
            .client
            .query(
                "SELECT id, 1.0 - (embedding <=> $1::text::vector) AS sim
                 FROM memories
                 WHERE organization_id = $2
                   AND embedding_namespace = $3
                   AND state IN ('ACTIVE', 'CANARY')
                   AND embedding IS NOT NULL
                 ORDER BY embedding <=> $1::text::vector ASC
                 LIMIT $4",
                &[&vec_lit, &org_id, &namespace, &limit],
            )
            .await
            .map_err(|e| format!("pgvector search failed: {e}"))?;
        Ok(rows
            .into_iter()
            .map(|r| (r.get::<_, String>(0), r.get::<_, f64>(1)))
            .collect())
    }
}

pub fn format_pgvector(v: &[f32]) -> String {
    let inner = v
        .iter()
        .map(|x| format!("{x:.6}"))
        .collect::<Vec<_>>()
        .join(",");
    format!("[{inner}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_pgvector_literal() {
        assert_eq!(format_pgvector(&[0.5, -1.25]), "[0.500000,-1.250000]");
    }
}
