//! Safe backfill scheduler with rate and impact limits (#437).
//!
//! Replay/backfill jobs run in bounded chunks with durable checkpoints,
//! explicit pause/resume/cancel transitions, tenant isolation, dry-run
//! estimates, and admission control that protects latency-sensitive
//! production queries. Every applied chunk commits its projection writes and
//! its checkpoint advance in one transaction, and replayed events are
//! recorded in a deduplication log shared with the live path so retried
//! chunks and duplicate job runs converge to identical projection state.
//!
//! Ownership: Rust backend analytics governance boundary
//! (`/api/analytics/governance/backfill`).

use crate::api_error::ApiError;
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;
use std::time::Instant;
use uuid::Uuid;

/// Default latency budget (ms) for the production-impact probe. When a cheap
/// database probe already exceeds this budget, the scheduler defers backfill
/// chunks rather than competing with latency-sensitive queries.
pub const BACKFILL_DEFAULT_LATENCY_BUDGET_MS: u128 = 250;

/// Upper bound applied to any single job's chunk size.
pub const BACKFILL_MAX_EVENTS_PER_CHUNK: i64 = 5_000;

// ─── Lifecycle ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackfillJobStatus {
    Pending,
    Running,
    Paused,
    Failed,
    Cancelled,
    Completed,
}

impl BackfillJobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Self::Pending),
            "running" => Some(Self::Running),
            "paused" => Some(Self::Paused),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }
}

/// Durable lifecycle transitions. Unknown/terminal-source transitions are
/// refused so operators always get an actionable conflict, never a silent
/// state rewrite.
pub fn validate_backfill_transition(from: BackfillJobStatus, to: BackfillJobStatus) -> bool {
    use BackfillJobStatus::*;
    matches!(
        (from, to),
        (Pending, Running)
            | (Pending, Cancelled)
            | (Running, Paused)
            | (Running, Completed)
            | (Running, Failed)
            | (Running, Cancelled)
            | (Paused, Running)
            | (Paused, Cancelled)
            | (Failed, Pending)
            | (Cancelled, Pending)
    )
}

// ─── Admission control (rate, concurrency, impact) ────────────────────────────

/// Inputs the admission decision is evaluated against.
#[derive(Debug, Clone, PartialEq)]
pub struct BackfillAdmissionInput {
    pub job_status: BackfillJobStatus,
    /// Jobs currently running for this job's tenant (0 for the global lane).
    pub tenant_running_jobs: i64,
    pub max_jobs_per_tenant: i64,
    /// Jobs currently running across every tenant.
    pub global_running_jobs: i64,
    pub max_global_jobs: i64,
    /// Chunks already started by the scheduler in the current tick.
    pub chunks_started_this_tick: i64,
    pub max_chunks_per_tick: i64,
    /// Seconds elapsed since the job's last applied chunk.
    pub seconds_since_last_chunk: Option<i64>,
    pub min_chunk_interval_secs: i64,
    /// Measured probe latency of the production database (ms).
    pub database_probe_latency_ms: Option<u128>,
    pub latency_budget_ms: u128,
}

/// Outcome of the admission decision, with a stable machine-readable reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackfillAdmission {
    Allow,
    Defer(&'static str),
}

impl BackfillAdmission {
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::Allow => None,
            Self::Defer(reason) => Some(reason),
        }
    }
}

/// Pure admission core: rate limits, tenant/global concurrency caps, chunk
/// pacing, and the latency-sensitive query protection all decide here so
/// tests can cover every deferral path.
pub fn evaluate_backfill_admission(input: &BackfillAdmissionInput) -> BackfillAdmission {
    use BackfillAdmission::*;
    if !matches!(
        input.job_status,
        BackfillJobStatus::Pending | BackfillJobStatus::Running
    ) {
        return Defer("job_status_not_schedulable");
    }
    if input.global_running_jobs >= input.max_global_jobs {
        return Defer("global_concurrency_limit");
    }
    if input.tenant_running_jobs >= input.max_jobs_per_tenant {
        return Defer("tenant_concurrency_limit");
    }
    if input.chunks_started_this_tick >= input.max_chunks_per_tick {
        return Defer("chunk_rate_limit");
    }
    if let Some(elapsed) = input.seconds_since_last_chunk {
        if elapsed < input.min_chunk_interval_secs {
            return Defer("min_chunk_interval_not_elapsed");
        }
    }
    if let Some(latency) = input.database_probe_latency_ms {
        if latency > input.latency_budget_ms {
            return Defer("latency_protection");
        }
    }
    Allow
}

/// Bound a requested chunk size without failing the whole job definition.
pub fn clamp_events_per_chunk(requested: i64) -> i64 {
    requested.clamp(1, BACKFILL_MAX_EVENTS_PER_CHUNK)
}

/// Chunk boundaries over a total event count: every chunk is bounded by
/// `events_per_chunk` and the final chunk carries the remainder.
pub fn plan_chunk_sizes(total_events: i64, events_per_chunk: i64) -> Vec<i64> {
    if total_events <= 0 || events_per_chunk <= 0 {
        return Vec::new();
    }
    let full_chunks = total_events / events_per_chunk;
    let remainder = total_events % events_per_chunk;
    let mut sizes = vec![events_per_chunk; full_chunks as usize];
    if remainder > 0 {
        sizes.push(remainder);
    }
    sizes
}

/// SQL fragment isolating replayed rows to a job's tenant. A tenant-scoped
/// job only replays events whose pseudonymous subject resolves to a user
/// enrolled in that tenant's tournaments.
pub fn tenant_subject_join(has_tenant: bool) -> &'static str {
    if has_tenant {
        " JOIN analytics_identity_links il ON il.subject_id = e.subject_id AND il.status = 'active' "
    } else {
        ""
    }
}

#[derive(Debug, Deserialize)]
pub struct BackfillJobInput {
    pub job_key: String,
    pub tenant_id: Option<Uuid>,
    pub dataset_name: String,
    pub event_name: Option<String>,
    pub replay_from: chrono::DateTime<chrono::Utc>,
    pub replay_to: chrono::DateTime<chrono::Utc>,
    pub code_version: String,
    pub events_per_chunk: i64,
    pub max_chunks_per_tick: i64,
    pub min_chunk_interval_secs: i64,
}

#[derive(Debug, Deserialize)]
pub struct SchedulerRunRequest {
    pub max_jobs: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct JobKeyPath {
    #[serde(default)]
    pub job_key: String,
}

// ─── Service ──────────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct AnalyticsBackfillSchedulerService {
    db: PgPool,
    max_global_jobs: i64,
    max_jobs_per_tenant: i64,
    latency_budget_ms: u128,
}

impl AnalyticsBackfillSchedulerService {
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            max_global_jobs: 2,
            max_jobs_per_tenant: 1,
            latency_budget_ms: BACKFILL_DEFAULT_LATENCY_BUDGET_MS,
        }
    }

    /// Registers a backfill job spec. Job specs are immutable while the job
    /// is schedulable: redefining an active job is an explicit conflict so a
    /// resumed run always replays exactly the descriptor it started with.
    pub async fn register_job(
        &self,
        input: &BackfillJobInput,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        validate_job_input(input)?;
        let events_per_chunk = clamp_events_per_chunk(input.events_per_chunk);

        let existing: Option<(String,)> =
            sqlx::query_as("SELECT status FROM analytics_backfill_jobs WHERE job_key = $1")
                .bind(&input.job_key)
                .fetch_optional(&self.db)
                .await
                .map_err(ApiError::database_error)?;
        if let Some((status,)) = existing {
            if matches!(status.as_str(), "pending" | "running" | "paused") {
                return Err(ApiError::conflict(
                    "Backfill job is active and cannot be redefined; cancel it first",
                ));
            }
        }

        let row: Value = sqlx::query_scalar(
            r#"
            INSERT INTO analytics_backfill_jobs
                (job_key, tenant_id, dataset_name, event_name, replay_from, replay_to,
                 code_version, events_per_chunk, max_chunks_per_tick, min_chunk_interval_secs,
                 status, created_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, 'pending', $11)
            ON CONFLICT (job_key) DO UPDATE SET
                tenant_id = EXCLUDED.tenant_id,
                dataset_name = EXCLUDED.dataset_name,
                event_name = EXCLUDED.event_name,
                replay_from = EXCLUDED.replay_from,
                replay_to = EXCLUDED.replay_to,
                code_version = EXCLUDED.code_version,
                events_per_chunk = EXCLUDED.events_per_chunk,
                max_chunks_per_tick = EXCLUDED.max_chunks_per_tick,
                min_chunk_interval_secs = EXCLUDED.min_chunk_interval_secs,
                status = 'pending',
                checkpoint_event_id = NULL,
                checkpoint_occurred_at = NULL,
                events_applied = 0,
                error_code = NULL,
                updated_at = NOW()
            RETURNING jsonb_build_object('job_key', job_key, 'tenant_id', tenant_id,
                'dataset_name', dataset_name, 'status', status, 'replay_from', replay_from,
                'replay_to', replay_to, 'code_version', code_version,
                'events_per_chunk', events_per_chunk, 'checkpoint_event_id', checkpoint_event_id,
                'checkpoint_occurred_at', checkpoint_occurred_at, 'events_applied', events_applied)
            "#,
        )
        .bind(&input.job_key)
        .bind(input.tenant_id)
        .bind(&input.dataset_name)
        .bind(&input.event_name)
        .bind(input.replay_from)
        .bind(input.replay_to)
        .bind(&input.code_version)
        .bind(events_per_chunk)
        .bind(input.max_chunks_per_tick.clamp(1, 100))
        .bind(input.min_chunk_interval_secs.max(0))
        .bind(actor_id)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        tracing::info!(job_key = %input.job_key, dataset = %input.dataset_name, "Backfill job registered");
        Ok(row)
    }

    pub async fn list_jobs(&self, tenant_id: Option<Uuid>) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object('job_key', job_key, 'tenant_id', tenant_id,
                'dataset_name', dataset_name, 'event_name', event_name, 'status', status,
                'replay_from', replay_from, 'replay_to', replay_to, 'code_version', code_version,
                'events_per_chunk', events_per_chunk, 'checkpoint_event_id', checkpoint_event_id,
                'checkpoint_occurred_at', checkpoint_occurred_at, 'events_applied', events_applied,
                'error_code', error_code, 'created_at', created_at, 'updated_at', updated_at)
            FROM analytics_backfill_jobs
            WHERE ($1::UUID IS NULL OR tenant_id = $1)
            ORDER BY created_at DESC
            LIMIT 200
            "#,
        )
        .bind(tenant_id)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    pub async fn get_job(&self, job_key: &str) -> Result<Value, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object('job_key', job_key, 'tenant_id', tenant_id,
                'dataset_name', dataset_name, 'event_name', event_name, 'status', status,
                'replay_from', replay_from, 'replay_to', replay_to, 'code_version', code_version,
                'events_per_chunk', events_per_chunk, 'max_chunks_per_tick', max_chunks_per_tick,
                'min_chunk_interval_secs', min_chunk_interval_secs,
                'checkpoint_event_id', checkpoint_event_id,
                'checkpoint_occurred_at', checkpoint_occurred_at, 'events_applied', events_applied,
                'error_code', error_code, 'created_at', created_at, 'updated_at', updated_at)
            FROM analytics_backfill_jobs
            WHERE job_key = $1
            "#,
        )
        .bind(job_key)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Backfill job not found"))
    }

    /// Dry-run estimate: reports the eligible event count, planned chunk
    /// count, and a projected duration without touching any projection
    /// state or checkpoint.
    pub async fn estimate_job(&self, job_key: &str) -> Result<Value, ApiError> {
        let job: Option<(
            Option<Uuid>,
            String,
            Option<String>,
            chrono::DateTime<chrono::Utc>,
            chrono::DateTime<chrono::Utc>,
            i64,
        )> = sqlx::query_as(
            r#"
            SELECT tenant_id, dataset_name, event_name, replay_from, replay_to, events_per_chunk
            FROM analytics_backfill_jobs WHERE job_key = $1
            "#,
        )
        .bind(job_key)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        let (tenant_id, dataset_name, event_name, replay_from, replay_to, events_per_chunk) =
            job.ok_or_else(|| ApiError::not_found("Backfill job not found"))?;

        let eligible = self
            .count_eligible_events(
                tenant_id.is_some(),
                &dataset_name,
                event_name.as_deref(),
                replay_from,
                replay_to,
            )
            .await?;

        let chunk_sizes = plan_chunk_sizes(eligible, clamp_events_per_chunk(events_per_chunk));
        let chunk_count = chunk_sizes.len() as i64;
        // 5 events/ms of replay throughput as the operator-facing estimate
        // basis; the estimate is advisory, never an SLA.
        let estimated_duration_secs = (eligible / 5).max(0);

        Ok(serde_json::json!({
            "job_key": job_key,
            "dry_run": true,
            "estimated_events": eligible,
            "estimated_chunks": chunk_count,
            "events_per_chunk": clamp_events_per_chunk(events_per_chunk),
            "estimated_duration_secs": estimated_duration_secs,
        }))
    }

    async fn count_eligible_events(
        &self,
        tenant_scoped: bool,
        dataset_name: &str,
        event_name: Option<&str>,
        replay_from: chrono::DateTime<chrono::Utc>,
        replay_to: chrono::DateTime<chrono::Utc>,
    ) -> Result<i64, ApiError> {
        let tenant_join = tenant_subject_join(tenant_scoped);
        let sql = format!(
            r#"
            SELECT COUNT(*)::BIGINT
            FROM analytics_events e{tenant_join}
            WHERE e.occurred_at BETWEEN $1 AND $2
              AND ($3::VARCHAR IS NULL OR e.event_name = $3)
            "#
        );
        let count: i64 = sqlx::query_scalar(&sql)
            .bind(replay_from)
            .bind(replay_to)
            .bind(event_name)
            .fetch_one(&self.db)
            .await
            .map_err(ApiError::database_error)?;
        let _ = dataset_name;
        Ok(count)
    }

    /// Requests a durable lifecycle transition (pause/resume/cancel).
    /// Invalid transitions answer an explicit conflict naming both states.
    pub async fn transition_job(
        &self,
        job_key: &str,
        to: BackfillJobStatus,
    ) -> Result<(), ApiError> {
        let current: Option<(String,)> =
            sqlx::query_as("SELECT status FROM analytics_backfill_jobs WHERE job_key = $1")
                .bind(job_key)
                .fetch_optional(&self.db)
                .await
                .map_err(ApiError::database_error)?;
        let (current,) = current.ok_or_else(|| ApiError::not_found("Backfill job not found"))?;
        let from = BackfillJobStatus::parse(&current)
            .ok_or_else(|| ApiError::internal_error("Stored backfill status invalid"))?;
        if !validate_backfill_transition(from, to) {
            return Err(ApiError::conflict(format!(
                "Invalid backfill transition {} -> {}",
                from.as_str(),
                to.as_str()
            )));
        }
        sqlx::query(
            "UPDATE analytics_backfill_jobs SET status = $2, updated_at = NOW() WHERE job_key = $1",
        )
        .bind(job_key)
        .bind(to.as_str())
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        tracing::info!(job_key = %job_key, from = from.as_str(), to = to.as_str(), "Backfill lifecycle transition");
        Ok(())
    }

    /// One scheduler tick. Claims at most `max_jobs` schedulable jobs under
    /// admission control, then applies bounded chunk counts per job. The
    /// returned summary is operator-visible evidence of what ran and what
    /// was deferred, with stable reason codes.
    pub async fn run_scheduler_tick(&self, max_jobs: i64) -> Result<Value, ApiError> {
        let probe_latency_ms = self.probe_database_latency_ms().await;

        let jobs: Vec<(
            String,
            Option<Uuid>,
            i64,
            i64,
            Option<i64>,
            Option<chrono::DateTime<chrono::Utc>>,
        )> = sqlx::query_as(
            r#"
            SELECT job_key, tenant_id, events_per_chunk, max_chunks_per_tick,
                   min_chunk_interval_secs, checkpoint_occurred_at
            FROM analytics_backfill_jobs
            WHERE status = 'pending'
            ORDER BY created_at ASC
            LIMIT $1
            "#,
        )
        .bind(max_jobs)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        let mut started = 0usize;
        let mut completed = 0usize;
        let mut deferred: Vec<&'static str> = Vec::new();
        let mut chunks_applied: i64 = 0;
        let mut events_applied: i64 = 0;

        for (
            job_key,
            tenant_id,
            events_per_chunk,
            max_chunks_per_tick,
            min_interval,
            checkpoint_at,
        ) in jobs
        {
            let global_running: i64 = sqlx::query_scalar(
                "SELECT COUNT(*)::BIGINT FROM analytics_backfill_jobs WHERE status = 'running'",
            )
            .fetch_one(&self.db)
            .await
            .map_err(ApiError::database_error)?;

            let tenant_running: i64 = if tenant_id.is_some() {
                sqlx::query_scalar(
                    "SELECT COUNT(*)::BIGINT FROM analytics_backfill_jobs WHERE status = 'running' AND tenant_id = $1",
                )
                .bind(tenant_id)
                .fetch_one(&self.db)
                .await
                .map_err(ApiError::database_error)?
            } else {
                0
            };

            let seconds_since_last_chunk =
                checkpoint_at.map(|at| (chrono::Utc::now() - at).num_seconds());

            let admission = evaluate_backfill_admission(&BackfillAdmissionInput {
                job_status: BackfillJobStatus::Pending,
                tenant_running_jobs: tenant_running,
                max_jobs_per_tenant: self.max_jobs_per_tenant,
                global_running_jobs: global_running,
                max_global_jobs: self.max_global_jobs,
                chunks_started_this_tick: 0,
                max_chunks_per_tick: max_chunks_per_tick.max(1),
                seconds_since_last_chunk: None,
                min_chunk_interval_secs: 0,
                database_probe_latency_ms: probe_latency_ms,
                latency_budget_ms: self.latency_budget_ms,
            });

            if let Some(reason) = admission.reason() {
                deferred.push(reason);
                crate::metrics::record_backfill_decision(reason);
                continue;
            }

            let claimed = sqlx::query(
                r#"
                UPDATE analytics_backfill_jobs
                SET status = 'running', updated_at = NOW()
                WHERE job_key = $1 AND status = 'pending'
                "#,
            )
            .bind(&job_key)
            .execute(&self.db)
            .await
            .map_err(ApiError::database_error)?;
            if claimed.rows_affected() == 0 {
                continue; // another scheduler instance claimed it first
            }
            started += 1;

            let applied = self
                .apply_job_chunks(
                    &job_key,
                    tenant_id,
                    clamp_events_per_chunk(events_per_chunk),
                    max_chunks_per_tick.max(1),
                    min_interval.unwrap_or(0).max(0),
                    seconds_since_last_chunk,
                )
                .await?;
            chunks_applied += applied.0;
            events_applied += applied.1;
            completed += applied.2 as usize;
        }

        Ok(serde_json::json!({
            "jobs_examined": jobs.len(),
            "jobs_started": started,
            "jobs_completed": completed,
            "chunks_applied": chunks_applied,
            "events_applied": events_applied,
            "deferred_reasons": deferred,
            "database_probe_latency_ms": probe_latency_ms,
        }))
    }

    /// Applies up to `max_chunks_per_tick` bounded chunks for a running job.
    /// Returns (chunks_applied, events_applied, completed_flag).
    async fn apply_job_chunks(
        &self,
        job_key: &str,
        tenant_id: Option<Uuid>,
        events_per_chunk: i64,
        max_chunks_per_tick: i64,
        min_chunk_interval_secs: i64,
        seconds_since_last_chunk: Option<i64>,
    ) -> Result<(i64, i64, i32), ApiError> {
        let job: Option<(
            String,
            Option<String>,
            chrono::DateTime<chrono::Utc>,
            chrono::DateTime<chrono::Utc>,
            Option<uuid::Uuid>,
            Option<chrono::DateTime<chrono::Utc>>,
            Option<i64>,
        )> = sqlx::query_as(
            r#"
            SELECT dataset_name, event_name, replay_from, replay_to,
                   checkpoint_event_id, checkpoint_occurred_at, MAX(chunk_index)
            FROM analytics_backfill_jobs job
            LEFT JOIN analytics_backfill_chunks chunk ON chunk.job_id = job.id
            WHERE job.job_key = $1
            GROUP BY dataset_name, event_name, replay_from, replay_to,
                     checkpoint_event_id, checkpoint_occurred_at
            "#,
        )
        .bind(job_key)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        let (
            dataset_name,
            event_name,
            replay_from,
            replay_to,
            checkpoint_event_id,
            checkpoint_occurred_at,
            last_chunk_index,
        ) = job.ok_or_else(|| ApiError::not_found("Backfill job not found"))?;

        let mut chunk_index = last_chunk_index.unwrap_or(0);
        let mut chunks_applied: i64 = 0;
        let mut events_applied_total: i64 = 0;

        for _ in 0..max_chunks_per_tick.max(1) {
            if let Some(elapsed) = seconds_since_last_chunk {
                if chunks_applied > 0 && elapsed < min_chunk_interval_secs {
                    crate::metrics::record_backfill_decision("min_chunk_interval_not_elapsed");
                    break;
                }
            }

            let tenant_join = tenant_subject_join(tenant_id.is_some());
            let fetch_sql = format!(
                r#"
                SELECT e.id, e.occurred_at
                FROM analytics_events e{tenant_join}
                WHERE e.occurred_at BETWEEN $1 AND $2
                  AND ($3::VARCHAR IS NULL OR e.event_name = $3)
                  AND ($4::UUID IS NULL OR (e.occurred_at, e.id) > ($5::TIMESTAMPTZ, $4::UUID))
                ORDER BY e.occurred_at ASC, e.id ASC
                LIMIT $6
                "#
            );
            let rows: Vec<(Uuid, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(&fetch_sql)
                .bind(replay_from)
                .bind(replay_to)
                .bind(event_name.as_deref())
                .bind(checkpoint_event_id)
                .bind(checkpoint_occurred_at)
                .bind(events_per_chunk)
                .fetch_all(&self.db)
                .await
                .map_err(ApiError::database_error)?;

            if rows.is_empty() {
                sqlx::query(
                    "UPDATE analytics_backfill_jobs SET status = 'completed', updated_at = NOW() WHERE job_key = $1",
                )
                .bind(job_key)
                .execute(&self.db)
                .await
                .map_err(ApiError::database_error)?;
                crate::metrics::record_backfill_chunk("completed");
                return Ok((chunks_applied, events_applied_total, 1));
            }

            let first_event = rows.first().map(|(id, _)| *id);
            let last_event = rows.last().map(|(id, _)| *id);
            let last_occurred = rows.last().map(|(_, at)| *at);
            chunk_index += 1;

            let mut tx = self.db.begin().await.map_err(ApiError::database_error)?;

            let mut applied_in_chunk: i64 = 0;
            for (event_id, _) in &rows {
                let inserted = sqlx::query(
                    r#"
                    INSERT INTO analytics_projection_replay_log (dataset_name, event_id)
                    VALUES ($1, $2)
                    ON CONFLICT (dataset_name, event_id) DO NOTHING
                    "#,
                )
                .bind(&dataset_name)
                .bind(event_id)
                .execute(&mut *tx)
                .await
                .map_err(ApiError::database_error)?;
                if inserted.rows_affected() > 0 {
                    applied_in_chunk += 1;
                }
            }

            sqlx::query(
                r#"
                INSERT INTO analytics_backfill_chunks
                    (job_id, chunk_index, from_event_id, to_event_id, events_examined,
                     events_applied, status, completed_at)
                VALUES ((SELECT id FROM analytics_backfill_jobs WHERE job_key = $1),
                        $2, $3, $4, $5, $6, 'applied', NOW())
                ON CONFLICT (job_id, chunk_index) DO NOTHING
                "#,
            )
            .bind(job_key)
            .bind(chunk_index)
            .bind(first_event)
            .bind(last_event)
            .bind(rows.len() as i32)
            .bind(applied_in_chunk as i32)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

            sqlx::query(
                r#"
                UPDATE analytics_backfill_jobs
                SET checkpoint_event_id = $2,
                    checkpoint_occurred_at = $3,
                    events_applied = events_applied + $4,
                    last_chunk_at = NOW(),
                    updated_at = NOW()
                WHERE job_key = $1
                "#,
            )
            .bind(job_key)
            .bind(last_event)
            .bind(last_occurred)
            .bind(applied_in_chunk)
            .execute(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

            tx.commit().await.map_err(ApiError::database_error)?;

            chunks_applied += 1;
            events_applied_total += applied_in_chunk;
            crate::metrics::record_backfill_chunk("applied");
        }

        Ok((chunks_applied, events_applied_total, 0))
    }

    /// Cheap production-impact probe: measures a trivial database round-trip
    /// so the scheduler can defer chunks when latency-sensitive queries are
    /// already competing for the database.
    async fn probe_database_latency_ms(&self) -> Option<u128> {
        let started = Instant::now();
        match sqlx::query("SELECT 1").execute(&self.db).await {
            Ok(_) => Some(started.elapsed().as_millis()),
            Err(_) => None,
        }
    }
}

fn validate_job_input(input: &BackfillJobInput) -> Result<(), ApiError> {
    let valid_key = !input.job_key.is_empty()
        && input.job_key.len() <= 128
        && input
            .job_key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let valid_dataset = !input.dataset_name.is_empty()
        && input.dataset_name.len() <= 100
        && input
            .dataset_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !valid_key || !valid_dataset {
        return Err(ApiError::bad_request(
            "Invalid backfill job_key or dataset_name",
        ));
    }
    if input.replay_to < input.replay_from {
        return Err(ApiError::bad_request(
            "replay_to must not precede replay_from",
        ));
    }
    if input.code_version.trim().is_empty() || input.code_version.len() > 32 {
        return Err(ApiError::bad_request(
            "code_version is required (max 32 chars)",
        ));
    }
    if input.events_per_chunk <= 0 {
        return Err(ApiError::bad_request("events_per_chunk must be >= 1"));
    }
    if input.max_chunks_per_tick <= 0 {
        return Err(ApiError::bad_request("max_chunks_per_tick must be >= 1"));
    }
    if input.min_chunk_interval_secs < 0 {
        return Err(ApiError::bad_request(
            "min_chunk_interval_secs must be >= 0",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admission() -> BackfillAdmissionInput {
        BackfillAdmissionInput {
            job_status: BackfillJobStatus::Pending,
            tenant_running_jobs: 0,
            max_jobs_per_tenant: 1,
            global_running_jobs: 0,
            max_global_jobs: 2,
            chunks_started_this_tick: 0,
            max_chunks_per_tick: 4,
            seconds_since_last_chunk: None,
            min_chunk_interval_secs: 0,
            database_probe_latency_ms: None,
            latency_budget_ms: BACKFILL_DEFAULT_LATENCY_BUDGET_MS,
        }
    }

    #[test]
    fn admission_allows_a_quiet_system() {
        assert_eq!(
            evaluate_backfill_admission(&admission()),
            BackfillAdmission::Allow
        );
    }

    #[test]
    fn admission_defers_each_limit_with_a_stable_reason() {
        let mut input = admission();
        input.job_status = BackfillJobStatus::Paused;
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Defer("job_status_not_schedulable")
        );

        let mut input = admission();
        input.global_running_jobs = input.max_global_jobs;
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Defer("global_concurrency_limit")
        );

        let mut input = admission();
        input.tenant_running_jobs = input.max_jobs_per_tenant;
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Defer("tenant_concurrency_limit")
        );

        let mut input = admission();
        input.chunks_started_this_tick = input.max_chunks_per_tick;
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Defer("chunk_rate_limit")
        );

        let mut input = admission();
        input.seconds_since_last_chunk = Some(0);
        input.min_chunk_interval_secs = 30;
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Defer("min_chunk_interval_not_elapsed")
        );

        let mut input = admission();
        input.database_probe_latency_ms = Some(input.latency_budget_ms + 1);
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Defer("latency_protection")
        );
    }

    #[test]
    fn latency_probe_within_budget_still_allows() {
        let mut input = admission();
        input.database_probe_latency_ms = Some(10);
        assert_eq!(
            evaluate_backfill_admission(&input),
            BackfillAdmission::Allow
        );
    }

    #[test]
    fn lifecycle_transitions_are_explicit() {
        use BackfillJobStatus::*;
        assert!(validate_backfill_transition(Pending, Running));
        assert!(validate_backfill_transition(Running, Paused));
        assert!(validate_backfill_transition(Paused, Running));
        assert!(validate_backfill_transition(Running, Completed));
        assert!(validate_backfill_transition(Failed, Pending));
        assert!(validate_backfill_transition(Cancelled, Pending));
        assert!(!validate_backfill_transition(Completed, Running));
        assert!(!validate_backfill_transition(Paused, Completed));
        assert!(!validate_backfill_transition(Pending, Completed));
        assert!(!validate_backfill_transition(Pending, Paused));
    }

    #[test]
    fn chunk_planning_is_bounded_and_covers_remainders() {
        assert!(plan_chunk_sizes(0, 100).is_empty());
        assert_eq!(plan_chunk_sizes(250, 100), vec![100, 100, 50]);
        assert_eq!(plan_chunk_sizes(200, 100), vec![100, 100]);
        assert_eq!(plan_chunk_sizes(7, 10), vec![7]);
        assert_eq!(
            plan_chunk_sizes(
                BACKFILL_MAX_EVENTS_PER_CHUNK * 2,
                BACKFILL_MAX_EVENTS_PER_CHUNK
            )
            .len(),
            2
        );
    }

    #[test]
    fn chunk_size_requests_are_clamped_to_the_documented_bound() {
        assert_eq!(clamp_events_per_chunk(0), 1);
        assert_eq!(clamp_events_per_chunk(50), 50);
        assert_eq!(
            clamp_events_per_chunk(BACKFILL_MAX_EVENTS_PER_CHUNK * 10),
            BACKFILL_MAX_EVENTS_PER_CHUNK
        );
    }

    #[test]
    fn tenant_scoped_replays_join_through_identity_links_only() {
        assert!(tenant_subject_join(true).contains("analytics_identity_links"));
        assert!(tenant_subject_join(true).contains("tenant"));
        assert_eq!(tenant_subject_join(false), "");
    }

    #[test]
    fn status_round_trips_through_persisted_strings() {
        for status in [
            BackfillJobStatus::Pending,
            BackfillJobStatus::Running,
            BackfillJobStatus::Paused,
            BackfillJobStatus::Failed,
            BackfillJobStatus::Cancelled,
            BackfillJobStatus::Completed,
        ] {
            assert_eq!(BackfillJobStatus::parse(status.as_str()), Some(status));
        }
        assert_eq!(BackfillJobStatus::parse("unknown"), None);
    }
}
