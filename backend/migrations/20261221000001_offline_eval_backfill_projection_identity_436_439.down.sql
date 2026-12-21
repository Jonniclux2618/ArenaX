-- Rollback only the objects introduced by
-- 20261221000001_offline_eval_backfill_projection_identity_436_439.up.sql.
DROP TABLE IF EXISTS experiment_guardrail_samples;
DROP TABLE IF EXISTS analytics_event_queue;
DROP TABLE IF EXISTS analytics_consent;
DROP TABLE IF EXISTS analytics_join_quarantine;
DROP TABLE IF EXISTS analytics_identity_collision_reports;
DROP TABLE IF EXISTS analytics_projection_conformance_checks;
DROP TABLE IF EXISTS analytics_read_projection_contracts;
DROP TABLE IF EXISTS analytics_projection_replay_log;
DROP TABLE IF EXISTS analytics_backfill_chunks;
DROP TABLE IF EXISTS analytics_backfill_jobs;
DROP TABLE IF EXISTS ranking_policy_activations;
DROP TABLE IF EXISTS ranking_evaluations;
DROP TABLE IF EXISTS ranking_policy_versions;
