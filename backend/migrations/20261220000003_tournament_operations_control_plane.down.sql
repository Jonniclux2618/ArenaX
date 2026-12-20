DROP INDEX IF EXISTS idx_payment_reservations_expired;
DROP INDEX IF EXISTS idx_payment_reservations_tournament_player;
ALTER TABLE payment_reservations DROP COLUMN IF EXISTS expires_at;
DROP TABLE IF EXISTS payment_reservations;
