-- ============================================================================
-- #436 Offline evaluation before ranking policy rollout
-- ============================================================================

-- Versioned ranking policy parameters. A row is immutable once created;
-- parameter changes require a new version so stored evaluations and
-- activations always reference the exact inputs they were judged against.
CREATE TABLE IF NOT EXISTS ranking_policy_versions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    policy_key VARCHAR(64) NOT NULL,
    version INTEGER NOT NULL CHECK (version > 0),
    parameters JSONB NOT NULL,
    owner VARCHAR(128) NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    status VARCHAR(16) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'approved', 'retired')),
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT ranking_policy_versions_key_version_unique UNIQUE (policy_key, version),
    CONSTRAINT ranking_policy_versions_owner_not_empty CHECK (length(owner) > 0)
);

CREATE INDEX IF NOT EXISTS idx_ranking_policy_versions_key
    ON ranking_policy_versions(policy_key, version DESC);
CREATE INDEX IF NOT EXISTS idx_ranking_policy_versions_status
    ON ranking_policy_versions(status);

-- One offline evaluation per (policy, candidate version, pinned input set).
-- The pinned inputs are identified by dataset + as-of watermark + digest so a
-- rerun of the same pinned history reuses the recorded evaluation instead of
-- silently recomputing against a moving dataset.
CREATE TABLE IF NOT EXISTS ranking_evaluations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    policy_key VARCHAR(64) NOT NULL,
    candidate_version INTEGER NOT NULL,
    baseline_version INTEGER NOT NULL,
    dataset_name VARCHAR(100) NOT NULL,
    pinned_as_of TIMESTAMPTZ NOT NULL,
    input_digest VARCHAR(64) NOT NULL,
    sample_size INTEGER NOT NULL CHECK (sample_size >= 0),
    metrics JSONB NOT NULL,
    decision VARCHAR(32) NOT NULL
        CHECK (decision IN ('insufficient_data', 'thresholds_met', 'thresholds_breached')),
    breached_checks JSONB NOT NULL DEFAULT '[]'::jsonb,
    status VARCHAR(16) NOT NULL DEFAULT 'pending_review'
        CHECK (status IN ('pending_review', 'approved', 'rejected')),
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    reviewed_by UUID REFERENCES users(id) ON DELETE SET NULL,
    reviewed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT ranking_evaluations_pinned_input_unique
        UNIQUE (policy_key, candidate_version, input_digest)
);

CREATE INDEX IF NOT EXISTS idx_ranking_evaluations_policy
    ON ranking_evaluations(policy_key, candidate_version, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_ranking_evaluations_status
    ON ranking_evaluations(status);

-- Staged activation record: an approved policy version activated only after
-- a reviewed evaluation met the acceptance thresholds. rollout_percentage
-- starts at 0 so activation is staged, never immediate.
CREATE TABLE IF NOT EXISTS ranking_policy_activations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    policy_key VARCHAR(64) NOT NULL,
    version INTEGER NOT NULL,
    evaluation_id UUID REFERENCES ranking_evaluations(id) ON DELETE SET NULL,
    rollout_percentage INTEGER NOT NULL DEFAULT 0
        CHECK (rollout_percentage BETWEEN 0 AND 100),
    activated_by UUID REFERENCES users(id) ON DELETE SET NULL,
    activated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT ranking_policy_activations_version_unique UNIQUE (policy_key, version)
);

-- ============================================================================
-- #437 Safe backfill scheduler with rate and impact limits
-- ============================================================================

CREATE TABLE IF NOT EXISTS analytics_backfill_jobs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_key VARCHAR(128) NOT NULL,
    -- Tenant isolation: a job scoped to a tournament only replays events that
    -- resolve to subjects of that tenant, and no two jobs of one tenant run
    -- concurrently.
    tenant_id UUID REFERENCES tournaments(id) ON DELETE SET NULL,
    dataset_name VARCHAR(100) NOT NULL,
    event_name VARCHAR(128),
    replay_from TIMESTAMPTZ NOT NULL,
    replay_to TIMESTAMPTZ NOT NULL,
    code_version VARCHAR(32) NOT NULL,
    events_per_chunk INTEGER NOT NULL CHECK (events_per_chunk > 0),
    max_chunks_per_tick INTEGER NOT NULL CHECK (max_chunks_per_tick > 0),
    min_chunk_interval_secs INTEGER NOT NULL CHECK (min_chunk_interval_secs >= 0),
    status VARCHAR(16) NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'running', 'paused', 'failed', 'cancelled', 'completed')),
    checkpoint_event_id UUID,
    checkpoint_occurred_at TIMESTAMPTZ,
    events_applied BIGINT NOT NULL DEFAULT 0,
    last_chunk_at TIMESTAMPTZ,
    error_code VARCHAR(64),
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT analytics_backfill_jobs_key_unique UNIQUE (job_key),
    CONSTRAINT analytics_backfill_jobs_range_valid CHECK (replay_to >= replay_from)
);

CREATE INDEX IF NOT EXISTS idx_analytics_backfill_jobs_status
    ON analytics_backfill_jobs(status, created_at);
CREATE INDEX IF NOT EXISTS idx_analytics_backfill_jobs_tenant
    ON analytics_backfill_jobs(tenant_id, status);

-- Chunk ledger: one row per applied chunk. The checkpoint advance and the
-- chunk row commit in the same transaction, so a crash can never record a
-- chunk as applied without moving the cursor (or vice versa).
CREATE TABLE IF NOT EXISTS analytics_backfill_chunks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    job_id UUID NOT NULL REFERENCES analytics_backfill_jobs(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,
    from_event_id UUID,
    to_event_id UUID,
    events_examined INTEGER NOT NULL CHECK (events_examined >= 0),
    events_applied INTEGER NOT NULL CHECK (events_applied >= 0),
    status VARCHAR(16) NOT NULL
        CHECK (status IN ('applied', 'skipped_duplicate', 'failed')),
    started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    completed_at TIMESTAMPTZ,
    CONSTRAINT analytics_backfill_chunks_index_unique UNIQUE (job_id, chunk_index)
);

-- Durable replay evidence keyed on the replayed event so overlapping live
-- processing, retried chunks, and duplicate job runs all converge to one row.
CREATE TABLE IF NOT EXISTS analytics_projection_replay_log (
    dataset_name VARCHAR(100) NOT NULL,
    event_id UUID NOT NULL,
    replayed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT analytics_projection_replay_log_unique UNIQUE (dataset_name, event_id)
);

-- ============================================================================
-- #438 Data contracts for cross-service read projections
-- ============================================================================

CREATE TABLE IF NOT EXISTS analytics_read_projection_contracts (
    projection_name VARCHAR(128) PRIMARY KEY,
    owner_service VARCHAR(32) NOT NULL
        CHECK (owner_service IN ('rust-backend', 'typescript-server')),
    owner_team VARCHAR(128) NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    freshness_target_seconds INTEGER NOT NULL CHECK (freshness_target_seconds > 0),
    fields TEXT[] NOT NULL DEFAULT '{}',
    nullable_fields TEXT[] NOT NULL DEFAULT '{}',
    rebuild_source VARCHAR(128) NOT NULL,
    rebuild_strategy VARCHAR(24) NOT NULL
        CHECK (rebuild_strategy IN ('event_replay', 'incremental_snapshot', 'full_snapshot')),
    deletion_behavior VARCHAR(24) NOT NULL
        CHECK (deletion_behavior IN ('cascade_delete', 'anonymize', 'retain_aggregate', 'quarantine')),
    schema_version INTEGER NOT NULL DEFAULT 1 CHECK (schema_version > 0),
    compatibility_policy VARCHAR(24) NOT NULL DEFAULT 'additive_only'
        CHECK (compatibility_policy IN ('additive_only', 'strict')),
    contract_version INTEGER NOT NULL DEFAULT 1 CHECK (contract_version > 0),
    status VARCHAR(16) NOT NULL DEFAULT 'draft'
        CHECK (status IN ('draft', 'approved', 'retired')),
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_by UUID REFERENCES users(id) ON DELETE SET NULL,
    approved_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_analytics_read_projection_contracts_owner
    ON analytics_read_projection_contracts(owner_service, status);

-- Persisted conformance evidence: what was observed, what failed, and why.
-- Stores column names and counts only — never row payloads.
CREATE TABLE IF NOT EXISTS analytics_projection_conformance_checks (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    projection_name VARCHAR(128) NOT NULL
        REFERENCES analytics_read_projection_contracts(projection_name) ON DELETE CASCADE,
    observed_columns TEXT[] NOT NULL DEFAULT '{}',
    missing_columns TEXT[] NOT NULL DEFAULT '{}',
    unexpected_columns TEXT[] NOT NULL DEFAULT '{}',
    nullability_violations TEXT[] NOT NULL DEFAULT '{}',
    row_count BIGINT NOT NULL DEFAULT 0,
    source_age_seconds BIGINT,
    status VARCHAR(16) NOT NULL
        CHECK (status IN ('healthy', 'degraded', 'critical')),
    reasons JSONB NOT NULL DEFAULT '[]'::jsonb,
    contract_version INTEGER NOT NULL,
    computed_by UUID REFERENCES users(id) ON DELETE SET NULL,
    computed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_analytics_projection_conformance_recent
    ON analytics_projection_conformance_checks(projection_name, computed_at DESC);

-- ============================================================================
-- #439 Identity-resolution collision detection before analytics joins
-- ============================================================================

-- Aggregate collision report. Counters and rates only: raw subject/account
-- identifiers are never stored or returned here.
CREATE TABLE IF NOT EXISTS analytics_identity_collision_reports (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    measured_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    active_links BIGINT NOT NULL DEFAULT 0,
    ambiguous_subject_links BIGINT NOT NULL DEFAULT 0,
    conflicting_account_links BIGINT NOT NULL DEFAULT 0,
    provider_reference_collisions BIGINT NOT NULL DEFAULT 0,
    quarantined_join_keys BIGINT NOT NULL DEFAULT 0,
    safe_subject_links BIGINT NOT NULL DEFAULT 0,
    quarantine_rate_pct NUMERIC(6,3) NOT NULL DEFAULT 0,
    status VARCHAR(16) NOT NULL
        CHECK (status IN ('healthy', 'degraded', 'critical')),
    computed_by UUID REFERENCES users(id) ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS idx_analytics_identity_collision_reports_recent
    ON analytics_identity_collision_reports(measured_at DESC);

-- Quarantined unsafe joins, keyed by a SHA-256 of the colliding identity
-- references so operators can see (and dedupe) quarantine entries without
-- exporting raw identifiers to analytics users.
CREATE TABLE IF NOT EXISTS analytics_join_quarantine (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    report_id UUID REFERENCES analytics_identity_collision_reports(id) ON DELETE CASCADE,
    quarantine_reason VARCHAR(32) NOT NULL
        CHECK (quarantine_reason IN
            ('subject_multi_account', 'account_multi_subject', 'provider_reference_collision')),
    join_key_hash VARCHAR(64) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT analytics_join_quarantine_entry_unique
        UNIQUE (quarantine_reason, join_key_hash)
);

CREATE INDEX IF NOT EXISTS idx_analytics_join_quarantine_reason
    ON analytics_join_quarantine(quarantine_reason, created_at DESC);

-- ============================================================================
-- Prerequisite tables referenced by the compiled analytics boundary
-- ============================================================================

-- Server-authoritative analytics consent state (#252 withdrawal gate).
CREATE TABLE IF NOT EXISTS analytics_consent (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    granted BOOLEAN NOT NULL DEFAULT FALSE,
    consent_version INTEGER NOT NULL DEFAULT 1,
    granted_at TIMESTAMPTZ,
    withdrawn_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Queued (not-yet-published) analytics events; consent withdrawal deletes
-- the pending rows for the withdrawing user.
CREATE TABLE IF NOT EXISTS analytics_event_queue (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID REFERENCES users(id) ON DELETE CASCADE,
    event_name VARCHAR(128) NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    queued_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_analytics_event_queue_user
    ON analytics_event_queue(user_id, queued_at DESC);

-- Guardrail samples for the experiment platform (#256) written by the
-- compiled analytics service path.
CREATE TABLE IF NOT EXISTS experiment_guardrail_samples (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    experiment_key VARCHAR(128) NOT NULL,
    variant VARCHAR(64) NOT NULL,
    metric VARCHAR(128) NOT NULL,
    value DOUBLE PRECISION NOT NULL,
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_experiment_guardrail_samples_experiment
    ON experiment_guardrail_samples(experiment_key, recorded_at DESC);
