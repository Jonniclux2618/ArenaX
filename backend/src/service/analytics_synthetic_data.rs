//! Governed synthetic datasets for analytics development (#440).
//!
//! Generates realistic but non-identifying linked records (users, matches,
//! tournament results) from a reproducible seed, records every generation run
//! in a ledger, and refuses to run against production environments so local
//! and CI analytics fixtures can never contain production personal data.

use crate::api_error::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::env;
use uuid::Uuid;

/// Personal-data field names that must never appear in a synthetic payload.
const PII_FIELD_DENYLIST: &[&str] = &[
    "email",
    "phone",
    "phone_number",
    "wallet_address",
    "wallet_secret",
    "secret_key",
    "password",
    "token",
    "ssn",
    "national_id",
    "ip_address",
];

#[derive(Debug, Clone, Deserialize)]
pub struct SyntheticDatasetInput {
    pub dataset_name: String,
    pub owner: String,
    pub seed: i64,
    pub record_count: i32,
    pub purpose: String,
}

#[derive(Debug, Serialize)]
pub struct SyntheticGenerateResult {
    pub run_id: Uuid,
    pub dataset_name: String,
    pub seed: i64,
    pub requested_records: i32,
    pub inserted_records: i32,
    pub status: String,
    pub reused: bool,
    pub checksum: String,
}

/// One generated, linked synthetic record.
#[derive(Debug, Clone, PartialEq)]
pub struct SyntheticRecord {
    pub record_type: &'static str,
    pub record_key: String,
    pub linked_key: Option<String>,
    pub payload: Value,
}

/// Deterministic splitmix64 PRNG — identical seeds always produce identical
/// record streams, on every platform, without an external RNG dependency.
#[derive(Debug, Clone)]
pub struct SyntheticRng {
    state: u64,
}

impl SyntheticRng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    /// Bounded value in `[0, bound)`; `bound` must be non-zero.
    pub fn next_below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound.max(1)
    }
}

#[derive(Clone)]
pub struct AnalyticsSyntheticDataService {
    db: PgPool,
}

impl AnalyticsSyntheticDataService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Registers (or updates) a synthetic dataset specification. The dataset
    /// must already be governed by an active, non-restricted contract so the
    /// synthetic stream inherits its approved purpose and de-identification
    /// rule. Admin-only at the HTTP boundary.
    pub async fn register_dataset(
        &self,
        input: &SyntheticDatasetInput,
        actor_id: Uuid,
    ) -> Result<(), ApiError> {
        validate_synthetic_dataset(input)?;
        ensure_environment_permits_synthetic_data(None, None)?;
        let tier: Option<String> = sqlx::query_scalar(
            "SELECT access_tier FROM analytics_dataset_contracts WHERE dataset_name = $1",
        )
        .bind(&input.dataset_name)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        let tier = tier.ok_or_else(|| {
            ApiError::not_found("Register the dataset contract before seeding synthetic data")
        })?;
        if tier == "restricted" {
            return Err(ApiError::forbidden(
                "Restricted datasets cannot host synthetic records",
            ));
        }

        sqlx::query(
            r#"
            INSERT INTO analytics_synthetic_datasets
                (dataset_name, seed, record_count, owner, purpose, status, created_by, updated_at)
            VALUES ($1, $2, $3, $4, $5, 'active', $6, NOW())
            ON CONFLICT (dataset_name) DO UPDATE SET
                seed = EXCLUDED.seed,
                record_count = EXCLUDED.record_count,
                owner = EXCLUDED.owner,
                purpose = EXCLUDED.purpose,
                status = 'active',
                updated_at = NOW()
            "#,
        )
        .bind(&input.dataset_name)
        .bind(input.seed)
        .bind(input.record_count)
        .bind(input.owner.trim())
        .bind(input.purpose.trim())
        .bind(actor_id)
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        Ok(())
    }

    pub async fn list_datasets(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'dataset_name', dataset.dataset_name,
                'owner', dataset.owner,
                'purpose', dataset.purpose,
                'seed', dataset.seed,
                'record_count', dataset.record_count,
                'status', dataset.status,
                'contract_access_tier', contract.access_tier,
                'created_at', dataset.created_at,
                'updated_at', dataset.updated_at
            )
            FROM analytics_synthetic_datasets dataset
            JOIN analytics_dataset_contracts contract
              ON contract.dataset_name = dataset.dataset_name
            ORDER BY dataset.dataset_name
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Deterministically materializes the linked records for a registered
    /// specification. Repeating the same (dataset, seed, record_count)
    /// request reuses the recorded run instead of duplicating rows, so
    /// operator retries and CI reruns are safe.
    pub async fn generate(
        &self,
        dataset_name: &str,
        seed: i64,
        record_count: i32,
        actor_id: Uuid,
    ) -> Result<SyntheticGenerateResult, ApiError> {
        if dataset_name.trim().is_empty() {
            return Err(ApiError::bad_request("dataset_name is required"));
        }
        if seed < 0 {
            return Err(ApiError::bad_request("seed must be a non-negative integer"));
        }
        if !(1..=100_000).contains(&record_count) {
            return Err(ApiError::bad_request(
                "record_count must be between 1 and 100000",
            ));
        }
        ensure_environment_permits_synthetic_data(None, None)?;

        let spec: Option<(i64, i32)> = sqlx::query_as(
            "SELECT seed, record_count FROM analytics_synthetic_datasets WHERE dataset_name = $1",
        )
        .bind(dataset_name)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        let (spec_seed, spec_count) = spec
            .ok_or_else(|| ApiError::not_found("Synthetic dataset specification not found"))?;
        if seed != spec_seed || record_count != spec_count {
            return Err(ApiError::conflict(
                "Requested seed/record_count do not match the registered synthetic specification",
            ));
        }

        // Idempotent replay: a completed run for the exact request is reused.
        if let Some(run) = sqlx::query_scalar::<_, Value>(
            r#"
            SELECT jsonb_build_object(
                'run_id', id, 'dataset_name', dataset_name, 'seed', seed,
                'requested_records', requested_records,
                'inserted_records', inserted_records,
                'status', status, 'reused', TRUE, 'checksum', checksum
            )
            FROM analytics_synthetic_runs
            WHERE dataset_name = $1 AND seed = $2 AND requested_records = $3
              AND status = 'succeeded'
            ORDER BY started_at DESC
            LIMIT 1
            "#,
        )
        .bind(dataset_name)
        .bind(seed)
        .bind(record_count)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?
        {
            return Ok(run_to_result(&run));
        }

        let records = build_synthetic_records(seed as u64, record_count);
        let checksum = records_checksum(&records);
        let run_id = Uuid::new_v4();
        let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;
        sqlx::query(
            "INSERT INTO analytics_synthetic_runs (id, dataset_name, seed, requested_records, started_by) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(run_id)
        .bind(dataset_name)
        .bind(seed)
        .bind(record_count)
        .bind(actor_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        // Serialise concurrent generations of the same dataset.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtext($1))")
            .bind(dataset_name)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        // Replace the previous materialisation so the dataset always matches
        // its registered (seed, count) specification exactly.
        sqlx::query("DELETE FROM analytics_synthetic_records WHERE dataset_name = $1")
            .bind(dataset_name)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        for record in &records {
            if let Err(error) = ensure_payload_is_non_identifying(&record.payload) {
                sqlx::query(
                    r#"
                    UPDATE analytics_synthetic_runs
                    SET status = 'failed', completed_at = NOW(), error_code = 'pii_detected'
                    WHERE id = $1
                    "#,
                )
                .bind(run_id)
                .execute(&mut *tx)
                .await
                .map_err(ApiError::database_error)?;
                tx.commit().await.map_err(ApiError::database_error)?;
                tracing::error!(
                    dataset = %dataset_name,
                    run_id = %run_id,
                    error = %error,
                    "Synthetic generation aborted: payload failed the privacy guard"
                );
                return Err(ApiError::bad_request(error));
            }
            sqlx::query(
                r#"
                INSERT INTO analytics_synthetic_records
                    (dataset_name, record_type, record_key, linked_key, payload)
                VALUES ($1, $2, $3, $4, $5)
                ON CONFLICT (dataset_name, record_key) DO NOTHING
                "#,
            )
            .bind(dataset_name)
            .bind(record.record_type)
            .bind(&record.record_key)
            .bind(&record.linked_key)
            .bind(&record.payload)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;
        }

        sqlx::query(
            r#"
            UPDATE analytics_synthetic_runs
            SET status = 'succeeded', inserted_records = $2, checksum = $3, completed_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(run_id)
        .bind(records.len() as i32)
        .bind(&checksum)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        sqlx::query(
            "UPDATE analytics_synthetic_datasets SET status = 'active', updated_at = NOW() WHERE dataset_name = $1",
        )
        .bind(dataset_name)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        tx.commit().await.map_err(ApiError::database_error)?;

        tracing::info!(
            dataset = %dataset_name,
            run_id = %run_id,
            seed = seed,
            records = records.len(),
            "Synthetic analytics dataset generated"
        );
        Ok(SyntheticGenerateResult {
            run_id,
            dataset_name: dataset_name.to_string(),
            seed,
            requested_records: record_count,
            inserted_records: records.len() as i32,
            status: "succeeded".to_string(),
            reused: false,
            checksum,
        })
    }

    pub async fn list_runs(&self, dataset_name: Option<&str>) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'run_id', id, 'dataset_name', dataset_name, 'seed', seed,
                'requested_records', requested_records,
                'inserted_records', inserted_records,
                'status', status, 'reused', FALSE, 'checksum', checksum,
                'error_code', error_code, 'started_at', started_at,
                'completed_at', completed_at
            )
            FROM analytics_synthetic_runs
            WHERE ($1::VARCHAR IS NULL OR dataset_name = $1)
            ORDER BY started_at DESC
            LIMIT 200
            "#,
        )
        .bind(dataset_name)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Removes every materialised record for a dataset. The run ledger is
    /// retained so operators keep an audit trail of what was generated.
    pub async fn purge_dataset(&self, dataset_name: &str) -> Result<i64, ApiError> {
        let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;
        let deleted = sqlx::query("DELETE FROM analytics_synthetic_records WHERE dataset_name = $1")
            .bind(dataset_name)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?
            .rows_affected() as i64;
        let updated = sqlx::query(
            "UPDATE analytics_synthetic_datasets SET status = 'purged', updated_at = NOW() WHERE dataset_name = $1",
        )
        .bind(dataset_name)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;
        tx.commit().await.map_err(ApiError::database_error)?;
        if updated.rows_affected() == 0 {
            return Err(ApiError::not_found("Synthetic dataset specification not found"));
        }
        tracing::info!(
            dataset = %dataset_name,
            deleted_records = deleted,
            "Synthetic analytics dataset purged"
        );
        Ok(deleted)
    }
}

fn run_to_result(run: &Value) -> SyntheticGenerateResult {
    SyntheticGenerateResult {
        run_id: run
            .get("run_id")
            .and_then(Value::as_str)
            .and_then(|id| Uuid::parse_str(id).ok())
            .unwrap_or_else(Uuid::new_v4),
        dataset_name: run
            .get("dataset_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        seed: run.get("seed").and_then(Value::as_i64).unwrap_or(0),
        requested_records: run
            .get("requested_records")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32,
        inserted_records: run
            .get("inserted_records")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32,
        status: run
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("succeeded")
            .to_string(),
        reused: true,
        checksum: run
            .get("checksum")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    }
}

/// Environment guard: synthetic generation is a development/CI capability.
/// It is refused in production (and against production-looking databases)
/// unless an operator explicitly sets the documented override.
pub fn ensure_environment_permits_synthetic_data(
    app_env_override: Option<&str>,
    database_url_override: Option<&str>,
) -> Result<(), ApiError> {
    let app_env = app_env_override
        .map(str::to_string)
        .unwrap_or_else(|| env::var("APP_ENV").unwrap_or_else(|_| "development".into()));
    let database_url = database_url_override
        .map(str::to_string)
        .unwrap_or_else(|| env::var("DATABASE_URL").unwrap_or_default());
    let override_flag = env::var("ANALYTICS_SYNTHETIC_DATA_ALLOWED").ok();
    synthetic_data_environment_decision(&app_env, &database_url, override_flag.as_deref())
}

/// Pure decision core so tests (and operators) can reason about the guard
/// without mutating process environment variables.
pub fn synthetic_data_environment_decision(
    app_env: &str,
    database_url: &str,
    override_allowed: Option<&str>,
) -> Result<(), ApiError> {
    if override_allowed == Some("true") {
        return Ok(());
    }
    let normalized_env = app_env.trim().to_ascii_lowercase();
    if normalized_env.contains("prod") {
        return Err(ApiError::conflict(
            "Synthetic analytics data cannot be generated in production; run generation in a development or CI environment",
        ));
    }
    let normalized_url = database_url.trim().to_ascii_lowercase();
    if normalized_url.contains("prod") || normalized_url.contains("production") {
        return Err(ApiError::conflict(
            "Synthetic analytics data cannot target a production database; point DATABASE_URL at a local or CI database",
        ));
    }
    Ok(())
}

/// Builds linked, pseudonymous records deterministically from the seed.
/// Record types rotate user -> match -> tournament_result; matches link to
/// the two most recently generated user keys, and tournament results link to
/// the most recent match key, so analytics joins stay realistic.
pub fn build_synthetic_records(seed: u64, record_count: i32) -> Vec<SyntheticRecord> {
    let mut rng = SyntheticRng::new(seed);
    let mut records = Vec::new();
    let mut users: Vec<String> = Vec::new();
    let mut last_match: Option<String> = None;
    for index in 0..record_count.max(0) {
        let slot = index % 3;
        let key = format!("synthetic-{}-{:06}", slot, index + 1);
        let record = match slot {
            0 => {
                let payload = serde_json::json!({
                    "pseudonymous_id": key,
                    "region": REGIONS[rng.next_below(REGIONS.len() as u64) as usize],
                    "elo_rating": 800 + rng.next_below(1700),
                    "joined_days_ago": 1 + rng.next_below(730),
                });
                users.push(key.clone());
                SyntheticRecord {
                    record_type: "user",
                    record_key: key,
                    linked_key: None,
                    payload,
                }
            }
            1 => {
                let opponent = users
                    .get(users.len().saturating_sub(2))
                    .cloned()
                    .unwrap_or_else(|| "synthetic-user-000000".to_string());
                let owner = users.last().cloned().unwrap_or_else(|| opponent.clone());
                let payload = serde_json::json!({
                    "pseudonymous_match_id": key,
                    "player_a": owner,
                    "player_b": opponent,
                    "duration_secs": 60 + rng.next_below(3_600),
                    "game_mode": GAME_MODES[rng.next_below(GAME_MODES.len() as u64) as usize],
                });
                last_match = Some(key.clone());
                SyntheticRecord {
                    record_type: "match",
                    record_key: key,
                    linked_key: Some(opponent),
                    payload,
                }
            }
            _ => {
                let match_key = last_match
                    .clone()
                    .unwrap_or_else(|| "synthetic-match-000000".to_string());
                let payload = serde_json::json!({
                    "pseudonymous_result_id": key,
                    "match": match_key,
                    "final_rank": 1 + rng.next_below(64),
                    "entry_count": 4 + rng.next_below(512),
                });
                SyntheticRecord {
                    record_type: "tournament_result",
                    record_key: key,
                    linked_key: Some(match_key),
                    payload,
                }
            }
        };
        records.push(record);
    }
    records
}

const REGIONS: [&str; 5] = ["eu", "na", "sa", "af", "ap"];
const GAME_MODES: [&str; 4] = ["ranked", "casual", "tournament", "exhibition"];

/// Recursive privacy guard: rejects denylisted field names and values that
/// look like emails or high-entropy wallet secret keys.
pub fn ensure_payload_is_non_identifying(payload: &Value) -> Result<(), String> {
    match payload {
        Value::Object(map) => {
            for (field, value) in map {
                let normalized = field.trim().to_ascii_lowercase();
                if PII_FIELD_DENYLIST.contains(&normalized.as_str()) {
                    return Err(format!("synthetic payloads must not contain the field '{field}'"));
                }
                ensure_payload_is_non_identifying(value)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                ensure_payload_is_non_identifying(item)?;
            }
            Ok(())
        }
        Value::String(text) => {
            if text.contains('@') && text.contains('.') {
                return Err("synthetic payloads must not contain email-like values".to_string());
            }
            if text.len() == 56 && text.starts_with('S') && text.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(
                    "synthetic payloads must not contain wallet secret key material".to_string(),
                );
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Stable digest over the generated record stream: same seed and count must
/// always produce the same checksum.
pub fn records_checksum(records: &[SyntheticRecord]) -> String {
    let mut hasher = Sha256::new();
    for record in records {
        hasher.update(record.record_type.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(record.record_key.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(record.linked_key.as_deref().unwrap_or("").as_bytes());
        hasher.update(&[0u8]);
        hasher.update(canonical_payload(&record.payload).as_bytes());
        hasher.update(&[0u8]);
    }
    format!("{:x}", hasher.finalize())
}

fn canonical_payload(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut pairs: Vec<String> = map
                .iter()
                .map(|(key, item)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_payload(item)
                    )
                })
                .collect();
            pairs.sort();
            format!("{{{}}}", pairs.join(","))
        }
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_payload).collect();
            format!("[{}]", inner.join(","))
        }
        _ => serde_json::to_string(value).unwrap_or_else(|_| "null".into()),
    }
}

fn validate_synthetic_dataset(input: &SyntheticDatasetInput) -> Result<(), ApiError> {
    let valid_name = !input.dataset_name.is_empty()
        && input.dataset_name.len() <= 100
        && input
            .dataset_name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'));
    if !valid_name
        || input.owner.trim().is_empty()
        || input.purpose.trim().is_empty()
        || input.seed < 0
        || !(1..=100_000).contains(&input.record_count)
    {
        return Err(ApiError::bad_request(
            "Invalid synthetic dataset specification",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn same_seed_produces_identical_records() {
        let first = build_synthetic_records(42, 9);
        let second = build_synthetic_records(42, 9);
        assert_eq!(first, second);
        assert_eq!(records_checksum(&first), records_checksum(&second));
    }

    #[test]
    fn different_seed_changes_payload_stream() {
        let first = build_synthetic_records(1, 9);
        let second = build_synthetic_records(2, 9);
        assert_ne!(records_checksum(&first), records_checksum(&second));
    }

    #[test]
    fn records_are_linked_across_types() {
        let records = build_synthetic_records(7, 9);
        assert_eq!(records.len(), 9);
        let types: Vec<_> = records.iter().map(|record| record.record_type).collect();
        assert_eq!(types[0], "user");
        assert_eq!(types[1], "match");
        assert_eq!(types[2], "tournament_result");
        let tournament = &records[2];
        assert_eq!(
            tournament.record_type,
            "tournament_result",
            "record rotation must keep user/match/result ordering"
        );
        // Tournament results link back to the preceding match record.
        assert!(tournament.linked_key.as_deref().unwrap_or("").starts_with("synthetic-match-"));
    }

    #[test]
    fn generated_payloads_pass_the_privacy_guard() {
        let records = build_synthetic_records(1234, 300);
        for record in &records {
            assert!(ensure_payload_is_non_identifying(&record.payload).is_ok());
        }
    }

    #[test]
    fn privacy_guard_rejects_personal_data() {
        assert!(ensure_payload_is_non_identifying(&json!({"email": "a@b.com"})).is_err());
        assert!(ensure_payload_is_non_identifying(&json!({"note": "user@host.tld"})).is_err());
        assert!(ensure_payload_is_non_identifying(&json!({"wallet_secret": "S2K74ER2F4GOK3W"})).is_err());
        assert!(ensure_payload_is_non_identifying(&json!({"nested": {"phone": "080"}})).is_err());
        let secret = format!("S{}", "A".repeat(55));
        assert!(ensure_payload_is_non_identifying(&json!({"value": secret})).is_err());
        assert!(ensure_payload_is_non_identifying(&json!({"region": "eu"})).is_ok());
    }

    #[test]
    fn production_environments_are_refused() {
        assert!(synthetic_data_environment_decision(
            "production",
            "postgres://localhost/arenax",
            Some("false")
        )
        .is_err());
        assert!(synthetic_data_environment_decision(
            "Production",
            "postgres://localhost/arenax",
            None
        )
        .is_err());
    }

    #[test]
    fn development_environments_are_permitted() {
        assert!(synthetic_data_environment_decision(
            "development",
            "postgres://localhost/arenax",
            None
        )
        .is_ok());
        assert!(synthetic_data_environment_decision("ci", "", None).is_ok());
    }

    #[test]
    fn production_database_urls_are_refused_without_override() {
        let blocked = synthetic_data_environment_decision(
            "development",
            "postgres://prod.internal:5432/arenax",
            None,
        );
        assert!(blocked.is_err());
        let allowed = synthetic_data_environment_decision(
            "development",
            "postgres://prod.internal:5432/arenax",
            Some("true"),
        );
        assert!(allowed.is_ok());
    }

    #[test]
    fn dataset_validation_rejects_bad_specs() {
        let base = SyntheticDatasetInput {
            dataset_name: "match_completion".into(),
            owner: "Platform Analytics".into(),
            seed: 1,
            record_count: 10,
            purpose: "local analytics development".into(),
        };
        assert!(validate_synthetic_dataset(&base).is_ok());
        let mut bad = base.clone();
        bad.seed = -1;
        assert!(validate_synthetic_dataset(&bad).is_err());
        let mut bad = base.clone();
        bad.record_count = 0;
        assert!(validate_synthetic_dataset(&bad).is_err());
        let mut bad = base.clone();
        bad.dataset_name = "not valid!".into();
        assert!(validate_synthetic_dataset(&bad).is_err());
    }
}
