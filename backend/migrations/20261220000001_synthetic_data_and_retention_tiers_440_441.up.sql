-- Issue #440: governed synthetic dataset for analytics development.
-- Synthetic records are linked (user -> match -> tournament result) but carry
-- only pseudonymous, non-identifying payloads. Generation is restricted to
-- non-production environments at the service boundary.
CREATE TABLE analytics_synthetic_datasets (
    dataset_name VARCHAR(100) PRIMARY KEY
        REFERENCES analytics_dataset_contracts(dataset_name) ON DELETE CASCADE,
    seed BIGINT NOT NULL CHECK (seed >= 0),
    record_count INTEGER NOT NULL CHECK (record_count BETWEEN 1 AND 100000),
    owner VARCHAR(200) NOT NULL,
    purpose TEXT NOT NULL,
    status VARCHAR(16) NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'purged')),
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE analytics_synthetic_records (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    dataset_name VARCHAR(100) NOT NULL
        REFERENCES analytics_synthetic_datasets(dataset_name) ON DELETE CASCADE,
    record_type VARCHAR(32) NOT NULL
        CHECK (record_type IN ('user', 'match', 'tournament_result')),
    record_key VARCHAR(120) NOT NULL,
    linked_key VARCHAR(120),
    payload JSONB NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    generated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (dataset_name, record_key)
);

CREATE INDEX idx_analytics_synthetic_records_linkage
    ON analytics_synthetic_records(dataset_name, record_type, linked_key);

CREATE TABLE analytics_synthetic_runs (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    dataset_name VARCHAR(100) NOT NULL,
    seed BIGINT NOT NULL CHECK (seed >= 0),
    requested_records INTEGER NOT NULL CHECK (requested_records >= 0),
    inserted_records INTEGER NOT NULL DEFAULT 0 CHECK (inserted_records >= 0),
    status VARCHAR(16) NOT NULL DEFAULT 'running'
        CHECK (status IN ('running', 'succeeded', 'failed')),
    reused BOOLEAN NOT NULL DEFAULT FALSE,
    checksum CHAR(64),
    error_code VARCHAR(64),
    started_by UUID REFERENCES users(id) ON DELETE SET NULL,
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ,
    UNIQUE (dataset_name, seed, requested_records, started_at)
);

CREATE INDEX idx_analytics_synthetic_runs_dataset
    ON analytics_synthetic_runs(dataset_name, started_at DESC);

-- Issue #441: retention tiers for raw event payloads, derived feature
-- payloads, and aggregate-layer state.
-- raw      -> analytics_quality_events (governed event payloads)
-- derived  -> analytics_feature_computations (feature input payloads)
-- aggregate-> analytics_quality_scorecards history only; cumulative aggregate
--             tables are preserved and every run proves they are untouched.
CREATE TABLE analytics_retention_tier_policies (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    dataset_name VARCHAR(100) NOT NULL
        REFERENCES analytics_dataset_contracts(dataset_name) ON DELETE CASCADE,
    tier VARCHAR(16) NOT NULL
        CHECK (tier IN ('raw', 'derived', 'aggregate')),
    target_table VARCHAR(100) NOT NULL,
    retention_days INTEGER NOT NULL CHECK (retention_days > 0),
    owner VARCHAR(200) NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (dataset_name, tier),
    CHECK (
        (tier = 'raw' AND target_table = 'analytics_quality_events')
        OR (tier = 'derived' AND target_table = 'analytics_feature_computations')
        OR (tier = 'aggregate' AND target_table = 'analytics_quality_scorecards')
    )
);

-- Seed one policy per tier for every already-governed dataset. Raw keeps the
-- contract retention window; derived payloads and aggregate history get
-- longer windows because they no longer contain event-level identifiers.
INSERT INTO analytics_retention_tier_policies
    (dataset_name, tier, target_table, retention_days, owner)
SELECT dataset_name, 'raw', 'analytics_quality_events', retention_days, owner
FROM analytics_dataset_contracts
ON CONFLICT (dataset_name, tier) DO NOTHING;

INSERT INTO analytics_retention_tier_policies
    (dataset_name, tier, target_table, retention_days, owner)
SELECT dataset_name, 'derived', 'analytics_feature_computations',
       GREATEST(retention_days * 2, 180), owner
FROM analytics_dataset_contracts
ON CONFLICT (dataset_name, tier) DO NOTHING;

INSERT INTO analytics_retention_tier_policies
    (dataset_name, tier, target_table, retention_days, owner)
SELECT dataset_name, 'aggregate', 'analytics_quality_scorecards',
       GREATEST(retention_days * 4, 365), owner
FROM analytics_dataset_contracts
ON CONFLICT (dataset_name, tier) DO NOTHING;

-- Retention runs become tier-aware; tier policies link through a dedicated
-- reference so the legacy raw-policy ledger keeps working unchanged.
ALTER TABLE analytics_retention_runs
    ALTER COLUMN policy_id DROP NOT NULL,
    ADD COLUMN tier VARCHAR(16) NOT NULL DEFAULT 'raw'
        CHECK (tier IN ('raw', 'derived', 'aggregate')),
    ADD COLUMN tier_policy_id UUID
        REFERENCES analytics_retention_tier_policies(id) ON DELETE SET NULL;

-- Automated proof-of-purge completion: every executed tier purge records the
-- eligible rows before deletion, the deleted count, and the eligible rows
-- remaining afterwards. A successful purge must leave zero eligible rows.
CREATE TABLE analytics_retention_purge_proofs (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    dataset_name VARCHAR(100) NOT NULL,
    tier VARCHAR(16) NOT NULL CHECK (tier IN ('raw', 'derived', 'aggregate')),
    target_table VARCHAR(100) NOT NULL,
    run_id UUID REFERENCES analytics_retention_runs(id) ON DELETE SET NULL,
    eligible_before BIGINT NOT NULL DEFAULT 0 CHECK (eligible_before >= 0),
    deleted_count BIGINT NOT NULL DEFAULT 0 CHECK (deleted_count >= 0),
    eligible_after BIGINT NOT NULL DEFAULT 0 CHECK (eligible_after >= 0),
    aggregates_preserved BOOLEAN NOT NULL DEFAULT TRUE,
    watermark TIMESTAMPTZ,
    status VARCHAR(16) NOT NULL
        CHECK (status IN ('verified', 'incomplete', 'dry_run')),
    completed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_analytics_retention_purge_proofs_dataset
    ON analytics_retention_purge_proofs(dataset_name, tier, completed_at DESC);

COMMENT ON TABLE analytics_synthetic_datasets IS
    'Governed synthetic dataset specifications; generation is refused in production environments.';
COMMENT ON TABLE analytics_synthetic_records IS
    'Linked, pseudonymous synthetic records for analytics development; payloads never contain personal data.';
COMMENT ON TABLE analytics_synthetic_runs IS
    'Ledger of synthetic generation runs; identical (dataset, seed, count) requests reuse the recorded run.';
COMMENT ON TABLE analytics_retention_tier_policies IS
    'Per-dataset retention tiers: raw event payloads, derived feature payloads, aggregate-layer history.';
COMMENT ON TABLE analytics_retention_purge_proofs IS
    'Automated proof that a retention purge completed: eligible rows remaining must be zero for verified runs.';
