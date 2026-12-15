-- 知微 Memoria · 本地存储 Schema v1（SQLite + FTS5）
-- L0 原始事件与 L1 个人记忆默认只保存在本机。

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS l0_events (
    event_id    TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL,
    team_id     TEXT,
    repo_id     TEXT,
    session_id  TEXT NOT NULL,
    task_id     TEXT,
    agent_type  TEXT NOT NULL,
    event_type  TEXT NOT NULL,
    ts          TEXT NOT NULL,
    payload     TEXT NOT NULL DEFAULT '{}',
    distilled   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_l0_session ON l0_events(session_id, ts);
CREATE INDEX IF NOT EXISTS idx_l0_ts ON l0_events(ts);

-- L1-Personal 与 L1-Repo 合并单表（ADR-023），pool 列区分
CREATE TABLE IF NOT EXISTS l1_memories (
    id            TEXT PRIMARY KEY,
    user_id       TEXT NOT NULL,
    repo_id       TEXT,
    pool          TEXT NOT NULL CHECK (pool IN ('L1-Personal', 'L1-Repo')),
    memory_type   TEXT NOT NULL,
    state         TEXT NOT NULL,
    trust         TEXT NOT NULL,
    priority      TEXT NOT NULL,
    title         TEXT NOT NULL,
    content_hash  TEXT NOT NULL,
    version       INTEGER NOT NULL DEFAULT 1,
    hit_count     INTEGER NOT NULL DEFAULT 0,
    body          TEXT NOT NULL,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    CHECK (pool <> 'L1-Repo' OR repo_id IS NOT NULL)
);
CREATE INDEX IF NOT EXISTS idx_l1_user_pool ON l1_memories(user_id, pool, state);
CREATE INDEX IF NOT EXISTS idx_l1_repo ON l1_memories(user_id, repo_id);
CREATE INDEX IF NOT EXISTS idx_l1_hash ON l1_memories(user_id, content_hash);

CREATE TABLE IF NOT EXISTS memory_versions (
    memory_id   TEXT NOT NULL,
    version     INTEGER NOT NULL,
    body        TEXT NOT NULL,
    changed_at  TEXT NOT NULL,
    PRIMARY KEY (memory_id, version)
);

-- 应用层预分词后写入（ADR-024）
CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(
    memory_id UNINDEXED,
    user_id UNINDEXED,
    tokens,
    tokenize = 'unicode61'
);

CREATE TABLE IF NOT EXISTS local_evidence (
    id          TEXT PRIMARY KEY,
    memory_id   TEXT NOT NULL,
    source_type TEXT NOT NULL,
    status      TEXT NOT NULL,
    body        TEXT NOT NULL,
    created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_evidence_memory ON local_evidence(memory_id);

CREATE TABLE IF NOT EXISTS memory_relations (
    id           TEXT PRIMARY KEY,
    from_id      TEXT NOT NULL,
    to_id        TEXT NOT NULL,
    kind         TEXT NOT NULL,
    evidence_ref TEXT,
    created_at   TEXT NOT NULL,
    UNIQUE (from_id, to_id, kind)
);

CREATE TABLE IF NOT EXISTS embedding_vectors (
    memory_id     TEXT NOT NULL,
    namespace     TEXT NOT NULL,
    user_id       TEXT NOT NULL,
    dim           INTEGER NOT NULL,
    vector        BLOB NOT NULL,
    content_hash  TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    PRIMARY KEY (memory_id, namespace)
);
CREATE INDEX IF NOT EXISTS idx_vec_ns ON embedding_vectors(user_id, namespace);

CREATE TABLE IF NOT EXISTS promotion_candidates (
    id           TEXT PRIMARY KEY,
    memory_id    TEXT NOT NULL,
    user_id      TEXT NOT NULL,
    target_pool  TEXT NOT NULL,
    status       TEXT NOT NULL,
    report       TEXT NOT NULL,
    package      TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    updated_at   TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS remote_memory_cache (
    id           TEXT PRIMARY KEY,
    pool         TEXT NOT NULL,
    version      INTEGER NOT NULL,
    content_hash TEXT NOT NULL,
    body         TEXT NOT NULL,
    fetched_at   TEXT NOT NULL,
    expires_at   TEXT
);

CREATE TABLE IF NOT EXISTS event_outbox (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    payload         TEXT NOT NULL,
    status          TEXT NOT NULL DEFAULT 'PENDING',
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at TEXT,
    last_error      TEXT,
    created_at      TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sync_metadata (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS lifecycle_events (
    id          TEXT PRIMARY KEY,
    memory_id   TEXT NOT NULL,
    from_state  TEXT,
    to_state    TEXT NOT NULL,
    reason      TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS retrieval_log (
    trace_id    TEXT PRIMARY KEY,
    user_id     TEXT NOT NULL,
    repo_id     TEXT,
    query       TEXT NOT NULL,
    hit_ids     TEXT NOT NULL,
    tokens      INTEGER NOT NULL,
    latency_ms  REAL NOT NULL,
    source      TEXT NOT NULL,
    created_at  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_retrieval_ts ON retrieval_log(created_at);

CREATE TABLE IF NOT EXISTS scan_checkpoints (
    source         TEXT NOT NULL,
    session_id     TEXT NOT NULL,
    content_hash   TEXT NOT NULL,
    engine         TEXT NOT NULL,
    proposal_count INTEGER NOT NULL DEFAULT 0,
    scanned_at     TEXT NOT NULL,
    PRIMARY KEY (source, session_id)
);
CREATE INDEX IF NOT EXISTS idx_scan_cp_engine ON scan_checkpoints(engine);
