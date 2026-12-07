-- 知微 Memoria · 企业服务端存储 Schema v1（PostgreSQL 16 + pgvector + RLS）
-- 覆盖设计文档 12.2 全部 16 张核心表。

CREATE EXTENSION IF NOT EXISTS vector;

CREATE TABLE IF NOT EXISTS organizations (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    code        TEXT NOT NULL UNIQUE,
    status      TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (status IN ('ACTIVE', 'DISABLED')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS users (
    id            TEXT PRIMARY KEY,
    email         TEXT NOT NULL UNIQUE,
    display_name  TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (status IN ('ACTIVE', 'DISABLED')),
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS teams (
    id               TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL REFERENCES organizations(id),
    name             TEXT NOT NULL,
    code             TEXT NOT NULL,
    status           TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (status IN ('ACTIVE', 'DISABLED')),
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, code)
);
CREATE INDEX IF NOT EXISTS idx_teams_org ON teams(organization_id);

CREATE TABLE IF NOT EXISTS repositories (
    id                TEXT PRIMARY KEY,
    organization_id   TEXT NOT NULL REFERENCES organizations(id),
    owner_team_id     TEXT NOT NULL REFERENCES teams(id),
    name              TEXT NOT NULL,
    external_repo_id  TEXT,
    status            TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (status IN ('ACTIVE', 'DISABLED')),
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (organization_id, external_repo_id)
);
CREATE INDEX IF NOT EXISTS idx_repos_org_team ON repositories(organization_id, owner_team_id);

CREATE TABLE IF NOT EXISTS memberships (
    id               TEXT PRIMARY KEY,
    user_id          TEXT NOT NULL REFERENCES users(id),
    organization_id  TEXT NOT NULL REFERENCES organizations(id),
    team_id          TEXT REFERENCES teams(id),
    status           TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (status IN ('ACTIVE', 'INVITED', 'REVOKED')),
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_memberships_user ON memberships(user_id, organization_id);

CREATE TABLE IF NOT EXISTS role_bindings (
    id          TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL REFERENCES users(id),
    role        TEXT NOT NULL,
    scope_kind  TEXT NOT NULL CHECK (scope_kind IN ('PLATFORM', 'ORGANIZATION', 'TEAM', 'REPOSITORY')),
    scope_id    TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (user_id, role, scope_kind, scope_id)
);
CREATE INDEX IF NOT EXISTS idx_role_bindings_user ON role_bindings(user_id);

CREATE TABLE IF NOT EXISTS resource_grants (
    id               TEXT PRIMARY KEY,
    repo_id          TEXT NOT NULL REFERENCES repositories(id),
    grantee_team_id  TEXT NOT NULL REFERENCES teams(id),
    permission       TEXT NOT NULL CHECK (permission IN ('READ', 'WRITE')),
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (repo_id, grantee_team_id)
);

CREATE TABLE IF NOT EXISTS policies (
    id          TEXT PRIMARY KEY,
    scope_kind  TEXT NOT NULL CHECK (scope_kind IN ('PLATFORM', 'ORGANIZATION', 'TEAM', 'REPOSITORY')),
    scope_id    TEXT NOT NULL,
    version     BIGINT NOT NULL DEFAULT 1,
    body        JSONB NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (scope_kind, scope_id)
);

-- L2-Repo / L2-Team / L3-Org 共享记忆表（绝不存储 L0/L1）
CREATE TABLE IF NOT EXISTS memories (
    id                  TEXT PRIMARY KEY,
    organization_id     TEXT NOT NULL REFERENCES organizations(id),
    team_id             TEXT REFERENCES teams(id),
    repo_id             TEXT REFERENCES repositories(id),
    pool                TEXT NOT NULL CHECK (pool IN ('L2-Repo', 'L2-Team', 'L3-Org')),
    memory_type         TEXT NOT NULL,
    state               TEXT NOT NULL,
    trust               TEXT NOT NULL,
    priority            TEXT NOT NULL,
    title               TEXT NOT NULL,
    content_hash        TEXT NOT NULL,
    version             BIGINT NOT NULL DEFAULT 1,
    canary_ratio        DOUBLE PRECISION NOT NULL DEFAULT 0.15,
    hit_count           BIGINT NOT NULL DEFAULT 0,
    tokens_tsvector     TSVECTOR,
    embedding           vector(256),
    embedding_namespace TEXT,
    body                JSONB NOT NULL,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_memories_org_pool_state ON memories(organization_id, pool, state);
CREATE INDEX IF NOT EXISTS idx_memories_team ON memories(organization_id, team_id);
CREATE INDEX IF NOT EXISTS idx_memories_repo ON memories(organization_id, repo_id);
CREATE INDEX IF NOT EXISTS idx_memories_fts ON memories USING GIN(tokens_tsvector);

CREATE TABLE IF NOT EXISTS memory_versions (
    memory_id   TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    version     BIGINT NOT NULL,
    body        JSONB NOT NULL,
    changed_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (memory_id, version)
);

CREATE TABLE IF NOT EXISTS memory_relations (
    id           TEXT PRIMARY KEY,
    from_id      TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    to_id        TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL,
    evidence_ref TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (from_id, to_id, kind)
);

CREATE TABLE IF NOT EXISTS evidence_records (
    id                   TEXT PRIMARY KEY,
    memory_id            TEXT NOT NULL,
    organization_id      TEXT NOT NULL,
    team_id              TEXT,
    repo_id              TEXT,
    contributor_hash     TEXT NOT NULL,
    task_id              TEXT NOT NULL,
    source_type          TEXT NOT NULL,
    source_id            TEXT NOT NULL,
    independence_key     TEXT NOT NULL,
    verification_status  TEXT NOT NULL,
    body                 JSONB NOT NULL,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (memory_id, independence_key)
);
CREATE INDEX IF NOT EXISTS idx_evidence_mem ON evidence_records(memory_id);

CREATE TABLE IF NOT EXISTS promotion_records (
    id                    TEXT PRIMARY KEY,
    idempotency_key       TEXT NOT NULL UNIQUE,
    organization_id       TEXT NOT NULL REFERENCES organizations(id),
    team_id               TEXT REFERENCES teams(id),
    repo_id               TEXT REFERENCES repositories(id),
    source_pool           TEXT NOT NULL,
    target_pool           TEXT NOT NULL CHECK (target_pool IN ('L2-Repo', 'L2-Team', 'L3-Org')),
    cluster_key           TEXT NOT NULL,
    status                TEXT NOT NULL CHECK (status IN ('PENDING', 'APPROVED', 'REJECTED', 'MERGED')),
    target_memory_id      TEXT REFERENCES memories(id),
    contributor_hash      TEXT NOT NULL,
    package               JSONB NOT NULL,
    reviewer_user_id      TEXT,
    review_note           TEXT,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_promo_org_status ON promotion_records(organization_id, status);
CREATE INDEX IF NOT EXISTS idx_promo_cluster ON promotion_records(organization_id, cluster_key);

CREATE TABLE IF NOT EXISTS lifecycle_events (
    id               TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL,
    memory_id        TEXT NOT NULL,
    from_state       TEXT,
    to_state         TEXT NOT NULL,
    actor_user_id    TEXT,
    reason           TEXT NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id               TEXT PRIMARY KEY,
    actor_user_id    TEXT NOT NULL,
    organization_id  TEXT,
    action           TEXT NOT NULL,
    resource_type    TEXT NOT NULL,
    resource_id      TEXT NOT NULL,
    detail           JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_audit_org_ts ON audit_logs(organization_id, created_at DESC);

CREATE TABLE IF NOT EXISTS retrieval_stats (
    trace_id         TEXT PRIMARY KEY,
    organization_id  TEXT NOT NULL,
    team_id          TEXT,
    repo_id          TEXT,
    hit_count        INTEGER NOT NULL,
    latency_ms       DOUBLE PRECISION NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Phase 3: Memory -> Knowledge -> Capability / Skill 资产表
CREATE TABLE IF NOT EXISTS skills (
    id                TEXT PRIMARY KEY,
    slug              TEXT NOT NULL UNIQUE,
    organization_id   TEXT NOT NULL REFERENCES organizations(id),
    team_id           TEXT REFERENCES teams(id),
    source_memory_id  TEXT NOT NULL REFERENCES memories(id),
    status            TEXT NOT NULL DEFAULT 'CANDIDATE' CHECK (status IN ('CANDIDATE', 'PUBLISHED', 'DEPRECATED')),
    body              JSONB NOT NULL,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS idx_skills_org ON skills(organization_id, status);

-- Row-Level Security 纵深防御（应用层设置 app.current_org_id 后生效）
ALTER TABLE memories ENABLE ROW LEVEL SECURITY;
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_policies WHERE tablename = 'memories' AND policyname = 'memories_org_isolation') THEN
        CREATE POLICY memories_org_isolation ON memories
            USING (
                current_setting('app.current_org_id', true) IS NULL
                OR current_setting('app.current_org_id', true) = ''
                OR organization_id = current_setting('app.current_org_id', true)
            );
    END IF;
END $$;
