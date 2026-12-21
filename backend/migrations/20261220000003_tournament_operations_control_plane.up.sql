CREATE TABLE IF NOT EXISTS payment_reservations (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    tournament_id UUID NOT NULL REFERENCES tournaments(id) ON DELETE CASCADE,
    player_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status VARCHAR(20) NOT NULL DEFAULT 'reserved',
    expires_at TIMESTAMPTZ NOT NULL DEFAULT (NOW() + INTERVAL '15 minutes'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

ALTER TABLE payment_reservations
    ADD COLUMN IF NOT EXISTS expires_at TIMESTAMPTZ
        NOT NULL DEFAULT (NOW() + INTERVAL '15 minutes');

CREATE UNIQUE INDEX IF NOT EXISTS idx_payment_reservations_tournament_player
    ON payment_reservations(tournament_id, player_id);
CREATE INDEX IF NOT EXISTS idx_payment_reservations_expired
    ON payment_reservations(status, expires_at);
