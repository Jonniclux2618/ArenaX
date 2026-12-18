-- Issue #432: canonical event-time / late-arrival policy
ALTER TABLE analytics_dataset_contracts
    ADD COLUMN event_time_field VARCHAR(100) NOT NULL DEFAULT 'event_at',
    ADD COLUMN processing_time_field VARCHAR(100) NOT NULL DEFAULT 'received_at',
    ADD COLUMN allowed_lateness_seconds INTEGER NOT NULL DEFAULT 300 CHECK (allowed_lateness_seconds >= 0),
    ADD COLUMN replay_window_seconds INTEGER NOT NULL DEFAULT 86400 CHECK (replay_window_seconds >= 0),
    ADD COLUMN correction_mode VARCHAR(32) NOT NULL DEFAULT 'reject'
        CHECK (correction_mode IN ('reject', 'accept_within_window'));

CREATE TABLE analytics_event_time_policies (
    dataset_name VARCHAR(100) PRIMARY KEY REFERENCES analytics_dataset_contracts(dataset_name) ON DELETE CASCADE,
    owner VARCHAR(200) NOT NULL,
    event_time_field VARCHAR(100) NOT NULL DEFAULT 'event_at',
    processing_time_field VARCHAR(100) NOT NULL DEFAULT 'received_at',
    allowed_lateness_seconds INTEGER NOT NULL DEFAULT 300 CHECK (allowed_lateness_seconds >= 0),
    replay_window_seconds INTEGER NOT NULL DEFAULT 86400 CHECK (replay_window_seconds >= 0),
    correction_mode VARCHAR(32) NOT NULL DEFAULT 'reject'
        CHECK (correction_mode IN ('reject', 'accept_within_window')),
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO analytics_event_time_policies
    (dataset_name, owner, event_time_field, processing_time_field, allowed_lateness_seconds, replay_window_seconds, correction_mode)
SELECT dataset_name, owner, event_time_field, processing_time_field, allowed_lateness_seconds, replay_window_seconds, correction_mode
FROM analytics_dataset_contracts
ON CONFLICT (dataset_name) DO NOTHING;

-- Issue #433: reproducible data-quality scorecards for core entities
CREATE TABLE analytics_quality_scorecard_thresholds (
    entity_name VARCHAR(100) PRIMARY KEY,
    owner VARCHAR(200) NOT NULL,
    completeness_min_pct NUMERIC(5,2) NOT NULL DEFAULT 99.00 CHECK (completeness_min_pct >= 0 AND completeness_min_pct <= 100),
    uniqueness_min_pct NUMERIC(5,2) NOT NULL DEFAULT 99.00 CHECK (uniqueness_min_pct >= 0 AND uniqueness_min_pct <= 100),
    freshness_max_seconds INTEGER NOT NULL DEFAULT 3600 CHECK (freshness_max_seconds > 0),
    referential_integrity_min_pct NUMERIC(5,2) NOT NULL DEFAULT 99.00 CHECK (referential_integrity_min_pct >= 0 AND referential_integrity_min_pct <= 100),
    severity VARCHAR(16) NOT NULL DEFAULT 'warning' CHECK (severity IN ('info','warning','critical')),
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE analytics_quality_scorecards (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    entity_name VARCHAR(100) NOT NULL REFERENCES analytics_quality_scorecard_thresholds(entity_name) ON DELETE CASCADE,
    measured_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    sample_size BIGINT NOT NULL DEFAULT 0 CHECK (sample_size >= 0),
    completeness_pct NUMERIC(5,2) NOT NULL CHECK (completeness_pct >= 0 AND completeness_pct <= 100),
    uniqueness_pct NUMERIC(5,2) NOT NULL CHECK (uniqueness_pct >= 0 AND uniqueness_pct <= 100),
    freshness_seconds BIGINT,
    referential_integrity_pct NUMERIC(5,2) NOT NULL CHECK (referential_integrity_pct >= 0 AND referential_integrity_pct <= 100),
    status VARCHAR(16) NOT NULL CHECK (status IN ('healthy','degraded','critical')),
    owner VARCHAR(200) NOT NULL,
    details JSONB NOT NULL DEFAULT '{}'::jsonb,
    computed_by UUID REFERENCES users(id) ON DELETE SET NULL
);

CREATE INDEX idx_analytics_quality_scorecards_entity_measured
    ON analytics_quality_scorecards(entity_name, measured_at DESC);

INSERT INTO analytics_quality_scorecard_thresholds (entity_name, owner, completeness_min_pct, uniqueness_min_pct, freshness_max_seconds, referential_integrity_min_pct, severity)
VALUES
    ('users', 'Platform Data', 99.00, 100.00, 86400, 100.00, 'warning'),
    ('matches', 'Gameplay Data', 99.00, 100.00, 3600, 99.00, 'warning'),
    ('tournament_results', 'Tournament Data', 99.00, 100.00, 3600, 99.00, 'warning'),
    ('ledger_projections', 'Payments Data', 99.00, 100.00, 3600, 99.00, 'critical')
ON CONFLICT (entity_name) DO NOTHING;

-- Issue #434: metric lineage from product metrics to source events
CREATE TABLE analytics_metric_lineage (
    metric_name VARCHAR(120) PRIMARY KEY,
    owner VARCHAR(200) NOT NULL,
    definition TEXT NOT NULL,
    source_datasets JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(source_datasets) = 'array'),
    source_events JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(source_events) = 'array'),
    transformations JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(transformations) = 'array'),
    freshness_seconds INTEGER NOT NULL CHECK (freshness_seconds > 0),
    quality_checks JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(quality_checks) = 'array'),
    lineage_version INTEGER NOT NULL DEFAULT 1 CHECK (lineage_version > 0),
    updated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

INSERT INTO analytics_metric_lineage
    (metric_name, owner, definition, source_datasets, source_events, transformations, freshness_seconds, quality_checks)
VALUES
    ('platform.total_matches_all_time', 'Platform Analytics',
     'Count of match completion events accepted into platform analytics aggregates.',
     '["analytics_quality_events","analytics_game_metrics"]'::jsonb,
     '["match_completed"]'::jsonb,
     '["validate governed event","quarantine invalid payloads","increment per-game and platform totals transactionally"]'::jsonb,
     300,
     '["contract_schema","duplicate_event","freshness","null_rate","range","volume"]'::jsonb),
    ('game.total_wagered', 'Gameplay Analytics',
     'Sum of wager_amount for accepted match completion records by game.',
     '["matches","analytics_game_metrics"]'::jsonb,
     '["match_completed"]'::jsonb,
     '["validate request","apply consent gate","update game aggregate transactionally"]'::jsonb,
     300,
     '["consent_gate","idempotent_match_receipt"]'::jsonb)
ON CONFLICT (metric_name) DO NOTHING;

-- Issue #435: versioned feature computation for ranking models
CREATE TABLE analytics_feature_definitions (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    model_name VARCHAR(120) NOT NULL,
    feature_name VARCHAR(120) NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    owner VARCHAR(200) NOT NULL,
    status VARCHAR(16) NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','approved','deprecated')),
    input_schema JSONB NOT NULL CHECK (jsonb_typeof(input_schema) = 'object'),
    computation_spec JSONB NOT NULL CHECK (jsonb_typeof(computation_spec) = 'object'),
    source_datasets JSONB NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(source_datasets) = 'array'),
    approved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_at TIMESTAMPTZ,
    created_by UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(model_name, feature_name, version)
);

CREATE INDEX idx_analytics_feature_definitions_lookup
    ON analytics_feature_definitions(model_name, feature_name, status, version DESC);

CREATE TABLE analytics_feature_computations (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    definition_id UUID NOT NULL REFERENCES analytics_feature_definitions(id),
    model_name VARCHAR(120) NOT NULL,
    feature_name VARCHAR(120) NOT NULL,
    version INTEGER NOT NULL,
    subject_id VARCHAR(120),
    input_digest CHAR(64) NOT NULL,
    input_payload JSONB NOT NULL,
    output_value DOUBLE PRECISION NOT NULL,
    provenance JSONB NOT NULL DEFAULT '{}'::jsonb,
    computed_by UUID REFERENCES users(id) ON DELETE SET NULL,
    computed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_analytics_feature_computations_lookup
    ON analytics_feature_computations(model_name, feature_name, version, computed_at DESC);
CREATE INDEX idx_analytics_feature_computations_digest
    ON analytics_feature_computations(definition_id, input_digest);

COMMENT ON TABLE analytics_event_time_policies IS
    'Per-dataset event-time vs processing-time contract, lateness allowance, and correction/replay window.';
COMMENT ON TABLE analytics_quality_scorecard_thresholds IS
    'Owner-assigned thresholds for core-entity data quality scorecards.';
COMMENT ON TABLE analytics_quality_scorecards IS
    'Reproducible data-quality measurements for core entities; no source row payloads stored.';
COMMENT ON TABLE analytics_metric_lineage IS
    'Lineage from published metrics to governed source datasets/events, transformations, and freshness.';
COMMENT ON TABLE analytics_feature_definitions IS
    'Versioned, reviewable feature definitions for ranking/risk models; approved rows are immutable.';
COMMENT ON TABLE analytics_feature_computations IS
    'Deterministic feature computation audit records with input provenance digest and output.';
