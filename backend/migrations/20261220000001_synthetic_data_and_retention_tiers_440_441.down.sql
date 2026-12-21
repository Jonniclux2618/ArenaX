DROP TABLE IF EXISTS analytics_retention_purge_proofs;

ALTER TABLE analytics_retention_runs
    DROP COLUMN IF EXISTS tier_policy_id,
    DROP COLUMN IF EXISTS tier,
    ALTER COLUMN policy_id SET NOT NULL;

DROP TABLE IF EXISTS analytics_retention_tier_policies;

DROP TABLE IF EXISTS analytics_synthetic_runs;
DROP TABLE IF EXISTS analytics_synthetic_records;
DROP TABLE IF EXISTS analytics_synthetic_datasets;
