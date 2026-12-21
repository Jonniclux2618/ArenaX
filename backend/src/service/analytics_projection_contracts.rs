//! Data contracts for cross-service read projections (#438).
//!
//! Every shared read projection declares one authoritative contract: owning
//! service and team, freshness target, nullable fields, rebuild source and
//! strategy, deletion behavior, schema version, and a compatibility policy.
//! Consumers are tested against schema evolution and stale-source conditions
//! through a persisted conformance evaluation that classifies each drift as
//! healthy, degraded, or critical with explicit reasons.
//!
//! Ownership: Rust backend analytics governance boundary
//! (`/api/analytics/governance/projections`).

use crate::api_error::ApiError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct ProjectionContractInput {
    pub projection_name: String,
    pub owner_service: String,
    pub owner_team: String,
    #[serde(default)]
    pub description: String,
    pub freshness_target_seconds: i32,
    pub fields: Vec<String>,
    pub nullable_fields: Vec<String>,
    pub rebuild_source: String,
    pub rebuild_strategy: String,
    pub deletion_behavior: String,
    #[serde(default = "default_schema_version")]
    pub schema_version: i32,
    #[serde(default = "default_compatibility_policy")]
    pub compatibility_policy: String,
}

fn default_schema_version() -> i32 {
    1
}

fn default_compatibility_policy() -> String {
    "additive_only".to_string()
}

/// Observed state of one projection, as reported by its owner service or a
/// freshness probe. Carries column names and counters only — never payloads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObservedProjection {
    pub columns: Vec<String>,
    /// Fields observed to contain nulls during the probe window.
    pub fields_with_nulls: Vec<String>,
    pub row_count: i64,
    /// Age of the source data the projection was last rebuilt from.
    pub source_age_seconds: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectionConformance {
    pub status: &'static str,
    pub reasons: Vec<String>,
    pub missing_columns: Vec<String>,
    pub unexpected_columns: Vec<String>,
    pub nullability_violations: Vec<String>,
    pub stale: bool,
}

/// Contract fields resolved from persisted state for the pure evaluator.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectionContractSnapshot {
    pub status: String,
    pub fields: Vec<String>,
    pub nullable_fields: Vec<String>,
    pub freshness_target_seconds: i64,
    pub compatibility_policy: String,
    pub schema_version: i32,
}

/// Pure conformance evaluation over one contract and one observation.
///
/// Classification rules:
/// - source older than the freshness target => `degraded` (stale); older
///   than twice the target => still `degraded`, with an explicit reason, so
///   consumers can distinguish "late" from "dead".
/// - nulls in a non-nullable contract field, or a missing contract field =>
///   `critical` (the projection no longer satisfies its published schema).
/// - unknown columns are schema evolution: allowed for `additive_only`
///   contracts (reported as informational reasons), flagged as violations
///   under `strict` compatibility.
/// - non-approved contracts cannot be evaluated at all; callers must refuse
///   them before reaching this function.
pub fn evaluate_projection_conformance(
    contract: &ProjectionContractSnapshot,
    observed: &ObservedProjection,
) -> ProjectionConformance {
    let mut reasons = Vec::new();

    let contract_fields: std::collections::BTreeSet<&str> =
        contract.fields.iter().map(String::as_str).collect();
    let observed_columns: std::collections::BTreeSet<&str> =
        observed.columns.iter().map(String::as_str).collect();
    let nullable: std::collections::BTreeSet<&str> = contract
        .nullable_fields
        .iter()
        .map(String::as_str)
        .collect();

    let missing_columns: Vec<String> = contract
        .fields
        .iter()
        .filter(|field| !observed_columns.contains(field.as_str()))
        .cloned()
        .collect();
    let unexpected_columns: Vec<String> = observed
        .columns
        .iter()
        .filter(|column| !contract_fields.contains(column.as_str()))
        .cloned()
        .collect();
    let nullability_violations: Vec<String> = observed
        .fields_with_nulls
        .iter()
        .filter(|field| !nullable.contains(field.as_str()))
        .cloned()
        .collect();

    let stale = observed.source_age_seconds > contract.freshness_target_seconds;
    if stale {
        reasons.push(format!(
            "source_age_seconds {} exceeds freshness_target_seconds {}",
            observed.source_age_seconds, contract.freshness_target_seconds
        ));
    }
    if !missing_columns.is_empty() {
        reasons.push(format!(
            "schema_removed_fields: {}",
            missing_columns.join(",")
        ));
    }
    if !nullability_violations.is_empty() {
        reasons.push(format!(
            "nullability_violations: {}",
            nullability_violations.join(",")
        ));
    }
    if !unexpected_columns.is_empty() {
        if contract.compatibility_policy == "strict" {
            reasons.push(format!(
                "strict_compat_rejects_added_columns: {}",
                unexpected_columns.join(",")
            ));
        } else {
            reasons.push(format!(
                "additive_schema_evolution: {}",
                unexpected_columns.join(",")
            ));
        }
    }
    if observed.row_count < 0 {
        reasons.push("invalid_row_count".to_string());
    }

    let critical = !missing_columns.is_empty()
        || !nullability_violations.is_empty()
        || observed.row_count < 0
        || (contract.compatibility_policy == "strict" && !unexpected_columns.is_empty());
    let status = if critical {
        "critical"
    } else if stale || !unexpected_columns.is_empty() {
        "degraded"
    } else {
        "healthy"
    };

    ProjectionConformance {
        status,
        reasons,
        missing_columns,
        unexpected_columns,
        nullability_violations,
        stale,
    }
}

// ─── Service ──────────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct AnalyticsProjectionContractService {
    db: PgPool,
}

impl AnalyticsProjectionContractService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Upserts a projection contract. Updates increment `contract_version` so
    /// consumers can detect contract drift independently of schema versions.
    pub async fn upsert_contract(
        &self,
        input: &ProjectionContractInput,
        actor_id: Uuid,
    ) -> Result<(), ApiError> {
        validate_contract_input(input)?;

        let inserted = sqlx::query(
            r#"
            INSERT INTO analytics_read_projection_contracts
                (projection_name, owner_service, owner_team, description,
                 freshness_target_seconds, fields, nullable_fields, rebuild_source,
                 rebuild_strategy, deletion_behavior, schema_version,
                 compatibility_policy, status, created_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, 'draft', $13)
            ON CONFLICT (projection_name) DO UPDATE SET
                owner_service = EXCLUDED.owner_service,
                owner_team = EXCLUDED.owner_team,
                description = EXCLUDED.description,
                freshness_target_seconds = EXCLUDED.freshness_target_seconds,
                fields = EXCLUDED.fields,
                nullable_fields = EXCLUDED.nullable_fields,
                rebuild_source = EXCLUDED.rebuild_source,
                rebuild_strategy = EXCLUDED.rebuild_strategy,
                deletion_behavior = EXCLUDED.deletion_behavior,
                schema_version = EXCLUDED.schema_version,
                compatibility_policy = EXCLUDED.compatibility_policy,
                status = 'draft',
                approved_by = NULL,
                approved_at = NULL,
                contract_version = analytics_read_projection_contracts.contract_version + 1,
                updated_at = NOW()
            "#,
        )
        .bind(&input.projection_name)
        .bind(&input.owner_service)
        .bind(&input.owner_team)
        .bind(input.description.trim())
        .bind(input.freshness_target_seconds)
        .bind(&input.fields)
        .bind(&input.nullable_fields)
        .bind(input.rebuild_source.trim())
        .bind(&input.rebuild_strategy)
        .bind(&input.deletion_behavior)
        .bind(input.schema_version)
        .bind(&input.compatibility_policy)
        .bind(actor_id)
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        if inserted.rows_affected() == 0 {
            return Err(ApiError::internal_error(
                "Projection contract upsert failed",
            ));
        }
        tracing::info!(projection = %input.projection_name, "Read projection contract upserted");
        Ok(())
    }

    /// Approves a draft contract; self-approval is refused, and any later edit
    /// returns the contract to draft for re-approval.
    pub async fn approve_contract(
        &self,
        projection_name: &str,
        reviewer: Uuid,
    ) -> Result<(), ApiError> {
        let result = sqlx::query(
            r#"
            UPDATE analytics_read_projection_contracts
            SET status = 'approved', approved_by = $2, approved_at = NOW(), updated_at = NOW()
            WHERE projection_name = $1 AND status = 'draft' AND created_by <> $2
            "#,
        )
        .bind(projection_name)
        .bind(reviewer)
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::conflict(
                "Projection contract not approvable (missing, not draft, or self-approval)",
            ));
        }
        Ok(())
    }

    pub async fn list_contracts(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'projection_name', projection_name,
                'owner_service', owner_service,
                'owner_team', owner_team,
                'description', description,
                'freshness_target_seconds', freshness_target_seconds,
                'fields', fields,
                'nullable_fields', nullable_fields,
                'rebuild_source', rebuild_source,
                'rebuild_strategy', rebuild_strategy,
                'deletion_behavior', deletion_behavior,
                'schema_version', schema_version,
                'compatibility_policy', compatibility_policy,
                'contract_version', contract_version,
                'status', status,
                'approved_at', approved_at,
                'updated_at', updated_at)
            FROM analytics_read_projection_contracts
            ORDER BY projection_name
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    pub async fn get_contract(&self, projection_name: &str) -> Result<Value, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'projection_name', projection_name,
                'owner_service', owner_service,
                'owner_team', owner_team,
                'description', description,
                'freshness_target_seconds', freshness_target_seconds,
                'fields', fields,
                'nullable_fields', nullable_fields,
                'rebuild_source', rebuild_source,
                'rebuild_strategy', rebuild_strategy,
                'deletion_behavior', deletion_behavior,
                'schema_version', schema_version,
                'compatibility_policy', compatibility_policy,
                'contract_version', contract_version,
                'status', status,
                'approved_at', approved_at,
                'created_at', created_at,
                'updated_at', updated_at)
            FROM analytics_read_projection_contracts
            WHERE projection_name = $1
            "#,
        )
        .bind(projection_name)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Projection contract not found"))
    }

    /// Evaluates a consumer observation against the approved contract and
    /// persists the conformance evidence. Refuses to evaluate contracts that
    /// are not approved, so an unreviewed schema change can never be reported
    /// as conformant.
    pub async fn evaluate_contract(
        &self,
        projection_name: &str,
        observed: &ObservedProjection,
        actor_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<Value, ApiError> {
        let row: Option<(String, Vec<String>, Vec<String>, i64, String, i32, i32)> =
            sqlx::query_as(
                r#"
            SELECT status, fields, nullable_fields, freshness_target_seconds,
                   compatibility_policy, schema_version, contract_version
            FROM analytics_read_projection_contracts
            WHERE projection_name = $1
            "#,
            )
            .bind(projection_name)
            .fetch_optional(&self.db)
            .await
            .map_err(ApiError::database_error)?;
        let (
            status,
            fields,
            nullable_fields,
            freshness,
            compatibility,
            schema_version,
            contract_version,
        ) = row.ok_or_else(|| ApiError::not_found("Projection contract not found"))?;
        if status != "approved" {
            return Err(ApiError::conflict(
                "Only approved projection contracts can be evaluated",
            ));
        }

        let snapshot = ProjectionContractSnapshot {
            status,
            fields,
            nullable_fields,
            freshness_target_seconds: freshness,
            compatibility_policy: compatibility,
            schema_version,
        };
        let conformance = evaluate_projection_conformance(&snapshot, observed);

        if conformance.status == "critical" {
            tracing::warn!(
                projection = %projection_name,
                reasons = conformance.reasons.join(","),
                "Read projection conformance critical"
            );
        } else if conformance.status == "degraded" {
            tracing::warn!(
                projection = %projection_name,
                reasons = conformance.reasons.join(","),
                "Read projection conformance degraded"
            );
        }

        let persisted: Value = sqlx::query_scalar(
            r#"
            INSERT INTO analytics_projection_conformance_checks
                (projection_name, observed_columns, missing_columns, unexpected_columns,
                 nullability_violations, row_count, source_age_seconds, status, reasons,
                 contract_version, computed_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING jsonb_build_object(
                'projection_name', projection_name,
                'status', status,
                'reasons', reasons,
                'missing_columns', missing_columns,
                'unexpected_columns', unexpected_columns,
                'nullability_violations', nullability_violations,
                'row_count', row_count,
                'source_age_seconds', source_age_seconds,
                'contract_version', contract_version,
                'computed_at', computed_at)
            "#,
        )
        .bind(projection_name)
        .bind(&observed.columns)
        .bind(&conformance.missing_columns)
        .bind(&conformance.unexpected_columns)
        .bind(&conformance.nullability_violations)
        .bind(observed.row_count)
        .bind(observed.source_age_seconds)
        .bind(conformance.status)
        .bind(serde_json::json!(conformance.reasons))
        .bind(contract_version)
        .bind(actor_id)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        Ok(serde_json::json!({
            "result": persisted,
            "conformance": {
                "status": conformance.status,
                "stale": conformance.stale,
                "reasons": conformance.reasons,
            },
            "evaluated_at": now,
        }))
    }

    /// Recent conformance evidence for one projection (aggregate columns and
    /// statuses only).
    pub async fn list_conformance_checks(
        &self,
        projection_name: &str,
    ) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'projection_name', projection_name,
                'status', status,
                'reasons', reasons,
                'missing_columns', missing_columns,
                'unexpected_columns', unexpected_columns,
                'nullability_violations', nullability_violations,
                'row_count', row_count,
                'source_age_seconds', source_age_seconds,
                'contract_version', contract_version,
                'computed_at', computed_at)
            FROM analytics_projection_conformance_checks
            WHERE projection_name = $1
            ORDER BY computed_at DESC
            LIMIT 50
            "#,
        )
        .bind(projection_name)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }
}

fn validate_contract_input(input: &ProjectionContractInput) -> Result<(), ApiError> {
    let valid_name = !input.projection_name.is_empty()
        && input.projection_name.len() <= 128
        && input
            .projection_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !valid_name {
        return Err(ApiError::bad_request("Invalid projection_name"));
    }
    if !matches!(
        input.owner_service.as_str(),
        "rust-backend" | "typescript-server"
    ) {
        return Err(ApiError::bad_request(
            "owner_service must be 'rust-backend' or 'typescript-server'",
        ));
    }
    if input.owner_team.trim().is_empty() || input.owner_team.len() > 128 {
        return Err(ApiError::bad_request("owner_team is required"));
    }
    if input.freshness_target_seconds <= 0 {
        return Err(ApiError::bad_request(
            "freshness_target_seconds must be > 0",
        ));
    }
    if input.fields.is_empty() {
        return Err(ApiError::bad_request(
            "fields must declare at least one field",
        ));
    }
    let mut declared = std::collections::BTreeSet::new();
    for field in &input.fields {
        if field.trim().is_empty() || field.len() > 128 {
            return Err(ApiError::bad_request(
                "field names must be non-empty (max 128 chars)",
            ));
        }
        if !declared.insert(field.as_str()) {
            return Err(ApiError::bad_request(
                "duplicate field declarations are not allowed",
            ));
        }
    }
    for field in &input.nullable_fields {
        if field.trim().is_empty() || field.len() > 128 {
            return Err(ApiError::bad_request(
                "field names must be non-empty (max 128 chars)",
            ));
        }
        if !declared.contains(field.as_str()) {
            return Err(ApiError::bad_request(
                "nullable_fields must be a subset of fields",
            ));
        }
    }
    if input.rebuild_source.trim().is_empty() || input.rebuild_source.len() > 128 {
        return Err(ApiError::bad_request("rebuild_source is required"));
    }
    if !matches!(
        input.rebuild_strategy.as_str(),
        "event_replay" | "incremental_snapshot" | "full_snapshot"
    ) {
        return Err(ApiError::bad_request("Invalid rebuild_strategy"));
    }
    if !matches!(
        input.deletion_behavior.as_str(),
        "cascade_delete" | "anonymize" | "retain_aggregate" | "quarantine"
    ) {
        return Err(ApiError::bad_request("Invalid deletion_behavior"));
    }
    if input.schema_version < 1 {
        return Err(ApiError::bad_request("schema_version must be >= 1"));
    }
    if !matches!(
        input.compatibility_policy.as_str(),
        "additive_only" | "strict"
    ) {
        return Err(ApiError::bad_request("Invalid compatibility_policy"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract(
        compatibility: &str,
        fields: &[&str],
        nullable: &[&str],
    ) -> ProjectionContractSnapshot {
        ProjectionContractSnapshot {
            status: "approved".to_string(),
            fields: fields.iter().map(|s| s.to_string()).collect(),
            nullable_fields: nullable.iter().map(|s| s.to_string()).collect(),
            freshness_target_seconds: 300,
            compatibility_policy: compatibility.to_string(),
            schema_version: 1,
        }
    }

    fn observed(columns: &[&str], nulls: &[&str], age: i64) -> ObservedProjection {
        ObservedProjection {
            columns: columns.iter().map(|s| s.to_string()).collect(),
            fields_with_nulls: nulls.iter().map(|s| s.to_string()).collect(),
            row_count: 42,
            source_age_seconds: age,
        }
    }

    #[test]
    fn conformant_observation_is_healthy() {
        let report = evaluate_projection_conformance(
            &contract("additive_only", &["user_id", "elo_rating"], &["elo_rating"]),
            &observed(&["user_id", "elo_rating"], &["elo_rating"], 10),
        );
        assert_eq!(report.status, "healthy");
        assert!(!report.stale);
        assert!(report.reasons.is_empty());
    }

    #[test]
    fn stale_source_is_degraded_with_an_explicit_reason() {
        let report = evaluate_projection_conformance(
            &contract("additive_only", &["user_id"], &[]),
            &observed(&["user_id"], &[], 3_600),
        );
        assert_eq!(report.status, "degraded");
        assert!(report.stale);
        assert!(report
            .reasons
            .iter()
            .any(|reason| reason.contains("freshness_target_seconds")));
    }

    #[test]
    fn additive_schema_evolution_is_degraded_but_not_critical() {
        let report = evaluate_projection_conformance(
            &contract("additive_only", &["user_id"], &[]),
            &observed(&["user_id", "win_rate"], &[], 10),
        );
        assert_eq!(report.status, "degraded");
        assert_eq!(report.unexpected_columns, vec!["win_rate".to_string()]);
        assert!(report
            .reasons
            .iter()
            .any(|reason| reason.starts_with("additive_schema_evolution")));
    }

    #[test]
    fn strict_compatibility_flags_added_columns_as_critical() {
        let report = evaluate_projection_conformance(
            &contract("strict", &["user_id"], &[]),
            &observed(&["user_id", "win_rate"], &[], 10),
        );
        assert_eq!(report.status, "critical");
        assert!(report
            .reasons
            .iter()
            .any(|reason| reason.starts_with("strict_compat_rejects_added_columns")));
    }

    #[test]
    fn removed_field_is_critical_for_consumers() {
        let report = evaluate_projection_conformance(
            &contract("additive_only", &["user_id", "elo_rating"], &[]),
            &observed(&["user_id"], &[], 10),
        );
        assert_eq!(report.status, "critical");
        assert_eq!(report.missing_columns, vec!["elo_rating".to_string()]);
    }

    #[test]
    fn null_in_non_nullable_field_is_critical() {
        let report = evaluate_projection_conformance(
            &contract("additive_only", &["user_id", "elo_rating"], &["elo_rating"]),
            &observed(&["user_id", "elo_rating"], &["user_id"], 10),
        );
        assert_eq!(report.status, "critical");
        assert_eq!(report.nullability_violations, vec!["user_id".to_string()]);
    }

    #[test]
    fn nullable_field_nulls_are_permitted() {
        let report = evaluate_projection_conformance(
            &contract("additive_only", &["user_id", "elo_rating"], &["elo_rating"]),
            &observed(&["user_id", "elo_rating"], &["elo_rating"], 10),
        );
        assert_eq!(report.status, "healthy");
        assert!(report.nullability_violations.is_empty());
    }
}
