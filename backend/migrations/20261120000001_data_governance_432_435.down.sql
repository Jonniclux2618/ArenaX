DROP TABLE IF EXISTS analytics_feature_computations;
DROP TABLE IF EXISTS analytics_feature_definitions;
DROP TABLE IF EXISTS analytics_metric_lineage;
DROP TABLE IF EXISTS analytics_quality_scorecards;
DROP TABLE IF EXISTS analytics_quality_scorecard_thresholds;
DROP TABLE IF EXISTS analytics_event_time_policies;

ALTER TABLE analytics_dataset_contracts
    DROP COLUMN IF EXISTS event_time_field,
    DROP COLUMN IF EXISTS processing_time_field,
    DROP COLUMN IF EXISTS allowed_lateness_seconds,
    DROP COLUMN IF EXISTS replay_window_seconds,
    DROP COLUMN IF EXISTS correction_mode;
