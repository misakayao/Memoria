//! 知微 Memoria Enterprise Memory Server
//!
//! - 组织 / 团队 / 仓库多租户模型
//! - JWT (HS256 / OIDC-ready) 认证 + RBAC + ABAC 资源级授权
//! - L2-Repo / L2-Team / L3-Org 共享知识存储、混合检索与 Canary 灰度
//! - PromotionPackage 双重聚类、DLP 复检、审批与全链路审计

mod auth;
mod jwt;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use clap::Parser;
use memoria_core::brand;
use memoria_core::util::new_id;
use memoria_core::{
    EvidenceRecord, LifecycleState, MemoryPatch, MemoryRelation, MemoryScope, MemoryType,
    MemoryUnit, Pool, Priority, RelationKind, SourceKind, TrustLevel,
};
use memoria_distill::skill::synthesize_skill;
use memoria_embedding::{EmbeddingWorker, OpenAiEmbedConfig};
use memoria_governance::{cascade_rollback_ids, find_l3_candidates};
use memoria_organization::{
    authorize, resolve_policy, Action, AuditLog, EntityStatus, Membership, MembershipStatus,
    Organization, PolicyDocument, Principal, Repository, ResourceGrant, ResourceRef, Role,
    RoleBinding, ScopeKind, Team, User,
};
use memoria_retrieval::RetrievalEngine;
use memoria_security::sanitize;
use memoria_storage::enterprise::EnterpriseStore;
use memoria_storage::postgres::PostgresBackend;
use memoria_sync::{PromotionPackage, RemoteHit, RemoteRetrieveRequest, RemoteRetrieveResponse};
use serde::Deserialize;
use serde_json::json;
use tower_http::services::ServeDir;

const FALLBACK_CONSOLE_HTML: &str = include_str!("console_fallback.html");

#[derive(Parser, Debug)]
#[command(name = "memoria-server", about = "知微 Memoria Enterprise Memory Server")]
struct Args {
    #[arg(long, env = "MEMORIA_SERVER_BIND", default_value = "127.0.0.1:8080")]
    bind: String,
    #[arg(long, env = "MEMORIA_SERVER_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[arg(long, env = "MEMORIA_JWT_SECRET", default_value = "memoria-dev-secret-change-in-prod")]
    jwt_secret: String,
    /// 开启开发模式 Token 签发接口 (/api/v1/auth/dev-token)
    #[arg(long, env = "MEMORIA_DEV_AUTH", default_value_t = true)]
    dev_auth: bool,
    #[arg(long, env = "MEMORIA_ENTERPRISE_CONSOLE_DIR")]
    console_dir: Option<PathBuf>,
    /// 生产级 PostgreSQL + pgvector 连接串（不配置时使用嵌入式 SQLite）
    #[arg(long, env = "DATABASE_URL")]
    database_url: Option<String>,
    /// 生产级 OIDC Issuer（自动发现 /.well-known/openid-configuration）
    #[arg(long, env = "MEMORIA_OIDC_ISSUER")]
    oidc_issuer: Option<String>,
    /// 直接指定 OIDC JWKS URL
    #[arg(long, env = "MEMORIA_OIDC_JWKS_URL")]
    oidc_jwks_url: Option<String>,
    #[arg(long, env = "MEMORIA_OIDC_AUDIENCE")]
    oidc_audience: Option<String>,
    /// 启用网关信任头认证（适配 Kong/APISIX/Nginx/自研 SSO 网关）
    #[arg(long, env = "MEMORIA_TRUST_AUTH_HEADER", default_value_t = false)]
    trust_auth_header: bool,
    #[arg(long, env = "MEMORIA_AUTH_USER_HEADER", default_value = "x-auth-user")]
    auth_user_header: String,
    #[arg(long, env = "MEMORIA_GATEWAY_SECRET")]
    gateway_secret: Option<String>,
    /// 通用企业用户中心 Introspection Webhook 地址（POST {token} -> {active, sub, email, groups}）
    #[arg(long, env = "MEMORIA_AUTH_INTROSPECT_URL")]
    auth_introspect_url: Option<String>,
    #[arg(long, env = "MEMORIA_AUTH_INTROSPECT_SECRET")]
    auth_introspect_secret: Option<String>,
    /// 服务端统一 Embedding 服务地址（OpenAI 兼容 /v1）
    #[arg(long, env = "MEMORIA_EMBEDDING_URL")]
    embedding_url: Option<String>,
    #[arg(long, env = "MEMORIA_EMBEDDING_MODEL", default_value = "bge-m3")]
    embedding_model: String,
    #[arg(long, env = "MEMORIA_EMBEDDING_API_KEY")]
    embedding_api_key: Option<String>,
    #[arg(long, env = "MEMORIA_EMBEDDING_DIM", default_value_t = 1024)]
    embedding_dim: usize,
}

struct ServerState {
    store: EnterpriseStore,
    postgres: Option<PostgresBackend>,
    embedder: Arc<EmbeddingWorker>,
    auth_chain: Arc<auth::AuthChain>,
    jwt_secret: String,
    dev_auth: bool,
    started_at: chrono::DateTime<Utc>,
}

struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(m: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, m.into())
    }
    fn forbidden(m: impl Into<String>) -> Self {
        Self(StatusCode::FORBIDDEN, m.into())
    }
    fn not_found(m: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, m.into())
    }
    fn internal(e: impl std::fmt::Display) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn default_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("MemoriaServer")
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "memoria_server=info".into()),
        )
        .init();

    let args = Args::parse();
    let data_dir = args.data_dir.unwrap_or_else(default_data_dir);
    std::fs::create_dir_all(&data_dir)?;
    let store = EnterpriseStore::open(data_dir.join("enterprise-memory.db"))?;
    bootstrap_platform_admin(&store)?;

    let postgres = if let Some(url) = args.database_url.as_deref().filter(|s| !s.trim().is_empty()) {
        tracing::info!("connecting to PostgreSQL + pgvector backend...");
        match PostgresBackend::connect(url).await {
            Ok(pg) => {
                tracing::info!("PostgreSQL + pgvector + RLS connected and migrated");
                Some(pg)
            }
            Err(e) => {
                tracing::error!(error = %e, "failed to connect PostgreSQL, falling back to embedded store");
                None
            }
        }
    } else {
        None
    };

    let mut providers: Vec<Arc<dyn auth::IdentityProvider>> = Vec::new();
    if args.trust_auth_header {
        providers.push(Arc::new(auth::TrustedHeaderProvider {
            user_header: args.auth_user_header,
            email_header: "x-auth-email".into(),
            groups_header: "x-auth-groups".into(),
            gateway_secret: args.gateway_secret,
        }));
    }
    if args.oidc_issuer.is_some() || args.oidc_jwks_url.is_some() {
        match jwt::OidcJwksVerifier::from_config(args.oidc_issuer, args.oidc_jwks_url, args.oidc_audience) {
            Ok(v) => providers.push(Arc::new(auth::OidcJwksProvider {
                verifier: Arc::new(v),
            })),
            Err(e) => tracing::error!(error = %e, "OIDC JWKS init failed"),
        }
    }
    if let Some(url) = args.auth_introspect_url.filter(|s| !s.trim().is_empty()) {
        providers.push(Arc::new(auth::IntrospectionProvider {
            endpoint: url,
            client_secret: args.auth_introspect_secret,
        }));
    }
    if args.dev_auth || providers.is_empty() {
        providers.push(Arc::new(auth::Hs256JwtProvider {
            secret: args.jwt_secret.clone(),
        }));
    }
    let auth_chain = Arc::new(auth::AuthChain::new(providers));
    tracing::info!(providers = ?auth_chain.provider_names(), "authentication chain initialized");

    let embedder = if let Some(url) = args.embedding_url.filter(|s| !s.trim().is_empty()) {
        tracing::info!(url = %url, model = %args.embedding_model, "using OpenAI-compatible server embedder");
        Arc::new(EmbeddingWorker::openai_compatible(
            OpenAiEmbedConfig {
                base_url: url,
                model: args.embedding_model,
                api_key: args.embedding_api_key,
                dimension: args.embedding_dim,
                timeout_secs: 10,
            },
            true,
        ))
    } else {
        Arc::new(EmbeddingWorker::builtin(true))
    };

    let state = Arc::new(ServerState {
        store,
        postgres,
        embedder,
        auth_chain,
        jwt_secret: args.jwt_secret,
        dev_auth: args.dev_auth,
        started_at: Utc::now(),
    });

    let app = build_router(state, args.console_dir);
    let addr: SocketAddr = args.bind.parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(
        "{} ({}) Enterprise Server listening on http://{}",
        brand::PRODUCT_NAME_ZH,
        brand::PRODUCT_NAME_EN,
        addr
    );
    tracing::info!("Enterprise Console: http://{}/console", addr);
    axum::serve(listener, app).await?;
    Ok(())
}

fn bootstrap_platform_admin(store: &EnterpriseStore) -> anyhow::Result<()> {
    let now = Utc::now();
    store.upsert_user(&User {
        id: "platform-admin".into(),
        email: "admin@memoria.local".into(),
        display_name: "Platform Admin".into(),
        status: EntityStatus::Active,
        created_at: now,
    })?;
    store.add_role_binding(&RoleBinding {
        id: "rb-platform-admin".into(),
        user_id: "platform-admin".into(),
        role: Role::PlatformAdmin,
        scope_kind: ScopeKind::Platform,
        scope_id: "*".into(),
        created_at: now,
    })?;
    Ok(())
}

fn build_router(state: Arc<ServerState>, console_dir: Option<PathBuf>) -> Router {
    let protected = Router::new()
        // 组织管理
        .route("/orgs", get(list_orgs).post(create_org))
        .route("/orgs/{org_id}", get(get_org).patch(patch_org))
        .route("/orgs/{org_id}/teams", get(list_teams).post(create_team))
        .route("/orgs/{org_id}/members", get(list_org_members).post(add_org_member))
        .route("/orgs/{org_id}/policies", get(get_org_policy).put(put_org_policy))
        .route("/orgs/{org_id}/generalize", post(generalize_org_knowledge))
        .route("/orgs/{org_id}/sweep-expired", post(sweep_expired))
        .route("/orgs/{org_id}/cross-team-stats", get(cross_team_stats))
        // 团队与仓库
        .route("/teams/{team_id}", get(get_team))
        .route("/teams/{team_id}/members", get(list_team_members).post(add_team_member))
        .route("/teams/{team_id}/repos", get(list_team_repos).post(create_repo))
        .route("/repos/{repo_id}", get(get_repo))
        .route("/repos/{repo_id}/grants", post(grant_repo_access))
        // 知识管理与生命周期
        .route("/memories", get(list_memories).post(create_memory))
        .route("/memories/{id}", get(get_memory).patch(patch_memory))
        .route("/memories/{id}/quarantine", post(quarantine_memory))
        .route("/memories/{id}/activate", post(activate_memory))
        .route("/memories/{id}/supersede", post(supersede_memory))
        .route("/memories/{id}/revalidate", post(revalidate_memory))
        .route("/memories/{id}/rollback", post(rollback_memory))
        .route("/memories/{id}/synthesize-skill", post(synthesize_skill_handler))
        // 能力固化 (Skills)
        .route("/skills", get(list_skills))
        .route("/skills/{id}/publish", post(publish_skill))
        // 晋升与治理
        .route("/promotions", get(list_promotions).post(submit_promotion))
        .route("/promotions/{id}/approve", post(approve_promotion))
        .route("/promotions/{id}/reject", post(reject_promotion))
        // 混合检索、统计与审计
        .route("/retrieve", post(retrieve_memories))
        .route("/analytics", get(get_analytics))
        .route("/audit-logs", get(list_audit_logs))
        .route_layer(middleware::from_fn_with_state(state.clone(), jwt_auth));

    let console_dist = console_dir
        .or_else(|| {
            std::env::current_exe().ok().and_then(|exe| {
                let exe_dir = exe.parent()?;
                for rel in ["frontend/apps/enterprise-console/dist", "enterprise-console"] {
                    let cand = exe_dir.join(rel);
                    if cand.join("index.html").is_file() {
                        return Some(cand);
                    }
                }
                None
            })
        })
        .or_else(|| {
            let p = PathBuf::from("frontend/apps/enterprise-console/dist");
            p.join("index.html").is_file().then_some(p)
        });

    let mut app = Router::new()
        .route("/health", get(health))
        .route("/metrics", get(prometheus_metrics))
        .route("/api/v1/auth/dev-token", post(issue_dev_token))
        .nest("/api/v1", protected)
        .with_state(state);

    if let Some(dir) = console_dist {
        app = app.nest_service("/console", ServeDir::new(dir));
    } else {
        app = app.route("/console", get(|| async { Html(FALLBACK_CONSOLE_HTML) }));
    }
    app
}

/// 统一可插拔认证中间件（支持网关透传 / OIDC JWKS / Introspection Webhook / HS256 JWT + JIT 用户同步）。
async fn jwt_auth(
    State(st): State<Arc<ServerState>>,
    mut req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let headers = req.headers().clone();
    let chain = st.auth_chain.clone();
    let identity = tokio::task::spawn_blocking(move || chain.authenticate(&headers))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::UNAUTHORIZED)?;

    // JIT 用户同步：首次认证通过的外部用户自动落库
    let _ = st.store.upsert_user(&User {
        id: identity.user_id.clone(),
        email: identity
            .email
            .clone()
            .unwrap_or_else(|| format!("{}@external.local", identity.user_id)),
        display_name: identity
            .display_name
            .clone()
            .unwrap_or_else(|| identity.user_id.clone()),
        status: EntityStatus::Active,
        created_at: Utc::now(),
    });

    let principal = st
        .store
        .load_principal(&identity.user_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    req.extensions_mut().insert(principal);
    Ok(next.run(req).await)
}

async fn health(State(st): State<Arc<ServerState>>) -> impl IntoResponse {
    let pg_ok = match &st.postgres {
        Some(pg) => Some(pg.ping().await),
        None => None,
    };
    Json(json!({
        "status": "ok",
        "service": "memoria-server",
        "product": brand::PRODUCT_NAME_ZH,
        "version": brand::VERSION,
        "postgresEnabled": st.postgres.is_some(),
        "postgresHealthy": pg_ok,
        "authProviders": st.auth_chain.provider_names(),
        "startedAt": st.started_at,
    }))
}

async fn prometheus_metrics(State(st): State<Arc<ServerState>>) -> impl IntoResponse {
    let a = st.store.analytics(None).ok();
    let body = if let Some(a) = a {
        format!(
            "# HELP memoria_server_organizations_total Total organizations\n\
             # TYPE memoria_server_organizations_total gauge\n\
             memoria_server_organizations_total {}\n\
             # HELP memoria_server_memories_total Shared memories by pool\n\
             # TYPE memoria_server_memories_total gauge\n\
             memoria_server_memories_total{{pool=\"L2-Repo\"}} {}\n\
             memoria_server_memories_total{{pool=\"L2-Team\"}} {}\n\
             memoria_server_memories_total{{pool=\"L3-Org\"}} {}\n\
             # HELP memoria_server_canary_memories Canary rollout memories\n\
             # TYPE memoria_server_canary_memories gauge\n\
             memoria_server_canary_memories {}\n\
             # HELP memoria_server_pending_promotions Pending promotion requests\n\
             # TYPE memoria_server_pending_promotions gauge\n\
             memoria_server_pending_promotions {}\n\
             # HELP memoria_server_retrievals_total Enterprise retrieval calls\n\
             # TYPE memoria_server_retrievals_total counter\n\
             memoria_server_retrievals_total {}\n",
            a.organizations,
            a.l2_repo_memories,
            a.l2_team_memories,
            a.l3_org_memories,
            a.canary_memories,
            a.pending_promotions,
            a.retrieval_calls,
        )
    } else {
        String::new()
    };
    (
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        body,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DevTokenReq {
    user_id: String,
    email: Option<String>,
}

async fn issue_dev_token(
    State(st): State<Arc<ServerState>>,
    Json(req): Json<DevTokenReq>,
) -> Result<impl IntoResponse, ApiError> {
    if !st.dev_auth {
        return Err(ApiError::forbidden("dev-token endpoint disabled"));
    }
    let now = Utc::now().timestamp();
    let claims = jwt::Claims {
        sub: req.user_id.clone(),
        email: req.email,
        iss: None,
        aud: None,
        iat: now,
        exp: now + 86_400 * 7,
    };
    let token = jwt::sign_hs256(&claims, &st.jwt_secret).map_err(ApiError::internal)?;
    Ok(Json(json!({ "token": token, "userId": req.user_id })))
}

fn audit(
    store: &EnterpriseStore,
    actor: &str,
    org_id: Option<&str>,
    action: &str,
    resource_type: &str,
    resource_id: &str,
    detail: serde_json::Value,
) {
    let _ = store.record_audit(&AuditLog {
        id: new_id(),
        actor_user_id: actor.to_string(),
        organization_id: org_id.map(|s| s.to_string()),
        action: action.to_string(),
        resource_type: resource_type.to_string(),
        resource_id: resource_id.to_string(),
        detail,
        created_at: Utc::now(),
    });
}

// ==================== Organizations ====================

async fn list_orgs(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
) -> Result<impl IntoResponse, ApiError> {
    let all = st.store.list_orgs().map_err(ApiError::internal)?;
    let visible: Vec<Organization> = if p.is_platform_admin() {
        all
    } else {
        all.into_iter()
            .filter(|o| p.org_ids.contains(&o.id) || p.is_org_admin(&o.id))
            .collect()
    };
    Ok(Json(visible))
}

#[derive(Deserialize)]
struct CreateOrgReq {
    name: String,
    code: String,
}

async fn create_org(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Json(req): Json<CreateOrgReq>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManagePlatform, &ResourceRef::default()).map_err(ApiError::forbidden)?;
    let org = Organization {
        id: new_id(),
        name: req.name.trim().to_string(),
        code: req.code.trim().to_lowercase(),
        status: EntityStatus::Active,
        created_at: Utc::now(),
    };
    st.store.create_org(&org).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&org.id), "CREATE_ORG", "Organization", &org.id, json!({ "code": org.code }));
    Ok((StatusCode::CREATED, Json(org)))
}

async fn get_org(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    if !p.is_platform_admin() && !p.org_ids.contains(&org_id) && !p.is_org_admin(&org_id) {
        return Err(ApiError::forbidden("no access to organization"));
    }
    let org = st
        .store
        .get_org(&org_id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("organization not found"))?;
    Ok(Json(org))
}

#[derive(Deserialize)]
struct PatchOrgReq {
    name: Option<String>,
    status: Option<EntityStatus>,
}

async fn patch_org(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
    Json(req): Json<PatchOrgReq>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let org = st
        .store
        .update_org(&org_id, req.name.as_deref(), req.status)
        .map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&org_id), "UPDATE_ORG", "Organization", &org_id, json!({ "name": org.name }));
    Ok(Json(org))
}

// ==================== Teams, Members, Repos, Policies ====================

async fn list_teams(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    if !p.is_platform_admin() && !p.org_ids.contains(&org_id) && !p.is_org_admin(&org_id) {
        return Err(ApiError::forbidden("not a member of org"));
    }
    Ok(Json(st.store.list_teams(&org_id).map_err(ApiError::internal)?))
}

#[derive(Deserialize)]
struct CreateTeamReq {
    name: String,
    code: String,
}

async fn create_team(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
    Json(req): Json<CreateTeamReq>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let team = Team {
        id: new_id(),
        organization_id: org_id.clone(),
        name: req.name.trim().to_string(),
        code: req.code.trim().to_lowercase(),
        status: EntityStatus::Active,
        created_at: Utc::now(),
    };
    st.store.create_team(&team).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&org_id), "CREATE_TEAM", "Team", &team.id, json!({ "code": team.code }));
    Ok((StatusCode::CREATED, Json(team)))
}

async fn get_team(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(team_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let team = st
        .store
        .get_team(&team_id)
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::not_found("team not found"))?;
    if !p.is_platform_admin() && !p.org_ids.contains(&team.organization_id) && !p.is_org_admin(&team.organization_id) {
        return Err(ApiError::forbidden("no access to team"));
    }
    Ok(Json(team))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddMemberReq {
    user_id: String,
    email: Option<String>,
    display_name: Option<String>,
    role: Option<Role>,
}

async fn list_org_members(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    Ok(Json(st.store.list_members(&org_id, None).map_err(ApiError::internal)?))
}

async fn add_org_member(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
    Json(req): Json<AddMemberReq>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let now = Utc::now();
    st.store
        .upsert_user(&User {
            id: req.user_id.clone(),
            email: req.email.unwrap_or_else(|| format!("{}@memoria.local", req.user_id)),
            display_name: req.display_name.unwrap_or_else(|| req.user_id.clone()),
            status: EntityStatus::Active,
            created_at: now,
        })
        .map_err(ApiError::internal)?;
    let m = Membership {
        id: new_id(),
        user_id: req.user_id.clone(),
        organization_id: org_id.clone(),
        team_id: None,
        status: MembershipStatus::Active,
        created_at: now,
    };
    st.store.add_membership(&m).map_err(ApiError::internal)?;
    if let Some(role) = req.role {
        st.store
            .add_role_binding(&RoleBinding {
                id: new_id(),
                user_id: req.user_id.clone(),
                role,
                scope_kind: ScopeKind::Organization,
                scope_id: org_id.clone(),
                created_at: now,
            })
            .map_err(ApiError::internal)?;
    }
    audit(&st.store, &p.user_id, Some(&org_id), "ADD_ORG_MEMBER", "Membership", &m.id, json!({ "userId": m.user_id, "role": req.role }));
    Ok((StatusCode::CREATED, Json(m)))
}

async fn list_team_members(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(team_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let team = st.store.get_team(&team_id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("team not found"))?;
    authorize(&p, Action::ManageTeam, &ResourceRef { org_id: Some(&team.organization_id), team_id: Some(&team_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    Ok(Json(st.store.list_members(&team.organization_id, Some(&team_id)).map_err(ApiError::internal)?))
}

async fn add_team_member(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(team_id): Path<String>,
    Json(req): Json<AddMemberReq>,
) -> Result<impl IntoResponse, ApiError> {
    let team = st.store.get_team(&team_id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("team not found"))?;
    authorize(&p, Action::ManageTeam, &ResourceRef { org_id: Some(&team.organization_id), team_id: Some(&team_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let now = Utc::now();
    st.store
        .upsert_user(&User {
            id: req.user_id.clone(),
            email: req.email.unwrap_or_else(|| format!("{}@memoria.local", req.user_id)),
            display_name: req.display_name.unwrap_or_else(|| req.user_id.clone()),
            status: EntityStatus::Active,
            created_at: now,
        })
        .map_err(ApiError::internal)?;
    let m = Membership {
        id: new_id(),
        user_id: req.user_id.clone(),
        organization_id: team.organization_id.clone(),
        team_id: Some(team_id.clone()),
        status: MembershipStatus::Active,
        created_at: now,
    };
    st.store.add_membership(&m).map_err(ApiError::internal)?;
    if let Some(role) = req.role {
        st.store
            .add_role_binding(&RoleBinding {
                id: new_id(),
                user_id: req.user_id.clone(),
                role,
                scope_kind: ScopeKind::Team,
                scope_id: team_id.clone(),
                created_at: now,
            })
            .map_err(ApiError::internal)?;
    }
    audit(&st.store, &p.user_id, Some(&team.organization_id), "ADD_TEAM_MEMBER", "Membership", &m.id, json!({ "teamId": team_id, "userId": m.user_id }));
    Ok((StatusCode::CREATED, Json(m)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateRepoReq {
    name: String,
    external_repo_id: Option<String>,
}

async fn list_team_repos(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(team_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let team = st.store.get_team(&team_id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("team not found"))?;
    if !p.is_platform_admin() && !p.org_ids.contains(&team.organization_id) && !p.is_org_admin(&team.organization_id) {
        return Err(ApiError::forbidden("no access"));
    }
    Ok(Json(st.store.list_repos(&team_id).map_err(ApiError::internal)?))
}

async fn create_repo(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(team_id): Path<String>,
    Json(req): Json<CreateRepoReq>,
) -> Result<impl IntoResponse, ApiError> {
    let team = st.store.get_team(&team_id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("team not found"))?;
    authorize(&p, Action::ManageTeam, &ResourceRef { org_id: Some(&team.organization_id), team_id: Some(&team_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let repo = Repository {
        id: new_id(),
        organization_id: team.organization_id.clone(),
        owner_team_id: team_id,
        name: req.name.trim().to_string(),
        external_repo_id: req.external_repo_id,
        status: EntityStatus::Active,
        created_at: Utc::now(),
    };
    st.store.create_repo(&repo).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&repo.organization_id), "CREATE_REPO", "Repository", &repo.id, json!({ "name": repo.name }));
    Ok((StatusCode::CREATED, Json(repo)))
}

async fn get_repo(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(repo_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let repo = st.store.get_repo(&repo_id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("repo not found"))?;
    if !p.is_platform_admin() && !p.is_org_admin(&repo.organization_id) && !p.can_access_repo(Some(&repo.owner_team_id), &repo.id) {
        return Err(ApiError::forbidden("no access to repository"));
    }
    Ok(Json(repo))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GrantRepoReq {
    grantee_team_id: String,
    permission: Option<String>,
}

async fn grant_repo_access(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(repo_id): Path<String>,
    Json(req): Json<GrantRepoReq>,
) -> Result<impl IntoResponse, ApiError> {
    let repo = st.store.get_repo(&repo_id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("repo not found"))?;
    authorize(
        &p,
        Action::ManageRepo,
        &ResourceRef {
            org_id: Some(&repo.organization_id),
            team_id: Some(&repo.owner_team_id),
            repo_id: Some(&repo.id),
            pool: None,
        },
    )
    .map_err(ApiError::forbidden)?;
    let grant = ResourceGrant {
        id: new_id(),
        repo_id: repo.id.clone(),
        grantee_team_id: req.grantee_team_id,
        permission: req.permission.unwrap_or_else(|| "READ".into()),
        created_at: Utc::now(),
    };
    st.store.add_resource_grant(&grant).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&repo.organization_id), "GRANT_REPO", "ResourceGrant", &grant.id, json!({ "repoId": repo.id, "granteeTeamId": grant.grantee_team_id }));
    Ok((StatusCode::CREATED, Json(grant)))
}

async fn get_org_policy(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let doc = st.store.get_policy(ScopeKind::Organization, &org_id).map_err(ApiError::internal)?;
    let effective = resolve_policy(&doc.clone().into_iter().collect::<Vec<_>>());
    Ok(Json(json!({ "policy": doc, "effective": effective })))
}

async fn put_org_policy(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
    Json(mut doc): Json<PolicyDocument>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    doc.scope_kind = ScopeKind::Organization;
    doc.scope_id = org_id.clone();
    doc.updated_at = Utc::now();
    if doc.id.is_empty() {
        doc.id = new_id();
    }
    st.store.upsert_policy(&doc).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&org_id), "UPDATE_POLICY", "Policy", &doc.id, json!({ "version": doc.version }));
    Ok(Json(doc))
}

// ==================== Shared Memories & Lifecycle ====================

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemoryQuery {
    org_id: String,
    pool: Option<String>,
    team_id: Option<String>,
    repo_id: Option<String>,
}

async fn list_memories(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Query(q): Query<MemoryQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let pool = q.pool.as_deref().and_then(|s| s.parse().ok());
    let all = st
        .store
        .list_memories(&q.org_id, pool, q.team_id.as_deref(), q.repo_id.as_deref())
        .map_err(ApiError::internal)?;
    let visible: Vec<MemoryUnit> = all
        .into_iter()
        .filter(|m| {
            authorize(
                &p,
                Action::ReadMemory,
                &ResourceRef {
                    org_id: m.scope.organization_id.as_deref(),
                    team_id: m.scope.team_id.as_deref(),
                    repo_id: m.scope.repo_id.as_deref(),
                    pool: Some(m.pool),
                },
            )
            .is_ok()
        })
        .collect();
    Ok(Json(visible))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateSharedMemoryReq {
    organization_id: String,
    team_id: Option<String>,
    repo_id: Option<String>,
    pool: Pool,
    memory_type: MemoryType,
    title: String,
    problem: String,
    root_cause: Option<String>,
    solution: String,
    anti_pattern: Option<String>,
    #[serde(default)]
    applicability: Vec<String>,
    #[serde(default)]
    tech_stack: Vec<String>,
    #[serde(default)]
    error_codes: Vec<String>,
    priority: Option<Priority>,
    trust: Option<TrustLevel>,
    state: Option<LifecycleState>,
}

async fn create_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Json(req): Json<CreateSharedMemoryReq>,
) -> Result<impl IntoResponse, ApiError> {
    if req.pool.is_local() {
        return Err(ApiError::bad("enterprise server only accepts L2/L3 pools"));
    }
    authorize(
        &p,
        Action::WriteMemory,
        &ResourceRef {
            org_id: Some(&req.organization_id),
            team_id: req.team_id.as_deref(),
            repo_id: req.repo_id.as_deref(),
            pool: Some(req.pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    let now = Utc::now();
    let mut m = MemoryUnit {
        id: new_id(),
        pool: req.pool,
        memory_type: req.memory_type,
        title: req.title.trim().to_string(),
        problem: req.problem.trim().to_string(),
        root_cause: req.root_cause,
        solution: req.solution.trim().to_string(),
        anti_pattern: req.anti_pattern,
        applicability: req.applicability,
        limitations: Vec::new(),
        tags: Vec::new(),
        scope: MemoryScope {
            user_id: p.user_id.clone(),
            repo_id: req.repo_id,
            team_id: req.team_id,
            organization_id: Some(req.organization_id.clone()),
            path_globs: Vec::new(),
            symbols: Vec::new(),
            error_codes: req.error_codes,
            tech_stack: req.tech_stack,
        },
        trust: req.trust.unwrap_or(TrustLevel::Verified),
        state: req.state.unwrap_or(LifecycleState::Canary),
        priority: req
            .priority
            .unwrap_or_else(|| req.memory_type.default_priority(req.pool)),
        source_kind: SourceKind::Manual,
        version: 1,
        content_hash: String::new(),
        evidence_refs: Vec::new(),
        hit_count: 0,
        positive_feedback: 0,
        negative_feedback: 0,
        promotable: true,
        created_at: now,
        updated_at: now,
        last_hit_at: None,
        valid_until: None,
    };
    m.recompute_hash();
    m.validate().map_err(|e| ApiError::bad(e.to_string()))?;
    st.store.upsert_memory(&m, 0.15).map_err(ApiError::internal)?;
    index_enterprise_vector(&st, &m);
    let _ = st.store.record_lifecycle(&req.organization_id, &m.id, None, m.state, &p.user_id, "created");
    audit(&st.store, &p.user_id, Some(&req.organization_id), "CREATE_MEMORY", "Memory", &m.id, json!({ "pool": m.pool }));
    Ok((StatusCode::CREATED, Json(m)))
}

async fn get_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let m = st.store.get_memory(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("memory not found"))?;
    authorize(
        &p,
        Action::ReadMemory,
        &ResourceRef {
            org_id: m.scope.organization_id.as_deref(),
            team_id: m.scope.team_id.as_deref(),
            repo_id: m.scope.repo_id.as_deref(),
            pool: Some(m.pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    Ok(Json(m))
}

async fn patch_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(patch): Json<MemoryPatch>,
) -> Result<impl IntoResponse, ApiError> {
    let mut m = st.store.get_memory(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("memory not found"))?;
    authorize(
        &p,
        Action::WriteMemory,
        &ResourceRef {
            org_id: m.scope.organization_id.as_deref(),
            team_id: m.scope.team_id.as_deref(),
            repo_id: m.scope.repo_id.as_deref(),
            pool: Some(m.pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    let changed = m.apply_patch(patch).map_err(|e| ApiError::bad(e.to_string()))?;
    st.store.upsert_memory(&m, 1.0).map_err(ApiError::internal)?;
    if changed {
        index_enterprise_vector(&st, &m);
    }
    audit(&st.store, &p.user_id, m.scope.organization_id.as_deref(), "UPDATE_MEMORY", "Memory", &m.id, json!({ "version": m.version }));
    Ok(Json(m))
}

#[derive(Deserialize, Default)]
struct LifecycleActionReq {
    reason: Option<String>,
    new_memory_id: Option<String>,
}

async fn quarantine_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<LifecycleActionReq>,
) -> Result<impl IntoResponse, ApiError> {
    transition_memory(&st, &p, &id, LifecycleState::Quarantined, req.reason.as_deref().unwrap_or("quarantined"))
}

async fn activate_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<LifecycleActionReq>,
) -> Result<impl IntoResponse, ApiError> {
    transition_memory(&st, &p, &id, LifecycleState::Active, req.reason.as_deref().unwrap_or("activated"))
}

async fn supersede_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<LifecycleActionReq>,
) -> Result<impl IntoResponse, ApiError> {
    if let Some(newer) = &req.new_memory_id {
        let _ = st.store.add_relation(&MemoryRelation {
            id: new_id(),
            from_id: newer.clone(),
            to_id: id.clone(),
            kind: RelationKind::Supersedes,
            evidence_ref: req.reason.clone(),
            created_at: Utc::now(),
        });
    }
    transition_memory(&st, &p, &id, LifecycleState::Superseded, req.reason.as_deref().unwrap_or("superseded"))
}

fn transition_memory(
    st: &ServerState,
    p: &Principal,
    id: &str,
    target: LifecycleState,
    reason: &str,
) -> Result<Json<MemoryUnit>, ApiError> {
    let mut m = st.store.get_memory(id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("memory not found"))?;
    authorize(
        p,
        Action::CurateMemory,
        &ResourceRef {
            org_id: m.scope.organization_id.as_deref(),
            team_id: m.scope.team_id.as_deref(),
            repo_id: m.scope.repo_id.as_deref(),
            pool: Some(m.pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    let from = m.state;
    m.state = from.transition(target).map_err(|e| ApiError::bad(e.to_string()))?;
    m.updated_at = Utc::now();
    let ratio = if m.state == LifecycleState::Active { 1.0 } else { 0.15 };
    st.store.upsert_memory(&m, ratio).map_err(ApiError::internal)?;
    if let Some(oid) = m.scope.organization_id.as_deref() {
        let _ = st.store.record_lifecycle(oid, &m.id, Some(from), m.state, &p.user_id, reason);
        audit(&st.store, &p.user_id, Some(oid), "LIFECYCLE_TRANSITION", "Memory", &m.id, json!({ "from": from, "to": m.state, "reason": reason }));
    }
    Ok(Json(m))
}

// ==================== Promotions & Consensus Clustering ====================

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromoQuery {
    org_id: String,
    status: Option<String>,
}

async fn list_promotions(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Query(q): Query<PromoQuery>,
) -> Result<impl IntoResponse, ApiError> {
    if !p.is_platform_admin() && !p.org_ids.contains(&q.org_id) && !p.is_org_admin(&q.org_id) {
        return Err(ApiError::forbidden("no access to org promotions"));
    }
    Ok(Json(st.store.list_promotions(&q.org_id, q.status.as_deref()).map_err(ApiError::internal)?))
}

async fn submit_promotion(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Json(mut pkg): Json<PromotionPackage>,
) -> Result<impl IntoResponse, ApiError> {
    if pkg.memory_type == MemoryType::Preference {
        return Err(ApiError::bad("PREFERENCE is never promotable"));
    }
    if pkg.target_pool.is_local() {
        return Err(ApiError::bad("target pool must be L2/L3"));
    }
    authorize(
        &p,
        Action::SubmitPromotion,
        &ResourceRef {
            org_id: Some(&pkg.organization_id),
            team_id: pkg.team_id.as_deref(),
            repo_id: pkg.repo_id.as_deref(),
            pool: Some(pkg.target_pool),
        },
    )
    .map_err(ApiError::forbidden)?;

    // 服务端 DLP 二次纵深脱敏
    pkg.title = sanitize(&pkg.title).0;
    pkg.problem = sanitize(&pkg.problem).0;
    pkg.solution = sanitize(&pkg.solution).0;
    pkg.root_cause = pkg.root_cause.as_deref().map(|s| sanitize(s).0);
    pkg.anti_pattern = pkg.anti_pattern.as_deref().map(|s| sanitize(s).0);

    let (rec, cluster) = st.store.submit_promotion(&pkg).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&pkg.organization_id), "SUBMIT_PROMOTION", "Promotion", &rec.id, json!({ "cluster": cluster }));
    Ok((StatusCode::CREATED, Json(json!({ "promotion": rec, "cluster": cluster }))))
}

#[derive(Deserialize, Default)]
struct ReviewReq {
    note: Option<String>,
    canary_ratio: Option<f64>,
}

async fn approve_promotion(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<ReviewReq>,
) -> Result<impl IntoResponse, ApiError> {
    let rec = st.store.get_promotion(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("promotion not found"))?;
    authorize(
        &p,
        Action::ApprovePromotion,
        &ResourceRef {
            org_id: Some(&rec.organization_id),
            team_id: rec.team_id.as_deref(),
            repo_id: rec.repo_id.as_deref(),
            pool: Some(rec.target_pool),
        },
    )
    .map_err(ApiError::forbidden)?;

    let pkg = &rec.package;
    let now = Utc::now();
    // 新晋升知识默认进入 CANARY 灰度（设计文档 7.6）
    let mut mem = MemoryUnit {
        id: new_id(),
        pool: rec.target_pool,
        memory_type: pkg.memory_type,
        title: pkg.title.clone(),
        problem: pkg.problem.clone(),
        root_cause: pkg.root_cause.clone(),
        solution: pkg.solution.clone(),
        anti_pattern: pkg.anti_pattern.clone(),
        applicability: pkg.applicability.clone(),
        limitations: pkg.limitations.clone(),
        tags: pkg.tags.clone(),
        scope: MemoryScope {
            user_id: p.user_id.clone(),
            repo_id: rec.repo_id.clone(),
            team_id: rec.team_id.clone(),
            organization_id: Some(rec.organization_id.clone()),
            path_globs: pkg.path_globs.clone(),
            symbols: pkg.symbols.clone(),
            error_codes: pkg.error_codes.clone(),
            tech_stack: pkg.tech_stack.clone(),
        },
        trust: TrustLevel::Verified,
        state: LifecycleState::Canary,
        priority: pkg.memory_type.default_priority(rec.target_pool),
        source_kind: SourceKind::Experience,
        version: 1,
        content_hash: String::new(),
        evidence_refs: Vec::new(),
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
    let ratio = req.canary_ratio.unwrap_or(0.15).clamp(0.05, 1.0);
    st.store.upsert_memory(&mem, ratio).map_err(ApiError::internal)?;
    index_enterprise_vector(&st, &mem);

    for ev in &pkg.evidences {
        let _ = st.store.add_evidence(&EvidenceRecord {
            id: new_id(),
            memory_id: mem.id.clone(),
            organization_id: Some(rec.organization_id.clone()),
            team_id: rec.team_id.clone(),
            repo_id: rec.repo_id.clone(),
            contributor_hash: pkg.contributor_hash.clone(),
            task_id: ev.task_id.clone(),
            source_type: ev.source_type,
            source_id: ev.source_id.clone(),
            source_version: None,
            independence_key: ev.independence_key.clone(),
            verification_status: ev.verification_status,
            summary: ev.summary.clone(),
            verified_at: Some(now),
            created_at: now,
        });
    }

    st.store
        .update_promotion_status(&id, "APPROVED", Some(&mem.id), &p.user_id, req.note.as_deref())
        .map_err(ApiError::internal)?;
    let _ = st.store.record_lifecycle(&rec.organization_id, &mem.id, None, LifecycleState::Canary, &p.user_id, "approved from promotion");
    audit(&st.store, &p.user_id, Some(&rec.organization_id), "APPROVE_PROMOTION", "Promotion", &id, json!({ "memoryId": mem.id, "canaryRatio": ratio }));

    Ok(Json(json!({ "approved": true, "memory": mem })))
}

async fn reject_promotion(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<ReviewReq>,
) -> Result<impl IntoResponse, ApiError> {
    let rec = st.store.get_promotion(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("promotion not found"))?;
    authorize(
        &p,
        Action::ApprovePromotion,
        &ResourceRef {
            org_id: Some(&rec.organization_id),
            team_id: rec.team_id.as_deref(),
            repo_id: rec.repo_id.as_deref(),
            pool: Some(rec.target_pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    st.store
        .update_promotion_status(&id, "REJECTED", None, &p.user_id, req.note.as_deref())
        .map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&rec.organization_id), "REJECT_PROMOTION", "Promotion", &id, json!({ "note": req.note }));
    Ok(Json(json!({ "rejected": true })))
}

// ==================== Enterprise Retrieval, Analytics, Audit ====================

async fn retrieve_memories(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Json(req): Json<RemoteRetrieveRequest>,
) -> Result<impl IntoResponse, ApiError> {
    if !p.is_platform_admin() && !p.org_ids.contains(&req.organization_id) && !p.is_org_admin(&req.organization_id) {
        return Err(ApiError::forbidden("not a member of organization"));
    }
    let corpus = st.store.corpus_for(&req.organization_id, &p);
    let engine = RetrievalEngine::new(&corpus, Some(st.embedder.as_ref()));
    let res = engine.retrieve(&p.user_id, &req.context).map_err(ApiError::internal)?;
    let _ = st.store.log_retrieval_stat(
        &res.trace_id,
        &req.organization_id,
        req.team_id.as_deref(),
        req.context.repo_id.as_deref(),
        res.items.len(),
        res.latency_ms,
    );
    let hits: Vec<RemoteHit> = res
        .items
        .into_iter()
        .map(|i| RemoteHit {
            memory: i.memory,
            score: i.score,
            reasons: i.reasons,
        })
        .collect();
    Ok(Json(RemoteRetrieveResponse {
        trace_id: res.trace_id,
        hits,
        latency_ms: res.latency_ms,
    }))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct OrgOptQuery {
    org_id: Option<String>,
}

async fn get_analytics(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Query(q): Query<OrgOptQuery>,
) -> Result<impl IntoResponse, ApiError> {
    if let Some(oid) = q.org_id.as_deref() {
        if !p.is_platform_admin() && !p.org_ids.contains(oid) && !p.is_org_admin(oid) {
            return Err(ApiError::forbidden("no access to org analytics"));
        }
    } else if !p.is_platform_admin() {
        return Err(ApiError::forbidden("global analytics requires PLATFORM_ADMIN"));
    }
    Ok(Json(st.store.analytics(q.org_id.as_deref()).map_err(ApiError::internal)?))
}

async fn list_audit_logs(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Query(q): Query<OrgOptQuery>,
) -> Result<impl IntoResponse, ApiError> {
    if let Some(oid) = q.org_id.as_deref() {
        authorize(&p, Action::ViewAudit, &ResourceRef { org_id: Some(oid), ..Default::default() })
            .map_err(ApiError::forbidden)?;
    } else {
        authorize(&p, Action::ManagePlatform, &ResourceRef::default()).map_err(ApiError::forbidden)?;
    }
    Ok(Json(st.store.list_audit_logs(q.org_id.as_deref(), 200).map_err(ApiError::internal)?))
}

fn index_enterprise_vector(st: &ServerState, m: &MemoryUnit) {
    if let Some(oid) = m.scope.organization_id.as_deref() {
        if let Ok(v) = st.embedder.embed_one(&m.canonical_text()) {
            let ns = st.embedder.info().namespace();
            let _ = st.store.upsert_vector(oid, &m.id, &ns, &v);
        }
    }
}

// ==================== Phase 3: L3 Generalization, Revalidation, Cascade Rollback & Skills ====================

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct GeneralizeReq {
    #[serde(default)]
    commit: bool,
    min_teams: Option<usize>,
}

async fn generalize_org_knowledge(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
    Json(req): Json<GeneralizeReq>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(
        &p,
        Action::WriteMemory,
        &ResourceRef {
            org_id: Some(&org_id),
            pool: Some(Pool::L3Org),
            ..Default::default()
        },
    )
    .map_err(ApiError::forbidden)?;

    let policy_doc = st.store.get_policy(ScopeKind::Organization, &org_id).map_err(ApiError::internal)?;
    let eff = resolve_policy(&policy_doc.into_iter().collect::<Vec<_>>());
    let min_teams = req.min_teams.unwrap_or(eff.min_teams_l2_to_l3);

    let all_l2 = st
        .store
        .list_memories(&org_id, Some(Pool::L2Team), None, None)
        .map_err(ApiError::internal)?;
    let candidates = find_l3_candidates(&all_l2, min_teams);

    let mut created_l3 = Vec::new();
    if req.commit {
        let now = Utc::now();
        for c in &candidates {
            let mut m = MemoryUnit {
                id: new_id(),
                pool: Pool::L3Org,
                memory_type: c.memory_type,
                title: c.suggested_title.clone(),
                problem: c.problem.clone(),
                root_cause: c.root_cause.clone(),
                solution: c.solution.clone(),
                anti_pattern: c.anti_pattern.clone(),
                applicability: c.merged_applicability.clone(),
                limitations: Vec::new(),
                tags: vec!["l3-generalized".into()],
                scope: MemoryScope {
                    user_id: p.user_id.clone(),
                    repo_id: None,
                    team_id: None,
                    organization_id: Some(org_id.clone()),
                    path_globs: Vec::new(),
                    symbols: Vec::new(),
                    error_codes: Vec::new(),
                    tech_stack: c.merged_tech_stack.clone(),
                },
                trust: TrustLevel::Verified,
                state: LifecycleState::Canary,
                priority: c.memory_type.default_priority(Pool::L3Org),
                source_kind: SourceKind::Experience,
                version: 1,
                content_hash: String::new(),
                evidence_refs: c.source_memory_ids.clone(),
                hit_count: 0,
                positive_feedback: 0,
                negative_feedback: 0,
                promotable: false,
                created_at: now,
                updated_at: now,
                last_hit_at: None,
                valid_until: Some(now + chrono::Duration::days(180)),
            };
            m.recompute_hash();
            st.store.upsert_memory(&m, eff.canary_ratio).map_err(ApiError::internal)?;
            index_enterprise_vector(&st, &m);
            // 记录 DERIVED_FROM 血缘，支持后续级联回滚
            for src_id in &c.source_memory_ids {
                let _ = st.store.add_relation(&MemoryRelation {
                    id: new_id(),
                    from_id: m.id.clone(),
                    to_id: src_id.clone(),
                    kind: RelationKind::DerivedFrom,
                    evidence_ref: Some(c.cluster_key.clone()),
                    created_at: now,
                });
            }
            let _ = st.store.record_lifecycle(&org_id, &m.id, None, LifecycleState::Canary, &p.user_id, "L3 cross-team generalization");
            audit(&st.store, &p.user_id, Some(&org_id), "GENERALIZE_L3", "Memory", &m.id, json!({ "sourceTeams": c.source_team_ids, "cluster": c.cluster_key }));
            created_l3.push(m);
        }
    }

    Ok(Json(json!({
        "minTeamsRequired": min_teams,
        "candidates": candidates,
        "createdL3Memories": created_l3,
    })))
}

async fn sweep_expired(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    authorize(&p, Action::ManageOrg, &ResourceRef { org_id: Some(&org_id), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    let expired = st.store.sweep_expired(&org_id).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(&org_id), "SWEEP_EXPIRED", "Organization", &org_id, json!({ "expiredCount": expired.len() }));
    Ok(Json(json!({ "expiredIds": expired })))
}

async fn cross_team_stats(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(org_id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    if !p.is_platform_admin() && !p.org_ids.contains(&org_id) && !p.is_org_admin(&org_id) {
        return Err(ApiError::forbidden("no access to org stats"));
    }
    Ok(Json(st.store.cross_team_stats(&org_id).map_err(ApiError::internal)?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RevalidateReq {
    extend_days: Option<i64>,
    reason: Option<String>,
}

async fn revalidate_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<RevalidateReq>,
) -> Result<impl IntoResponse, ApiError> {
    let mut m = st.store.get_memory(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("memory not found"))?;
    authorize(
        &p,
        Action::CurateMemory,
        &ResourceRef {
            org_id: m.scope.organization_id.as_deref(),
            team_id: m.scope.team_id.as_deref(),
            repo_id: m.scope.repo_id.as_deref(),
            pool: Some(m.pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    let from = m.state;
    if m.state == LifecycleState::Expired {
        m.state = m.state.transition(LifecycleState::Active).map_err(|e| ApiError::bad(e.to_string()))?;
    }
    let days = req.extend_days.unwrap_or(90).clamp(7, 730);
    m.valid_until = Some(Utc::now() + chrono::Duration::days(days));
    m.updated_at = Utc::now();
    st.store.upsert_memory(&m, 1.0).map_err(ApiError::internal)?;
    if let Some(oid) = m.scope.organization_id.as_deref() {
        let reason = req.reason.as_deref().unwrap_or("revalidated");
        let _ = st.store.record_lifecycle(oid, &m.id, Some(from), m.state, &p.user_id, reason);
        audit(&st.store, &p.user_id, Some(oid), "REVALIDATE_MEMORY", "Memory", &m.id, json!({ "extendDays": days }));
    }
    Ok(Json(m))
}

async fn rollback_memory(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
    Json(req): Json<LifecycleActionReq>,
) -> Result<impl IntoResponse, ApiError> {
    let root = st.store.get_memory(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("memory not found"))?;
    authorize(
        &p,
        Action::CurateMemory,
        &ResourceRef {
            org_id: root.scope.organization_id.as_deref(),
            team_id: root.scope.team_id.as_deref(),
            repo_id: root.scope.repo_id.as_deref(),
            pool: Some(root.pool),
        },
    )
    .map_err(ApiError::forbidden)?;

    let rels = st.store.list_all_relations().map_err(ApiError::internal)?;
    let affected_ids = cascade_rollback_ids(&id, &rels);
    let reason = req.reason.as_deref().unwrap_or("cascade rollback");
    let mut quarantined = Vec::new();
    for mid in &affected_ids {
        if let Ok(Some(mut m)) = st.store.get_memory(mid) {
            if let Ok(next) = m.state.transition(LifecycleState::Quarantined) {
                let from = m.state;
                m.state = next;
                m.updated_at = Utc::now();
                let _ = st.store.upsert_memory(&m, 0.0);
                if let Some(oid) = m.scope.organization_id.as_deref() {
                    let _ = st.store.record_lifecycle(oid, &m.id, Some(from), next, &p.user_id, reason);
                }
                quarantined.push(m.id);
            }
        }
    }
    audit(&st.store, &p.user_id, root.scope.organization_id.as_deref(), "CASCADE_ROLLBACK", "Memory", &id, json!({ "quarantinedIds": quarantined, "reason": reason }));
    Ok(Json(json!({ "rootId": id, "quarantinedIds": quarantined })))
}

async fn synthesize_skill_handler(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let m = st.store.get_memory(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("memory not found"))?;
    authorize(
        &p,
        Action::ReadMemory,
        &ResourceRef {
            org_id: m.scope.organization_id.as_deref(),
            team_id: m.scope.team_id.as_deref(),
            repo_id: m.scope.repo_id.as_deref(),
            pool: Some(m.pool),
        },
    )
    .map_err(ApiError::forbidden)?;
    let skill = synthesize_skill(&m);
    st.store.save_skill(&skill).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, m.scope.organization_id.as_deref(), "SYNTHESIZE_SKILL", "Skill", &skill.id, json!({ "sourceMemoryId": m.id, "slug": skill.slug }));
    Ok((StatusCode::CREATED, Json(skill)))
}

async fn list_skills(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Query(q): Query<OrgOptQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let org_id = q.org_id.ok_or_else(|| ApiError::bad("missing orgId"))?;
    if !p.is_platform_admin() && !p.org_ids.contains(&org_id) && !p.is_org_admin(&org_id) {
        return Err(ApiError::forbidden("no access to org skills"));
    }
    Ok(Json(st.store.list_skills(&org_id).map_err(ApiError::internal)?))
}

async fn publish_skill(
    State(st): State<Arc<ServerState>>,
    axum::Extension(p): axum::Extension<Principal>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let mut skill = st.store.get_skill(&id).map_err(ApiError::internal)?.ok_or_else(|| ApiError::not_found("skill not found"))?;
    let org_id = skill.organization_id.as_deref().ok_or_else(|| ApiError::bad("skill missing org"))?;
    authorize(&p, Action::CurateMemory, &ResourceRef { org_id: Some(org_id), team_id: skill.team_id.as_deref(), pool: Some(skill.source_pool), ..Default::default() })
        .map_err(ApiError::forbidden)?;
    skill.status = "PUBLISHED".into();
    skill.updated_at = Utc::now();
    st.store.save_skill(&skill).map_err(ApiError::internal)?;
    audit(&st.store, &p.user_id, Some(org_id), "PUBLISH_SKILL", "Skill", &skill.id, json!({ "slug": skill.slug }));
    Ok(Json(skill))
}
