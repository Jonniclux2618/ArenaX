//! Retention tiers for raw, derived, and aggregate analytics data (#441).
//!
//! Raw governed event payloads, derived feature payloads, and aggregate-layer
//! history each get their own retention window and deletion rule. Every
//! executed purge writes an automated proof-of-purge row: eligible rows must
//! be zero after a real (non-dry-run) purge for the run to count as verified.
//! Cumulative aggregate tables are never deleted; aggregate-tier runs prove
//! the aggregates were preserved.

use crate::api_error::ApiError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

pub const RAW_TIER: &str = "raw";
pub const DERIVED_TIER: &str = "derived";
pub const AGGREGATE_TIER: &str = "aggregate";

#[derive(Debug, Deserialize)]
pub struct RetentionTierInput {
    pub dataset_name: String,
    pub tier: String,
    pub owner: String,
    pub retention_days: i32,
}

#[derive(Debug, Deserialize)]
pub struct TieredPurgeRequest {
    pub dataset_name: String,
    pub dry_run: bool,
    pub batch_limit: i64,
}

#[derive(Debug, Serialize)]
pub struct TierPurgeResult {
    pub dataset_name: String,
    pub tier: String,
    pub target_table: String,
    pub run_id: Option<Uuid>,
    pub proof_id: Uuid,
    pub eligible_before: i64,
    pub deleted_count: i64,
    pub eligible_after: i64,
    pub watermark: Option<DateTime<Utc>>,
    pub aggregates_preserved: bool,
    pub dry_run: bool,
    pub status: String,
}

#[derive(Clone)]
pub struct AnalyticsRetentionTierService {
    db: PgPool,
}

impl AnalyticsRetentionTierService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Upserts one tier policy. The `raw` tier additionally keeps the legacy
    /// single-tier `analytics_retention_policies` row in sync so the existing
    /// purge path and exception review continue to work unchanged.
    pub async fn upsert_tier_policy(
        &self,
        input: &RetentionTierInput,
        actor_id: Uuid,
    ) -> Result<(), ApiError> {
        validate_tier_policy(input)?;
        let target_table = required_target_table(&input.tier)
            .ok_or_else(|| ApiError::bad_request("Unsupported retention tier"))?;

        let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;
        let result = sqlx::query(
            r#"
            INSERT INTO analytics_retention_tier_policies
                (dataset_name, tier, target_table, retention_days, owner, enabled, updated_by, updated_at)
            SELECT $1, $2, $3, $4, $5, TRUE, $6, NOW()
            WHERE EXISTS (
                SELECT 1 FROM analytics_dataset_contracts
                WHERE dataset_name = $1 AND status = 'active'
            )
            ON CONFLICT (dataset_name, tier) DO UPDATE SET
                target_table = EXCLUDED.target_table,
                retention_days = EXCLUDED.retention_days,
                owner = EXCLUDED.owner,
                enabled = TRUE,
                updated_by = EXCLUDED.updated_by,
                updated_at = NOW()
            "#,
        )
        .bind(&input.dataset_name)
        .bind(&input.tier)
        .bind(target_table)
        .bind(input.retention_days)
        .bind(input.owner.trim())
        .bind(actor_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::not_found("Active dataset contract not found"));
        }
        if input.tier == RAW_TIER {
            sqlx::query(
                r#"
                UPDATE analytics_retention_policies
                SET retention_days = $2, enabled = TRUE, updated_at = NOW()
                WHERE dataset_name = $1
                "#,
            )
            .bind(&input.dataset_name)
            .bind(input.retention_days)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;
        }
        tx.commit().await.map_err(ApiError::database_error)
    }

    pub async fn list_tier_policies(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'dataset_name', dataset_name,
                'tier', tier,
                'target_table', target_table,
                'retention_days', retention_days,
                'owner', owner,
                'enabled', enabled,
                'updated_at', updated_at
            )
            FROM analytics_retention_tier_policies
            ORDER BY dataset_name, tier
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Executes the purge for every enabled tier of a dataset and returns one
    /// result (plus persisted proof row) per tier. Re-running a completed
    /// purge is safe: eligible rows are already gone, so the second run
    /// reports zero deletions and records another verified proof.
    pub async fn run_tiered_purge(
        &self,
        dataset_name: &str,
        dry_run: bool,
        batch_limit: i64,
    ) -> Result<Vec<TierPurgeResult>, ApiError> {
        if dataset_name.trim().is_empty() {
            return Err(ApiError::bad_request("dataset_name is required"));
        }
        if !(1..=10_000).contains(&batch_limit) {
            return Err(ApiError::bad_request("batch_limit must be between 1 and 10000"));
        }
        let tiers: Vec<(Uuid, String, String, i32)> = sqlx::query_as(
            r#"
            SELECT id, tier, target_table, retention_days
            FROM analytics_retention_tier_policies
            WHERE dataset_name = $1 AND enabled = TRUE
            ORDER BY tier
            "#,
        )
        .bind(dataset_name)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        if tiers.is_empty() {
            return Err(ApiError::not_found(
                "No enabled retention tier policies for the dataset",
            ));
        }

        let mut results = Vec::new();
        for (_policy_id, tier, target_table, retention_days) in tiers {
            results.push(
                self.purge_single_tier(dataset_name, &tier, &target_table, retention_days, dry_run, batch_limit)
                    .await?,
            );
        }
        Ok(results)
    }

    async fn purge_single_tier(
        &self,
        dataset_name: &str,
        tier: &str,
        target_table: &str,
        retention_days: i32,
        dry_run: bool,
        batch_limit: i64,
    ) -> Result<TierPurgeResult, ApiError> {
        let eligibility = tier_eligibility_sql(tier)
            .ok_or_else(|| ApiError::internal_error("Unsupported retention tier"))?;
        let scoped = matches!(tier, RAW_TIER | DERIVED_TIER);
        let limit_param = if scoped { "$3" } else { "$2" };
        let count_query = format!("SELECT COUNT(*) FROM {target_table} WHERE {eligibility}");
        let purge_query = format!(
            r#"
            WITH eligible AS (
                SELECT id FROM {target_table}
                WHERE {eligibility}
                ORDER BY id
                LIMIT {limit_param}
                FOR UPDATE SKIP LOCKED
            )
            DELETE FROM {target_table} target
            USING eligible
            WHERE target.id = eligible.id
            RETURNING target.id
            "#
        );
        let cutoff = Utc::now() - chrono::Duration::days(i64::from(retention_days));
        let scope = tier_scope_value(tier, dataset_name);
        let tier_policy_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM analytics_retention_tier_policies WHERE dataset_name = $1 AND tier = $2",
        )
        .bind(dataset_name)
        .bind(tier)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1), hashtext($2))")
            .bind(format!("retention-tier:{tier}"))
            .bind(dataset_name)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        let mut eligible_before_stmt = sqlx::query_scalar::<_, i64>(&count_query);
        if scoped {
            eligible_before_stmt = eligible_before_stmt.bind(scope.clone());
        }
        let eligible_before: i64 = eligible_before_stmt
            .bind(cutoff)
            .fetch_one(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        let mut deleted: i64 = 0;
        let mut watermark: Option<DateTime<Utc>> = None;
        let aggregates_before: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM analytics_game_metrics",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        if !dry_run && eligible_before > 0 {
            let mut purge_stmt = sqlx::query_scalar::<_, Uuid>(&purge_query);
            if scoped {
                purge_stmt = purge_stmt.bind(scope.clone());
            }
            let purged: Vec<Uuid> = purge_stmt
                .bind(cutoff)
                .bind(batch_limit)
                .fetch_all(&mut *tx)
                .await
                .map_err(ApiError::database_error)?;
            deleted = purged.len() as i64;
            watermark = Some(cutoff);
        }

        let mut eligible_after_stmt = sqlx::query_scalar::<_, i64>(&count_query);
        if scoped {
            eligible_after_stmt = eligible_after_stmt.bind(scope.clone());
        }
        let eligible_after: i64 = eligible_after_stmt
            .bind(cutoff)
            .fetch_one(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        // Aggregate-tier runs must prove cumulative aggregates survived.
        let aggregates_after: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM analytics_game_metrics",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        let aggregates_preserved = aggregates_after >= aggregates_before;

        let run_id: Option<Uuid> = if dry_run {
            None
        } else {
            let run_id = Uuid::new_v4();
            sqlx::query(
                r#"
                INSERT INTO analytics_retention_runs
                    (id, policy_id, tier, tier_policy_id, dry_run, status,
                     examined_count, deleted_count, watermark, retryable)
                VALUES ($1, NULL, $2, $3, FALSE, 'succeeded', $4, $5, $6, FALSE)
                "#,
            )
            .bind(run_id)
            .bind(tier)
            .bind(tier_policy_id)
            .bind(eligible_before)
            .bind(deleted)
            .bind(watermark)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;
            Some(run_id)
        };

        let proof_status = proof_status(dry_run, eligible_after, aggregates_preserved);
        let proof_id = Uuid::new_v4();
        sqlx::query(
            r#"
            INSERT INTO analytics_retention_purge_proofs
                (id, dataset_name, tier, target_table, run_id, eligible_before,
                 deleted_count, eligible_after, aggregates_preserved, watermark, status)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
        )
        .bind(proof_id)
        .bind(dataset_name)
        .bind(tier)
        .bind(target_table)
        .bind(run_id)
        .bind(eligible_before)
        .bind(deleted)
        .bind(eligible_after)
        .bind(aggregates_preserved)
        .bind(watermark)
        .bind(proof_status)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        tx.commit().await.map_err(ApiError::database_error)?;

        if proof_status != "verified" && !dry_run {
            tracing::error!(
                dataset = %dataset_name,
                tier = %tier,
                eligible_after = eligible_after,
                "Retention tier purge did not fully drain eligible rows; rerun with a larger batch_limit"
            );
        } else {
            tracing::info!(
                dataset = %dataset_name,
                tier = %tier,
                deleted = deleted,
                eligible_after = eligible_after,
                "Retention tier purge completed with proof"
            );
        }

        Ok(TierPurgeResult {
            dataset_name: dataset_name.to_string(),
            tier: tier.to_string(),
            target_table: target_table.to_string(),
            run_id,
            proof_id,
            eligible_before,
            deleted_count: deleted,
            eligible_after,
            watermark,
            aggregates_preserved,
            dry_run,
            status: proof_status.to_string(),
        })
    }

    /// Operator-visible purge proofs, optionally filtered by dataset.
    pub async fn list_purge_proofs(&self, dataset_name: Option<&str>) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'proof_id', id,
                'dataset_name', dataset_name,
                'tier', tier,
                'target_table', target_table,
                'run_id', run_id,
                'eligible_before', eligible_before,
                'deleted_count', deleted_count,
                'eligible_after', eligible_after,
                'aggregates_preserved', aggregates_preserved,
                'watermark', watermark,
                'status', status,
                'completed_at', completed_at
            )
            FROM analytics_retention_purge_proofs
            WHERE ($1::VARCHAR IS NULL OR dataset_name = $1)
            ORDER BY completed_at DESC
            LIMIT 200
            "#,
        )
        .bind(dataset_name)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Scheduled sweep: run every enabled tier policy that has not produced a
    /// verified proof within the last hour.
    pub async fn run_due_tier_purges(&self) -> Result<(), ApiError> {
        let datasets: Vec<String> = sqlx::query_scalar(
            r#"
            SELECT DISTINCT dataset_name
            FROM analytics_retention_tier_policies policy
            WHERE enabled = TRUE
              AND NOT EXISTS (
                SELECT 1 FROM analytics_retention_purge_proofs proof
                WHERE proof.dataset_name = policy.dataset_name
                  AND proof.tier = policy.tier
                  AND proof.status = 'verified'
                  AND proof.completed_at > NOW() - INTERVAL '1 hour'
              )
            ORDER BY dataset_name
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        let mut failed = false;
        for dataset_name in datasets {
            if let Err(error) = self.run_tiered_purge(&dataset_name, false, 10_000).await {
                failed = true;
                tracing::error!(
                    dataset = %dataset_name,
                    error = %error,
                    "Scheduled tiered retention purge failed"
                );
            }
        }
        if failed {
            return Err(ApiError::ServiceUnavailable(
                "One or more tiered retention purges failed; consult the purge-proof ledger".to_string(),
            ));
        }
        Ok(())
    }
}

/// Tier -> governed target table. Aggregate retention only deletes
/// scorecard history rows; cumulative aggregate tables are preserved.
pub fn required_target_table(tier: &str) -> Option<&'static str> {
    match tier {
        RAW_TIER => Some("analytics_quality_events"),
        DERIVED_TIER => Some("analytics_feature_computations"),
        AGGREGATE_TIER => Some("analytics_quality_scorecards"),
        _ => None,
    }
}

/// Eligibility SQL for each tier. Bind parameters come first (scope, cutoff)
/// for dataset/model-scoped tiers, or (cutoff) only for aggregate history.
pub fn tier_eligibility_sql(tier: &str) -> Option<&'static str> {
    match tier {
        // Raw governed event payloads, scoped to the dataset.
        RAW_TIER => Some("dataset_name = $1 AND received_at < $2"),
        // Derived feature payloads, scoped to the dataset/model namespace.
        DERIVED_TIER => Some("model_name = $1 AND computed_at < $2"),
        // Aggregate-layer history rows only; platform-wide cutoff.
        AGGREGATE_TIER => Some("measured_at < $1"),
        _ => None,
    }
}

/// The scope value bound to `$1` in tier eligibility SQL.
pub fn tier_scope_value(tier: &str, dataset_name: &str) -> String {
    match tier {
        RAW_TIER | DERIVED_TIER => dataset_name.to_string(),
        // Aggregate-tier history is not dataset-scoped; bind a harmless value
        // so the shared parameter layout stays valid.
        AGGREGATE_TIER => dataset_name.to_string(),
        _ => dataset_name.to_string(),
    }
}

/// Proof classification: a real purge is verified only when nothing eligible
/// remains and aggregates were preserved; dry runs never claim verification.
pub fn proof_status(dry_run: bool, eligible_after: i64, aggregates_preserved: bool) -> &'static str {
    if dry_run {
        return "dry_run";
    }
    if eligible_after == 0 && aggregates_preserved {
        "verified"
    } else {
        "incomplete"
    }
}

fn validate_tier_policy(input: &RetentionTierInput) -> Result<(), ApiError> {
    let valid_name = !input.dataset_name.is_empty()
        && input.dataset_name.len() <= 100
        && input
            .dataset_name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'));
    if !valid_name
        || input.owner.trim().is_empty()
        || input.retention_days <= 0
        || required_target_table(&input.tier).is_none()
    {
        return Err(ApiError::bad_request(
            "Retention tier policy needs a governed dataset name, owner, tier (raw|derived|aggregate), and positive retention_days",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(tier: &str) -> RetentionTierInput {
        RetentionTierInput {
            dataset_name: "match_completion".into(),
            tier: tier.into(),
            owner: "Platform Data".into(),
            retention_days: 90,
        }
    }

    #[test]
    fn tier_target_tables_are_fixed_by_tier() {
        assert_eq!(required_target_table(RAW_TIER), Some("analytics_quality_events"));
        assert_eq!(
            required_target_table(DERIVED_TIER),
            Some("analytics_feature_computations")
        );
        assert_eq!(
            required_target_table(AGGREGATE_TIER),
            Some("analytics_quality_scorecards")
        );
        assert_eq!(required_target_table("everything"), None);
    }

    #[test]
    fn tier_eligibility_is_explicit_per_tier() {
        assert_eq!(
            tier_eligibility_sql(RAW_TIER),
            Some("dataset_name = $1 AND received_at < $2")
        );
        assert_eq!(
            tier_eligibility_sql(DERIVED_TIER),
            Some("model_name = $1 AND computed_at < $2")
        );
        assert_eq!(tier_eligibility_sql(AGGREGATE_TIER), Some("measured_at < $1"));
        assert_eq!(tier_eligibility_sql("ad_hoc"), None);
    }

    #[test]
    fn proof_requires_zero_remaining_and_preserved_aggregates() {
        assert_eq!(proof_status(false, 0, true), "verified");
        assert_eq!(proof_status(false, 2, true), "incomplete");
        assert_eq!(proof_status(false, 0, false), "incomplete");
        assert_eq!(proof_status(true, 5, true), "dry_run");
    }

    #[test]
    fn tier_validation_rejects_unknown_tiers_and_bad_windows() {
        assert!(validate_tier_policy(&policy(RAW_TIER)).is_ok());
        let mut unknown = policy("archive");
        unknown.tier = "archive".into();
        assert!(validate_tier_policy(&unknown).is_err());
        let mut zero_days = policy(DERIVED_TIER);
        zero_days.retention_days = 0;
        assert!(validate_tier_policy(&zero_days).is_err());
        let mut no_owner = policy(AGGREGATE_TIER);
        no_owner.owner = "  ".into();
        assert!(validate_tier_policy(&no_owner).is_err());
        let mut bad_name = policy(RAW_TIER);
        bad_name.dataset_name = "not valid!".into();
        assert!(validate_tier_policy(&bad_name).is_err());
    }

    #[test]
    fn raw_tier_scope_uses_dataset_name() {
        assert_eq!(tier_scope_value(RAW_TIER, "match_completion"), "match_completion");
        assert_eq!(
            tier_scope_value(DERIVED_TIER, "match_completion"),
            "match_completion"
        );
    }
}
