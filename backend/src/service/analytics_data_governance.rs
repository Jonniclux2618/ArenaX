use crate::api_error::ApiError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone)]
pub struct AnalyticsDataGovernanceService {
    db: PgPool,
}

#[derive(Debug, Deserialize)]
pub struct EventTimePolicyInput {
    pub dataset_name: String,
    pub owner: String,
    pub event_time_field: String,
    pub processing_time_field: String,
    pub allowed_lateness_seconds: i32,
    pub replay_window_seconds: i32,
    pub correction_mode: String,
}

#[derive(Debug, Deserialize)]
pub struct ScorecardThresholdInput {
    pub entity_name: String,
    pub owner: String,
    pub completeness_min_pct: f64,
    pub uniqueness_min_pct: f64,
    pub freshness_max_seconds: i32,
    pub referential_integrity_min_pct: f64,
    pub severity: String,
}

#[derive(Debug, Deserialize)]
pub struct MetricLineageInput {
    pub metric_name: String,
    pub owner: String,
    pub definition: String,
    pub source_datasets: Value,
    pub source_events: Value,
    pub transformations: Value,
    pub freshness_seconds: i32,
    pub quality_checks: Value,
    pub lineage_version: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct FeatureDefinitionInput {
    pub model_name: String,
    pub feature_name: String,
    pub version: i32,
    pub owner: String,
    pub input_schema: Value,
    pub computation_spec: Value,
    pub source_datasets: Value,
}

#[derive(Debug, Deserialize)]
pub struct FeatureComputeInput {
    pub model_name: String,
    pub feature_name: String,
    pub version: i32,
    pub subject_id: Option<String>,
    pub input: Value,
}

#[derive(Debug, Serialize)]
pub struct EventArrivalDecision {
    pub accepted: bool,
    pub status: String,
    pub lateness_seconds: i64,
    pub correction_mode: String,
    pub reason: Option<String>,
}

impl AnalyticsDataGovernanceService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    // #432
    pub async fn upsert_event_time_policy(
        &self,
        input: &EventTimePolicyInput,
        actor_id: Uuid,
    ) -> Result<(), ApiError> {
        validate_policy_input(input)?;
        let result = sqlx::query(
            r#"INSERT INTO analytics_event_time_policies
                (dataset_name, owner, event_time_field, processing_time_field, allowed_lateness_seconds, replay_window_seconds, correction_mode, updated_by, updated_at)
               SELECT $1,$2,$3,$4,$5,$6,$7,$8,NOW()
               WHERE EXISTS (SELECT 1 FROM analytics_dataset_contracts WHERE dataset_name=$1 AND status='active')
               ON CONFLICT (dataset_name) DO UPDATE SET
                owner=EXCLUDED.owner, event_time_field=EXCLUDED.event_time_field, processing_time_field=EXCLUDED.processing_time_field,
                allowed_lateness_seconds=EXCLUDED.allowed_lateness_seconds, replay_window_seconds=EXCLUDED.replay_window_seconds,
                correction_mode=EXCLUDED.correction_mode, updated_by=EXCLUDED.updated_by, updated_at=NOW()"#,
        ).bind(&input.dataset_name).bind(input.owner.trim()).bind(input.event_time_field.trim()).bind(input.processing_time_field.trim())
         .bind(input.allowed_lateness_seconds).bind(input.replay_window_seconds).bind(&input.correction_mode).bind(actor_id)
         .execute(&self.db).await.map_err(ApiError::database_error)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::not_found("Active dataset contract not found"));
        }
        sqlx::query(
            r#"UPDATE analytics_dataset_contracts SET event_time_field=$2, processing_time_field=$3, allowed_lateness_seconds=$4,
                      replay_window_seconds=$5, correction_mode=$6, updated_by=$7, updated_at=NOW() WHERE dataset_name=$1"#,
        ).bind(&input.dataset_name).bind(input.event_time_field.trim()).bind(input.processing_time_field.trim())
         .bind(input.allowed_lateness_seconds).bind(input.replay_window_seconds).bind(&input.correction_mode).bind(actor_id)
         .execute(&self.db).await.map_err(ApiError::database_error)?;
        Ok(())
    }

    pub async fn get_event_time_policy(&self, dataset_name: &str) -> Result<Value, ApiError> {
        let row = sqlx::query_scalar::<_, Value>(
            r#"SELECT jsonb_build_object(
                'dataset_name',dataset_name,'owner',owner,'event_time_field',event_time_field,
                'processing_time_field',processing_time_field,'allowed_lateness_seconds',allowed_lateness_seconds,
                'replay_window_seconds',replay_window_seconds,'correction_mode',correction_mode,'updated_at',updated_at
            ) FROM analytics_event_time_policies WHERE dataset_name=$1"#,
        ).bind(dataset_name).fetch_optional(&self.db).await.map_err(ApiError::database_error)?;
        if let Some(v) = row {
            return Ok(v);
        }
        sqlx::query_scalar::<_, Value>(
            r#"SELECT jsonb_build_object(
                'dataset_name',dataset_name,'owner',owner,'event_time_field',event_time_field,
                'processing_time_field',processing_time_field,'allowed_lateness_seconds',allowed_lateness_seconds,
                'replay_window_seconds',replay_window_seconds,'correction_mode',correction_mode,'updated_at',updated_at
            ) FROM analytics_dataset_contracts WHERE dataset_name=$1"#,
        ).bind(dataset_name).fetch_optional(&self.db).await.map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Event-time policy not found"))
    }

    pub async fn list_event_time_policies(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"SELECT jsonb_build_object(
                'dataset_name',dataset_name,'owner',owner,'event_time_field',event_time_field,
                'processing_time_field',processing_time_field,'allowed_lateness_seconds',allowed_lateness_seconds,
                'replay_window_seconds',replay_window_seconds,'correction_mode',correction_mode,'updated_at',updated_at
            ) FROM analytics_event_time_policies ORDER BY dataset_name"#,
        ).fetch_all(&self.db).await.map_err(ApiError::database_error)
    }

    /// Evaluates an event against the dataset's event-time policy (no persistence).
    /// Used by publishers/consumers to make lateness/correction decisions explicit.
    pub async fn evaluate_event_time(
        &self,
        dataset_name: &str,
        event_at: DateTime<Utc>,
        received_at: DateTime<Utc>,
    ) -> Result<EventArrivalDecision, ApiError> {
        let policy = self.get_event_time_policy(dataset_name).await?;
        let allowed = policy
            .get("allowed_lateness_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(300);
        let window = policy
            .get("replay_window_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(86400);
        let mode = policy
            .get("correction_mode")
            .and_then(Value::as_str)
            .unwrap_or("reject")
            .to_string();
        let lateness = (received_at - event_at).num_seconds();
        if lateness < 0 {
            return Ok(EventArrivalDecision {
                accepted: false,
                status: "quarantined".into(),
                lateness_seconds: lateness,
                correction_mode: mode,
                reason: Some("event_time_in_future".into()),
            });
        }
        if lateness <= allowed {
            return Ok(EventArrivalDecision {
                accepted: true,
                status: "on_time".into(),
                lateness_seconds: lateness,
                correction_mode: mode,
                reason: None,
            });
        }
        if lateness <= window && mode == "accept_within_window" {
            return Ok(EventArrivalDecision {
                accepted: true,
                status: "late_correction_accepted".into(),
                lateness_seconds: lateness,
                correction_mode: mode,
                reason: Some("late_within_replay_window".into()),
            });
        }
        Ok(EventArrivalDecision {
            accepted: false,
            status: "quarantined".into(),
            lateness_seconds: lateness,
            correction_mode: mode,
            reason: Some("late_arrival".into()),
        })
    }

    // #433
    pub async fn upsert_scorecard_threshold(
        &self,
        input: &ScorecardThresholdInput,
        actor_id: Uuid,
    ) -> Result<(), ApiError> {
        validate_scorecard_threshold(input)?;
        sqlx::query(
            r#"INSERT INTO analytics_quality_scorecard_thresholds
                (entity_name, owner, completeness_min_pct, uniqueness_min_pct, freshness_max_seconds, referential_integrity_min_pct, severity, updated_by, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,NOW())
               ON CONFLICT (entity_name) DO UPDATE SET
                owner=EXCLUDED.owner, completeness_min_pct=EXCLUDED.completeness_min_pct, uniqueness_min_pct=EXCLUDED.uniqueness_min_pct,
                freshness_max_seconds=EXCLUDED.freshness_max_seconds, referential_integrity_min_pct=EXCLUDED.referential_integrity_min_pct,
                severity=EXCLUDED.severity, updated_by=EXCLUDED.updated_by, updated_at=NOW()"#,
        ).bind(&input.entity_name).bind(input.owner.trim()).bind(input.completeness_min_pct).bind(input.uniqueness_min_pct)
         .bind(input.freshness_max_seconds).bind(input.referential_integrity_min_pct).bind(&input.severity).bind(actor_id)
         .execute(&self.db).await.map_err(ApiError::database_error)?;
        Ok(())
    }

    pub async fn list_scorecard_thresholds(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(r#"SELECT jsonb_build_object(
            'entity_name',entity_name,'owner',owner,'completeness_min_pct',completeness_min_pct,'uniqueness_min_pct',uniqueness_min_pct,
            'freshness_max_seconds',freshness_max_seconds,'referential_integrity_min_pct',referential_integrity_min_pct,'severity',severity,'updated_at',updated_at
        ) FROM analytics_quality_scorecard_thresholds ORDER BY entity_name"#).fetch_all(&self.db).await.map_err(ApiError::database_error)
    }

    pub async fn compute_scorecard(
        &self,
        entity_name: &str,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        let threshold: Option<(String,f64,f64,i32,f64,String)> = sqlx::query_as(
            r#"SELECT owner, completeness_min_pct::FLOAT8, uniqueness_min_pct::FLOAT8, freshness_max_seconds, referential_integrity_min_pct::FLOAT8, severity
               FROM analytics_quality_scorecard_thresholds WHERE entity_name=$1"#,
        ).bind(entity_name).fetch_optional(&self.db).await.map_err(ApiError::database_error)?;
        let (owner, c_min, u_min, fresh_max, ri_min, severity) =
            threshold.ok_or_else(|| ApiError::not_found("Scorecard threshold not found"))?;
        let (sample_size, completeness_pct, uniqueness_pct, freshness_seconds, ref_pct, details) =
            match entity_name {
                "users" => self.score_users().await?,
                "matches" => self.score_matches().await?,
                "tournament_results" => self.score_tournament_results().await?,
                "ledger_projections" => self.score_ledger_projections().await?,
                _ => return Err(ApiError::bad_request("Unsupported scorecard entity")),
            };
        let mut failed: Vec<&str> = Vec::new();
        if completeness_pct < c_min {
            failed.push("completeness");
        }
        if uniqueness_pct < u_min {
            failed.push("uniqueness");
        }
        if freshness_seconds.unwrap_or(i64::MAX) > i64::from(fresh_max) {
            failed.push("freshness");
        }
        if ref_pct < ri_min {
            failed.push("referential_integrity");
        }
        let status = if failed.is_empty() {
            "healthy"
        } else if severity == "critical" || failed.contains(&"referential_integrity") {
            "critical"
        } else {
            "degraded"
        };
        let row: Value = sqlx::query_scalar(
            r#"INSERT INTO analytics_quality_scorecards
                (entity_name,sample_size,completeness_pct,uniqueness_pct,freshness_seconds,referential_integrity_pct,status,owner,details,computed_by)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
               RETURNING jsonb_build_object('id',id,'entity_name',entity_name,'measured_at',measured_at,'sample_size',sample_size,
                'completeness_pct',completeness_pct,'uniqueness_pct',uniqueness_pct,'freshness_seconds',freshness_seconds,
                'referential_integrity_pct',referential_integrity_pct,'status',status,'owner',owner,'details',details,'failed_checks',$11)"#,
        ).bind(entity_name).bind(sample_size).bind(completeness_pct).bind(uniqueness_pct).bind(freshness_seconds).bind(ref_pct)
         .bind(status).bind(&owner).bind(details).bind(actor_id).bind(serde_json::json!(failed))
         .fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        if status != "healthy" {
            tracing::warn!(entity=%entity_name, status=%status, "Data quality scorecard breached threshold");
        }
        Ok(row)
    }

    async fn score_users(&self) -> Result<(i64, f64, f64, Option<i64>, f64, Value), ApiError> {
        let (total, complete, distinct_email, freshness): (i64,i64,i64,Option<i64>) = sqlx::query_as(
            "SELECT COUNT(*)::BIGINT, COUNT(*) FILTER (WHERE email IS NOT NULL AND username IS NOT NULL)::BIGINT, COUNT(DISTINCT email)::BIGINT, EXTRACT(EPOCH FROM (NOW()-MAX(created_at)))::BIGINT FROM users"
        ).fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        Ok((
            total,
            pct(complete, total),
            pct(distinct_email, total),
            freshness,
            100.0,
            serde_json::json!({"distinct_emails":distinct_email}),
        ))
    }
    async fn score_matches(&self) -> Result<(i64, f64, f64, Option<i64>, f64, Value), ApiError> {
        let (total,complete,distinct_id,freshness,bad_refs):(i64,i64,i64,Option<i64>,i64)=sqlx::query_as(
            r#"SELECT COUNT(*)::BIGINT,
                      COUNT(*) FILTER (WHERE game_mode IS NOT NULL AND status IS NOT NULL AND created_at IS NOT NULL)::BIGINT,
                      COUNT(DISTINCT id)::BIGINT, EXTRACT(EPOCH FROM (NOW()-MAX(created_at)))::BIGINT,
                      COUNT(*) FILTER (WHERE (player1_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM users u WHERE u.id=matches.player1_id))
                          OR (player2_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM users u WHERE u.id=matches.player2_id))
                          OR (tournament_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM tournaments t WHERE t.id=matches.tournament_id)))::BIGINT
               FROM matches"#).fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        Ok((
            total,
            pct(complete, total),
            pct(distinct_id, total),
            freshness,
            pct(total - bad_refs, total),
            serde_json::json!({"broken_references":bad_refs}),
        ))
    }
    async fn score_tournament_results(
        &self,
    ) -> Result<(i64, f64, f64, Option<i64>, f64, Value), ApiError> {
        let (total,complete,distinct_pair,freshness,bad_refs):(i64,i64,i64,Option<i64>,i64)=sqlx::query_as(
            r#"SELECT COUNT(*)::BIGINT, COUNT(*) FILTER (WHERE final_rank IS NOT NULL AND status IS NOT NULL)::BIGINT,
                      COUNT(DISTINCT (tournament_id,user_id))::BIGINT, EXTRACT(EPOCH FROM (NOW()-MAX(registered_at)))::BIGINT,
                      COUNT(*) FILTER (WHERE NOT EXISTS (SELECT 1 FROM tournaments t WHERE t.id=tp.tournament_id)
                          OR NOT EXISTS (SELECT 1 FROM users u WHERE u.id=tp.user_id))::BIGINT
               FROM tournament_participants tp WHERE status IN (3,4,5) OR final_rank IS NOT NULL"#).fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        Ok((
            total,
            pct(complete, total),
            pct(distinct_pair, total),
            freshness,
            pct(total - bad_refs, total),
            serde_json::json!({"broken_references":bad_refs}),
        ))
    }
    async fn score_ledger_projections(
        &self,
    ) -> Result<(i64, f64, f64, Option<i64>, f64, Value), ApiError> {
        let (total,complete,distinct_hash,freshness,bad_refs):(i64,i64,i64,Option<i64>,i64)=sqlx::query_as(
            r#"SELECT COUNT(*)::BIGINT,
                      COUNT(*) FILTER (WHERE transaction_hash IS NOT NULL AND status IS NOT NULL AND created_at IS NOT NULL)::BIGINT,
                      COUNT(DISTINCT transaction_hash)::BIGINT, EXTRACT(EPOCH FROM (NOW()-MAX(created_at)))::BIGINT,
                      COUNT(*) FILTER (WHERE user_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM users u WHERE u.id=st.user_id))::BIGINT
               FROM stellar_transactions st"#).fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        Ok((
            total,
            pct(complete, total),
            pct(distinct_hash, total),
            freshness,
            pct(total - bad_refs, total),
            serde_json::json!({"broken_user_references":bad_refs}),
        ))
    }

    pub async fn list_scorecards(&self, entity_name: &str) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"SELECT jsonb_build_object('id',id,'entity_name',entity_name,'measured_at',measured_at,'sample_size',sample_size,
                'completeness_pct',completeness_pct,'uniqueness_pct',uniqueness_pct,'freshness_seconds',freshness_seconds,
                'referential_integrity_pct',referential_integrity_pct,'status',status,'owner',owner,'details',details)
               FROM analytics_quality_scorecards WHERE entity_name=$1 ORDER BY measured_at DESC LIMIT 50"#,
        ).bind(entity_name).fetch_all(&self.db).await.map_err(ApiError::database_error)
    }

    // #434
    pub async fn upsert_metric_lineage(
        &self,
        input: &MetricLineageInput,
        actor_id: Uuid,
    ) -> Result<(), ApiError> {
        validate_lineage_input(input)?;
        sqlx::query(
            r#"INSERT INTO analytics_metric_lineage
                (metric_name, owner, definition, source_datasets, source_events, transformations, freshness_seconds, quality_checks, lineage_version, updated_by, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,NOW())
               ON CONFLICT (metric_name) DO UPDATE SET
                owner=EXCLUDED.owner, definition=EXCLUDED.definition, source_datasets=EXCLUDED.source_datasets, source_events=EXCLUDED.source_events,
                transformations=EXCLUDED.transformations, freshness_seconds=EXCLUDED.freshness_seconds, quality_checks=EXCLUDED.quality_checks,
                lineage_version=analytics_metric_lineage.lineage_version + 1, updated_by=EXCLUDED.updated_by, updated_at=NOW()"#,
        ).bind(&input.metric_name).bind(input.owner.trim()).bind(input.definition.trim())
         .bind(&input.source_datasets).bind(&input.source_events).bind(&input.transformations)
         .bind(input.freshness_seconds).bind(&input.quality_checks).bind(input.lineage_version.unwrap_or(1)).bind(actor_id)
         .execute(&self.db).await.map_err(ApiError::database_error)?;
        Ok(())
    }

    pub async fn get_metric_lineage(&self, metric_name: &str) -> Result<Value, ApiError> {
        sqlx::query_scalar::<_, Value>(r#"SELECT jsonb_build_object(
            'metric_name',metric_name,'owner',owner,'definition',definition,'source_datasets',source_datasets,'source_events',source_events,
            'transformations',transformations,'freshness_seconds',freshness_seconds,'quality_checks',quality_checks,'lineage_version',lineage_version,'updated_at',updated_at
        ) FROM analytics_metric_lineage WHERE metric_name=$1"#).bind(metric_name).fetch_optional(&self.db).await.map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Metric lineage not found"))
    }

    pub async fn list_metric_lineage(&self) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(r#"SELECT jsonb_build_object(
            'metric_name',metric_name,'owner',owner,'definition',definition,'source_datasets',source_datasets,'source_events',source_events,
            'transformations',transformations,'freshness_seconds',freshness_seconds,'quality_checks',quality_checks,'lineage_version',lineage_version,'updated_at',updated_at
        ) FROM analytics_metric_lineage ORDER BY metric_name"#).fetch_all(&self.db).await.map_err(ApiError::database_error)
    }

    // #435
    pub async fn create_feature_definition(
        &self,
        input: &FeatureDefinitionInput,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        validate_feature_definition(input)?;
        let row: Value = sqlx::query_scalar(
            r#"INSERT INTO analytics_feature_definitions
                (model_name, feature_name, version, owner, status, input_schema, computation_spec, source_datasets, created_by)
               VALUES ($1,$2,$3,$4,'draft',$5,$6,$7,$8)
               RETURNING jsonb_build_object('id',id,'model_name',model_name,'feature_name',feature_name,'version',version,'status',status)"#,
        ).bind(&input.model_name).bind(&input.feature_name).bind(input.version).bind(input.owner.trim())
         .bind(&input.input_schema).bind(&input.computation_spec).bind(&input.source_datasets).bind(actor_id)
         .fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        Ok(row)
    }

    pub async fn approve_feature_definition(
        &self,
        definition_id: Uuid,
        reviewer: Uuid,
    ) -> Result<(), ApiError> {
        let result = sqlx::query(
            r#"UPDATE analytics_feature_definitions SET status='approved', approved_by=$2, approved_at=NOW(), updated_at=NOW()
               WHERE id=$1 AND status='draft' AND created_by <> $2"#,
        ).bind(definition_id).bind(reviewer).execute(&self.db).await.map_err(ApiError::database_error)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::conflict(
                "Feature definition not approvable (missing, not draft, or self-approval)",
            ));
        }
        Ok(())
    }

    pub async fn list_feature_definitions(&self, model_name: &str) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(r#"SELECT jsonb_build_object('id',id,'model_name',model_name,'feature_name',feature_name,'version',version,'owner',owner,'status',status,'source_datasets',source_datasets,'approved_at',approved_at,'created_at',created_at)
            FROM analytics_feature_definitions WHERE model_name=$1 ORDER BY feature_name, version DESC"#)
            .bind(model_name).fetch_all(&self.db).await.map_err(ApiError::database_error)
    }

    pub async fn compute_feature(
        &self,
        input: &FeatureComputeInput,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        let def: Option<(Uuid,String,String,i32,String,Value,Value)> = sqlx::query_as(
            r#"SELECT id, model_name, feature_name, version, status, input_schema, computation_spec
               FROM analytics_feature_definitions WHERE model_name=$1 AND feature_name=$2 AND version=$3"#,
        ).bind(&input.model_name).bind(&input.feature_name).bind(input.version)
         .fetch_optional(&self.db).await.map_err(ApiError::database_error)?;
        let (def_id, model_name, feature_name, version, status, input_schema, computation_spec) =
            def.ok_or_else(|| ApiError::not_found("Feature definition not found"))?;
        if status != "approved" {
            return Err(ApiError::conflict(
                "Only approved feature definitions can be computed",
            ));
        }
        let schema_validator = jsonschema::draft7::options()
            .build(&input_schema)
            .map_err(|e| ApiError::internal_error(format!("Stored feature schema invalid: {e}")))?;
        if !schema_validator.is_valid(&input.input) {
            return Err(ApiError::bad_request(
                "Feature input does not match approved input_schema",
            ));
        }
        let canonical = canonical_json(&input.input);
        let digest = sha256_hex(canonical.as_bytes());
        if let Some(existing) = sqlx::query_scalar::<_, Value>(
            r#"SELECT jsonb_build_object('id',id,'definition_id',definition_id,'model_name',model_name,'feature_name',feature_name,'version',version,'subject_id',subject_id,
                'input_digest',input_digest,'output_value',output_value,'provenance',provenance,'computed_at',computed_at,'reused',true)
               FROM analytics_feature_computations WHERE definition_id=$1 AND input_digest=$2 ORDER BY computed_at DESC LIMIT 1"#,
        ).bind(def_id).bind(&digest).fetch_optional(&self.db).await.map_err(ApiError::database_error)? { return Ok(existing); }
        let output = compute_feature_output(&computation_spec, &input.input)?;
        let provenance = serde_json::json!({"definition_id":def_id,"model_name":model_name,"feature_name":feature_name,"version":version,"input_digest":digest,
            "source_datasets": computation_spec.get("source_datasets").cloned().unwrap_or_else(|| serde_json::json!([])),
            "computation": computation_spec.get("op").cloned().unwrap_or_else(|| serde_json::json!("unknown"))});
        let row: Value = sqlx::query_scalar(
            r#"INSERT INTO analytics_feature_computations
                (definition_id,model_name,feature_name,version,subject_id,input_digest,input_payload,output_value,provenance,computed_by)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
               RETURNING jsonb_build_object('id',id,'definition_id',definition_id,'model_name',model_name,'feature_name',feature_name,'version',version,
                'subject_id',subject_id,'input_digest',input_digest,'output_value',output_value,'provenance',provenance,'computed_at',computed_at,'reused',false)"#,
        ).bind(def_id).bind(&model_name).bind(&feature_name).bind(version).bind(&input.subject_id).bind(&digest).bind(&input.input).bind(output).bind(provenance).bind(actor_id)
         .fetch_one(&self.db).await.map_err(ApiError::database_error)?;
        Ok(row)
    }
}

fn validate_policy_input(input: &EventTimePolicyInput) -> Result<(), ApiError> {
    let valid_name = !input.dataset_name.is_empty()
        && input.dataset_name.len() <= 100
        && input
            .dataset_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !valid_name
        || input.owner.trim().is_empty()
        || input.event_time_field.trim().is_empty()
        || input.processing_time_field.trim().is_empty()
        || input.allowed_lateness_seconds < 0
        || input.replay_window_seconds < 0
        || !matches!(
            input.correction_mode.as_str(),
            "reject" | "accept_within_window"
        )
    {
        return Err(ApiError::bad_request("Invalid event-time policy"));
    }
    Ok(())
}
fn validate_scorecard_threshold(input: &ScorecardThresholdInput) -> Result<(), ApiError> {
    let valid = !input.entity_name.is_empty()
        && input
            .entity_name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_')
        && !input.owner.trim().is_empty()
        && (0.0..=100.0).contains(&input.completeness_min_pct)
        && (0.0..=100.0).contains(&input.uniqueness_min_pct)
        && (0.0..=100.0).contains(&input.referential_integrity_min_pct)
        && input.freshness_max_seconds > 0
        && matches!(input.severity.as_str(), "info" | "warning" | "critical");
    if !valid {
        return Err(ApiError::bad_request("Invalid scorecard threshold"));
    }
    Ok(())
}
fn validate_lineage_input(input: &MetricLineageInput) -> Result<(), ApiError> {
    let valid_name = !input.metric_name.is_empty()
        && input.metric_name.len() <= 120
        && input
            .metric_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !valid_name
        || input.owner.trim().is_empty()
        || input.definition.trim().is_empty()
        || !input.source_datasets.is_array()
        || !input.source_events.is_array()
        || !input.transformations.is_array()
        || !input.quality_checks.is_array()
        || input.freshness_seconds <= 0
    {
        return Err(ApiError::bad_request("Invalid metric lineage record"));
    }
    Ok(())
}
fn validate_feature_definition(input: &FeatureDefinitionInput) -> Result<(), ApiError> {
    let name_ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 120
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    if !name_ok(&input.model_name)
        || !name_ok(&input.feature_name)
        || input.version <= 0
        || input.owner.trim().is_empty()
        || !input.input_schema.is_object()
        || !input.computation_spec.is_object()
        || !input.source_datasets.is_array()
    {
        return Err(ApiError::bad_request("Invalid feature definition"));
    }
    let op = input
        .computation_spec
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("");
    let field = input
        .computation_spec
        .get("field")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !matches!(op, "identity" | "sum" | "ratio") || field.is_empty() {
        return Err(ApiError::bad_request(
            "computation_spec must declare supported op and field",
        ));
    }
    if op == "ratio"
        && input
            .computation_spec
            .get("denominator_field")
            .and_then(Value::as_str)
            .unwrap_or("")
            .is_empty()
    {
        return Err(ApiError::bad_request(
            "ratio computation_spec requires denominator_field",
        ));
    }
    if input.input_schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err(ApiError::bad_request(
            "feature input_schema must be an object schema",
        ));
    }
    Ok(())
}
fn pct(numerator: i64, denominator: i64) -> f64 {
    if denominator <= 0 {
        return 100.0;
    }
    ((numerator as f64 / denominator as f64) * 10000.0).round() / 100.0
}
fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().cloned().collect();
            keys.sort();
            let inner: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(&k).unwrap(),
                        canonical_json(&map[&k])
                    )
                })
                .collect();
            format!("{{{}}}", inner.join(","))
        }
        Value::Array(items) => {
            let inner: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", inner.join(","))
        }
        _ => serde_json::to_string(value).unwrap_or_else(|_| "null".to_string()),
    }
}
fn compute_feature_output(spec: &Value, input: &Value) -> Result<f64, ApiError> {
    let op = spec.get("op").and_then(Value::as_str).unwrap_or("");
    let field = spec.get("field").and_then(Value::as_str).unwrap_or("");
    let read = |name: &str| -> Result<f64, ApiError> {
        input
            .get(name)
            .and_then(Value::as_f64)
            .ok_or_else(|| ApiError::bad_request(format!("Missing numeric input field '{name}'")))
    };
    let value = match op {
        "identity" => read(field)?,
        "sum" => {
            let fields = spec
                .get("fields")
                .and_then(Value::as_array)
                .ok_or_else(|| ApiError::bad_request("sum requires fields"))?;
            let mut sum = 0.0f64;
            for f in fields {
                sum += read(
                    f.as_str()
                        .ok_or_else(|| ApiError::bad_request("sum field must be string"))?,
                )?;
            }
            sum
        }
        "ratio" => {
            let den_name = spec
                .get("denominator_field")
                .and_then(Value::as_str)
                .unwrap_or("");
            let den = read(den_name)?;
            if den == 0.0 {
                return Err(ApiError::bad_request("ratio denominator cannot be zero"));
            }
            read(field)? / den
        }
        _ => return Err(ApiError::bad_request("Unsupported computation op")),
    };
    if !value.is_finite() {
        return Err(ApiError::bad_request("Computed feature is not finite"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_json_is_order_independent() {
        let a = json!({"b":1,"a":2});
        let b = json!({"a":2,"b":1});
        assert_eq!(canonical_json(&a), canonical_json(&b));
    }

    #[test]
    fn feature_output_is_deterministic() {
        let spec = json!({"op":"ratio","field":"wins","denominator_field":"matches"});
        let input = json!({"wins":3,"matches":4});
        let v1 = compute_feature_output(&spec, &input).unwrap();
        let v2 = compute_feature_output(&spec, &input).unwrap();
        assert_eq!(v1, v2);
        assert!((v1 - 0.75).abs() < 1e-9);
    }

    #[test]
    fn policy_input_validation_rejects_bad_mode() {
        let bad = EventTimePolicyInput {
            dataset_name: "d".into(),
            owner: "o".into(),
            event_time_field: "event_at".into(),
            processing_time_field: "received_at".into(),
            allowed_lateness_seconds: 1,
            replay_window_seconds: 1,
            correction_mode: "yolo".into(),
        };
        assert!(validate_policy_input(&bad).is_err());
    }

    #[test]
    fn lineage_validation_requires_arrays() {
        let bad = MetricLineageInput {
            metric_name: "m".into(),
            owner: "o".into(),
            definition: "d".into(),
            source_datasets: json!("x"),
            source_events: json!([]),
            transformations: json!([]),
            freshness_seconds: 60,
            quality_checks: json!([]),
            lineage_version: Some(1),
        };
        assert!(validate_lineage_input(&bad).is_err());
    }
}
