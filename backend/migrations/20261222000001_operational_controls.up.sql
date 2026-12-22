-- Capacity-aware maintenance mode by product capability (Issue #431)
-- Authoritative owner: backend ops/control-plane service.
-- Controls selectively block new match creation, payments, or tournament
-- registration while preserving safe reads and recovery operations.

CREATE TABLE IF NOT EXISTS operational_controls (
    control_key          TEXT PRIMARY KEY,
    blocked              BOOLEAN NOT NULL DEFAULT FALSE,
    reason               TEXT,
    expires_at           TIMESTAMPTZ,
    capacity_percent     SMALLINT CHECK (capacity_percent BETWEEN 0 AND 100),
    created_by           UUID REFERENCES users(id) ON DELETE SET NULL,
    updated_by           UUID REFERENCES users(id) ON DELETE SET NULL,
    version              BIGINT NOT NULL DEFAULT 1,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT operational_controls_reason_when_blocked
        CHECK (blocked = FALSE OR (reason IS NOT NULL AND length(trim(reason)) > 0)),
    CONSTRAINT operational_controls_expiry_when_blocked
        CHECK (blocked = FALSE OR expires_at IS NULL OR expires_at > created_at)
);

CREATE TABLE IF NOT EXISTS operational_control_audit (
    id                     UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    control_key            TEXT NOT NULL,
    previous_blocked       BOOLEAN,
    new_blocked            BOOLEAN NOT NULL,
    previous_expires_at    TIMESTAMPTZ,
    new_expires_at         TIMESTAMPTZ,
    previous_capacity_percent SMALLINT,
    new_capacity_percent   SMALLINT,
    reason                 TEXT,
    actor_id               UUID REFERENCES users(id) ON DELETE SET NULL,
    action                 TEXT NOT NULL,
    request_id             TEXT,
    created_at             TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_operational_controls_blocked_expires
    ON operational_controls (blocked, expires_at);
CREATE INDEX IF NOT EXISTS idx_operational_control_audit_key_created
    ON operational_control_audit (control_key, created_at DESC);
