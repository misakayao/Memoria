-- 知微 Memoria · 企业服务端开发/测试用 SQLite Schema（与 PostgreSQL 0001_enterprise_init.sql 同构）

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS organizations (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    code        TEXT NOT NULL UNIQUE,
    status      TEXT NOT NULL DEFAULT 'ACTIVE',
    created_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    email         TEXT NOT NULL UNIQUE,
    display_name  TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'ACTIVE',
    created_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS teams (
    id               TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL,
    name             TEXT NOT NULL,
    code             TEXT NOT NULL,
    status           TEXT NOT NULL DEFAULT 'ACTIVE',
    created_at       TEXT NOT NULL,
    UNIQUE (organization_id, code)
);

CREATE TABLE IF NOT EXISTS repositories (
    id                TEXT PRIMARY KEY,
    organization_id   TEXT NOT NULL,
    owner_team_id     TEXT NOT NULL,
    name              TEXT NOT NULL,
    external_repo_id  TEXT,
    status            TEXT NOT NULL DEFAULT 'ACTIVE',
    created_at        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS memberships (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL,
    organization_id  TEXT NOT NULL,
    team_id          TEXT,
    status           TEXT NOT NULL DEFAULT 'ACTIVE',
    created_at       TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ent_mem_user ON memberships(user_id, organization_id);

CREATE TABLE IF NOT EXISTS role_bindings (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL,
    role        TEXT NOT NULL,
    scope_kind  TEXT NOT NULL,
    scope_id    TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    UNIQUE (user_id, role, scope_kind, scope_id)
);

CREATE TABLE IF NOT EXISTS resource_grants (
    id               TEXT PRIMARY KEY,
    repo_id          TEXT NOT NULL,
    grantee_team_id  TEXT NOT NULL,
    permission       TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    UNIQUE (repo_id, grantee_team_id)
);

CREATE TABLE IF NOT EXISTS policies (
    id          TEXT PRIMARY KEY,
    scope_kind  TEXT NOT NULL,
    scope_id    TEXT NOT NULL,
    version     INTEGER NOT NULL DEFAULT 1,
    body        TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    UNIQUE (scope_kind, scope_id)
);

CREATE TABLE IF NOT EXISTS memories (
    id               TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL,
    team_id          TEXT,
    repo_id          TEXT,
    pool             TEXT NOT NULL CHECK (pool IN ('L2-Repo', 'L2-Team', 'L3-Org')),
    memory_type      TEXT NOT NULL,
    state            TEXT NOT NULL,
    trust            TEXT NOT NULL,
    priority         TEXT NOT NULL,
    title            TEXT NOT NULL,
    content_hash     TEXT NOT NULL,
    version          INTEGER NOT NULL DEFAULT 1,
    canary_ratio     REAL NOT NULL DEFAULT 0.15,
    hit_count        INTEGER NOT NULL DEFAULT 0,
    body             TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ent_memories_org ON memories(organization_id, pool, state);

CREATE VIRTUAL TABLE IF NOT EXISTS enterprise_fts USING fts5(
    memory_id UNINDEXED,
    organization_id UNINDEXED,
    tokens,
    tokenize = 'unicode61'
);

CREATE TABLE IF NOT EXISTS enterprise_vectors (
    memory_id       TEXT NOT NULL,
    namespace       TEXT NOT NULL,
    organization_id TEXT NOT NULL,
    dim             INTEGER NOT NULL,
    vector          BLOB NOT NULL,
    updated_at      TEXT NOT NULL,
    PRIMARY KEY (memory_id, namespace)
);

CREATE TABLE IF NOT EXISTS memory_versions (
    memory_id   TEXT NOT NULL,
    version     INTEGER NOT NULL,
    body        TEXT NOT NULL,
    changed_at  TEXT NOT NULL,
    PRIMARY KEY (memory_id, version)
);

CREATE TABLE IF NOT EXISTS memory_relations (
    id           TEXT PRIMARY KEY,
    from_id      TEXT NOT NULL,
    to_id        TEXT NOT NULL,
    kind         TEXT NOT NULL,
    evidence_ref TEXT,
    created_at   TEXT NOT NULL,
    UNIQUE (from_id, to_id, kind)
);

CREATE TABLE IF NOT EXISTS evidence_records (
    id                  TEXT PRIMARY KEY,
    memory_id           TEXT NOT NULL,
    organization_id     TEXT NOT NULL,
    team_id             TEXT,
    repo_id             TEXT,
    contributor_hash    TEXT NOT NULL,
    task_id             TEXT NOT NULL,
    source_type         TEXT NOT NULL,
    source_id           TEXT NOT NULL,
    independence_key    TEXT NOT NULL,
    verification_status TEXT NOT NULL,
    body                TEXT NOT NULL,
    created_at          TEXT NOT NULL,
    UNIQUE (memory_id, independence_key)
);

CREATE TABLE IF NOT EXISTS promotion_records (
    id                TEXT PRIMARY KEY,
    idempotency_key   TEXT NOT NULL UNIQUE,
    organization_id   TEXT NOT NULL,
    team_id           TEXT,
    repo_id           TEXT,
    source_pool       TEXT NOT NULL,
    target_pool       TEXT NOT NULL,
    cluster_key       TEXT NOT NULL,
    status            TEXT NOT NULL,
    target_memory_id  TEXT,
    contributor_hash  TEXT NOT NULL,
    package           TEXT NOT NULL,
    reviewer_user_id  TEXT,
    review_note       TEXT,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ent_promo_org ON promotion_records(organization_id, status);
CREATE INDEX IF NOT EXISTS idx_ent_promo_cluster ON promotion_records(organization_id, cluster_key);

CREATE TABLE IF NOT EXISTS lifecycle_events (
    id               TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL,
    memory_id        TEXT NOT NULL,
    from_state       TEXT,
    to_state         TEXT NOT NULL,
    actor_user_id    TEXT,
    reason           TEXT NOT NULL,
    created_at       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id               TEXT PRIMARY KEY,
    actor_user_id    TEXT NOT NULL,
    organization_id  TEXT,
    action           TEXT NOT NULL,
    resource_type    TEXT NOT NULL,
    resource_id      TEXT NOT NULL,
    detail           TEXT NOT NULL DEFAULT '{}',
    created_at       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS retrieval_stats (
    trace_id         TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL,
    team_id          TEXT,
    repo_id          TEXT,
    hit_count        INTEGER NOT NULL,
    latency_ms       REAL NOT NULL,
    created_at       TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS skills (
    id                TEXT PRIMARY KEY,
    slug              TEXT NOT NULL UNIQUE,
    organization_id   TEXT NOT NULL,
    team_id           TEXT,
    source_memory_id  TEXT NOT NULL,
    status            TEXT NOT NULL DEFAULT 'CANDIDATE',
    body              TEXT NOT NULL,
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ent_skills_org ON skills(organization_id, status);
