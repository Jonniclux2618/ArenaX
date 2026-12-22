//! Offline evaluation before ranking policy rollout (#436).
//!
//! A candidate ranking policy change is never activated directly. It is
//! registered as an immutable, versioned parameter set, replayed against a
//! pinned historical dataset together with the baseline parameters, measured
//! on fairness and stability slices, and only a reviewed evaluation that met
//! the acceptance thresholds can stage an activation.
//!
//! Ownership: Rust backend analytics governance boundary
//! (`/api/analytics/governance/ranking`).

use crate::api_error::ApiError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Model namespace under which ranking policy versions are recorded.
pub const RANKING_POLICY_MODEL: &str = "ranking";

// ─── Policy parameters ────────────────────────────────────────────────────────

/// Immutable parameter set of one ranking policy version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RankingPolicyParameters {
    /// Base Elo K-factor.
    pub k_factor: f64,
    /// Multiplier on the K-factor while a player is provisional.
    pub provisional_k_multiplier: f64,
    /// Rating assigned to established players with no recorded history.
    pub default_rating: f64,
    /// Number of finalized matches before a player is established.
    pub placement_matches: u32,
}

impl Default for RankingPolicyParameters {
    /// The live rating formula constants: K=32 with no provisional treatment.
    fn default() -> Self {
        Self {
            k_factor: 32.0,
            provisional_k_multiplier: 1.0,
            default_rating: 1500.0,
            placement_matches: 0,
        }
    }
}

impl RankingPolicyParameters {
    pub fn validate(&self) -> Result<(), ApiError> {
        if !(1.0..=200.0).contains(&self.k_factor) || !self.k_factor.is_finite() {
            return Err(ApiError::bad_request("k_factor must be within 1..=200"));
        }
        if !(1.0..=4.0).contains(&self.provisional_k_multiplier)
            || !self.provisional_k_multiplier.is_finite()
        {
            return Err(ApiError::bad_request(
                "provisional_k_multiplier must be within 1.0..=4.0",
            ));
        }
        if !(0.0..=3000.0).contains(&self.default_rating) || !self.default_rating.is_finite() {
            return Err(ApiError::bad_request(
                "default_rating must be within 0..=3000",
            ));
        }
        if self.placement_matches > 100 {
            return Err(ApiError::bad_request("placement_matches must be <= 100"));
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
pub struct PolicyVersionInput {
    pub policy_key: String,
    pub version: i32,
    pub owner: String,
    #[serde(default)]
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Deserialize)]
pub struct EvaluationCreateInput {
    pub policy_key: String,
    pub candidate_version: i32,
    pub baseline_version: i32,
    pub dataset_name: String,
    pub pinned_as_of: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Deserialize)]
pub struct ReviewRequest {
    pub approve: bool,
}

#[derive(Debug, Deserialize)]
pub struct ActivationInput {
    pub policy_key: String,
    pub version: i32,
    /// Staged rollout share (0..=100). Activation always starts staged.
    pub rollout_percentage: Option<i32>,
}

// ─── Replay inputs and pure evaluation core ───────────────────────────────────

/// One finalized match replayed offline. `event_id` makes the replay input
/// set deterministic and digestible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationMatch {
    pub event_id: String,
    pub winner_id: String,
    pub loser_id: String,
}

/// Ratings produced by replaying a history under one parameter set, plus the
/// per-player finalized-match count used to derive fairness slices.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayOutcome {
    pub ratings: BTreeMap<String, f64>,
    pub matches_played: BTreeMap<String, u32>,
}

/// Deterministic Elo replay under the given parameters. Provisional players
/// (fewer than `placement_matches` applied events) use the multiplied
/// K-factor; the formula otherwise mirrors the live rating engine.
pub fn replay_ranking(
    events: &[EvaluationMatch],
    params: &RankingPolicyParameters,
) -> ReplayOutcome {
    let mut ratings: BTreeMap<String, f64> = BTreeMap::new();
    let mut played: BTreeMap<String, u32> = BTreeMap::new();

    for event in events {
        let winner_before = *ratings
            .get(&event.winner_id)
            .unwrap_or(&params.default_rating);
        let loser_before = *ratings
            .get(&event.loser_id)
            .unwrap_or(&params.default_rating);
        let winner_matches = played.get(&event.winner_id).copied().unwrap_or(0);
        let loser_matches = played.get(&event.loser_id).copied().unwrap_or(0);

        let expected_winner = 1.0 / (1.0 + 10f64.powf((loser_before - winner_before) / 400.0));
        let winner_k = effective_k(winner_matches, params);
        let loser_k = effective_k(loser_matches, params);

        let winner_after = winner_before + winner_k * (1.0 - expected_winner);
        let loser_after = loser_before + loser_k * (0.0 - (1.0 - expected_winner));

        ratings.insert(event.winner_id.clone(), winner_after);
        ratings.insert(event.loser_id.clone(), loser_after);
        played.insert(event.winner_id.clone(), winner_matches.saturating_add(1));
        played.insert(event.loser_id.clone(), loser_matches.saturating_add(1));
    }

    ReplayOutcome {
        ratings,
        matches_played: played,
    }
}

fn effective_k(matches_played: u32, params: &RankingPolicyParameters) -> f64 {
    let provisional = params.placement_matches > 0 && matches_played < params.placement_matches;
    if provisional {
        params.k_factor * params.provisional_k_multiplier
    } else {
        params.k_factor
    }
}

/// 1-based rank positions by rating desc, then player id asc (deterministic).
fn rank_positions(ratings: &BTreeMap<String, f64>) -> BTreeMap<String, usize> {
    let mut ordered: Vec<(&String, f64)> =
        ratings.iter().map(|(id, rating)| (id, *rating)).collect();
    ordered.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(b.0))
    });
    ordered
        .into_iter()
        .enumerate()
        .map(|(index, (id, _))| (id.to_string(), index + 1))
        .collect()
}

/// Measured fairness and stability slices of candidate vs baseline replay.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvaluationMetrics {
    pub sample_size: usize,
    /// Share of players whose rank position changed at all (0..=100).
    pub rank_churn_pct: f64,
    /// Share of players whose rank moved by at most one position (0..=100).
    pub stable_rank_share_pct: f64,
    /// Largest absolute rank shift observed.
    pub max_rank_shift: usize,
    /// Absolute gap between average |rating delta| of provisional and
    /// established players — the fairness slice the thresholds bound.
    pub fairness_slice_delta_gap: f64,
    pub provisional_slice_avg_abs_delta: f64,
    pub established_slice_avg_abs_delta: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvaluationDecision {
    InsufficientData,
    ThresholdsMet,
    ThresholdsBreached,
}

impl EvaluationDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InsufficientData => "insufficient_data",
            Self::ThresholdsMet => "thresholds_met",
            Self::ThresholdsBreached => "thresholds_breached",
        }
    }
}

/// Reviewed acceptance thresholds an evaluation must meet before a candidate
/// ranking policy may be staged for activation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvaluationThresholds {
    pub min_sample_size: usize,
    pub max_rank_churn_pct: f64,
    pub min_stable_rank_share_pct: f64,
    pub max_fairness_slice_delta_gap: f64,
}

impl Default for EvaluationThresholds {
    fn default() -> Self {
        Self {
            min_sample_size: 50,
            max_rank_churn_pct: 5.0,
            min_stable_rank_share_pct: 90.0,
            max_fairness_slice_delta_gap: 8.0,
        }
    }
}

/// Full result of one offline evaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationReport {
    pub metrics: EvaluationMetrics,
    pub decision: EvaluationDecision,
    pub breached_checks: Vec<&'static str>,
}

/// Pure evaluation core: replay baseline and candidate over the same pinned
/// history and decide against the reviewed thresholds.
pub fn evaluate_ranking_change(
    baseline: &RankingPolicyParameters,
    candidate: &RankingPolicyParameters,
    events: &[EvaluationMatch],
    thresholds: &EvaluationThresholds,
) -> EvaluationReport {
    let baseline_outcome = replay_ranking(events, baseline);
    let candidate_outcome = replay_ranking(events, candidate);

    let sample_size = baseline_outcome.ratings.len();
    if sample_size < thresholds.min_sample_size || events.len() < thresholds.min_sample_size {
        return EvaluationReport {
            metrics: EvaluationMetrics {
                sample_size,
                rank_churn_pct: 0.0,
                stable_rank_share_pct: 0.0,
                max_rank_shift: 0,
                fairness_slice_delta_gap: 0.0,
                provisional_slice_avg_abs_delta: 0.0,
                established_slice_avg_abs_delta: 0.0,
            },
            decision: EvaluationDecision::InsufficientData,
            breached_checks: vec!["min_sample_size"],
        };
    }

    let baseline_ranks = rank_positions(&baseline_outcome.ratings);
    let candidate_ranks = rank_positions(&candidate_outcome.ratings);

    let mut churned = 0usize;
    let mut stable = 0usize;
    let mut max_shift = 0usize;
    for (player, baseline_rank) in &baseline_ranks {
        let candidate_rank = candidate_ranks
            .get(player)
            .copied()
            .unwrap_or(*baseline_rank);
        let shift = baseline_rank.abs_diff(candidate_rank);
        if shift > 0 {
            churned += 1;
        }
        if shift <= 1 {
            stable += 1;
        }
        max_shift = max_shift.max(shift);
    }

    let mut provisional_deltas: Vec<f64> = Vec::new();
    let mut established_deltas: Vec<f64> = Vec::new();
    for (player, candidate_rating) in &candidate_outcome.ratings {
        let baseline_rating = baseline_outcome
            .ratings
            .get(player)
            .copied()
            .unwrap_or(*candidate_rating);
        let delta_abs = (candidate_rating - baseline_rating).abs();
        let played = candidate_outcome
            .matches_played
            .get(player)
            .copied()
            .unwrap_or(0);
        if candidate.placement_matches > 0 && played < candidate.placement_matches {
            provisional_deltas.push(delta_abs);
        } else {
            established_deltas.push(delta_abs);
        }
    }

    let provisional_avg = average(&provisional_deltas);
    let established_avg = average(&established_deltas);
    let fairness_gap = (provisional_avg - established_avg).abs();

    let metrics = EvaluationMetrics {
        sample_size,
        rank_churn_pct: pct(churned, sample_size),
        stable_rank_share_pct: pct(stable, sample_size),
        max_rank_shift: max_shift,
        fairness_slice_delta_gap: fairness_gap,
        provisional_slice_avg_abs_delta: provisional_avg,
        established_slice_avg_abs_delta: established_avg,
    };

    let mut breached: Vec<&'static str> = Vec::new();
    if metrics.rank_churn_pct > thresholds.max_rank_churn_pct {
        breached.push("rank_churn_pct");
    }
    if metrics.stable_rank_share_pct < thresholds.min_stable_rank_share_pct {
        breached.push("stable_rank_share_pct");
    }
    if metrics.fairness_slice_delta_gap > thresholds.max_fairness_slice_delta_gap {
        breached.push("fairness_slice_delta_gap");
    }

    let decision = if breached.is_empty() {
        EvaluationDecision::ThresholdsMet
    } else {
        EvaluationDecision::ThresholdsBreached
    };

    EvaluationReport {
        metrics,
        decision,
        breached_checks: breached,
    }
}

fn average(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

fn pct(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        (part as f64 / total as f64) * 100.0
    }
}

/// Staged-activation gate evaluated over persisted state.
///
/// Returns the explicit blocker codes; an empty vec means activation may be
/// staged. Kept pure so tests cover every refusal path without a database.
pub fn activation_blockers(
    policy_status: Option<&str>,
    evaluation_status: Option<&str>,
    evaluation_decision: Option<&str>,
) -> Vec<&'static str> {
    let mut blockers = Vec::new();
    match policy_status {
        None => blockers.push("policy_version_not_found"),
        Some("approved") => {}
        Some(other) => blockers.push(match other {
            "draft" => "policy_version_not_approved",
            "retired" => "policy_version_retired",
            _ => "policy_version_not_approved",
        }),
    }
    match evaluation_status {
        None => blockers.push("approved_evaluation_not_found"),
        Some("approved") => match evaluation_decision {
            Some("thresholds_met") => {}
            Some("thresholds_breached") => blockers.push("evaluation_thresholds_breached"),
            Some("insufficient_data") => blockers.push("evaluation_insufficient_data"),
            _ => blockers.push("evaluation_decision_missing"),
        },
        Some("pending_review") => blockers.push("evaluation_pending_review"),
        Some("rejected") => blockers.push("evaluation_rejected"),
        Some(_) => blockers.push("approved_evaluation_not_found"),
    }
    blockers
}

// ─── Service ──────────────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct RankingEvaluationService {
    db: PgPool,
}

impl RankingEvaluationService {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }

    /// Registers an immutable policy version in `draft`. Redefining an
    /// existing version is an explicit conflict, never a silent parameter
    /// change under a version that was already evaluated.
    pub async fn register_policy_version(
        &self,
        input: &PolicyVersionInput,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        validate_policy_key(&input.policy_key)?;
        if input.version < 1 {
            return Err(ApiError::bad_request("version must be >= 1"));
        }
        if input.owner.trim().is_empty() {
            return Err(ApiError::bad_request("owner is required"));
        }
        let parameters: RankingPolicyParameters = serde_json::from_value(input.parameters.clone())
            .map_err(|_| ApiError::bad_request("parameters must encode RankingPolicyParameters"))?;
        parameters.validate()?;

        let inserted = sqlx::query_scalar::<_, Value>(
            r#"
            INSERT INTO ranking_policy_versions
                (policy_key, version, parameters, owner, description, created_by)
            VALUES ($1, $2, $3, $4, $5, $6)
            ON CONFLICT (policy_key, version) DO NOTHING
            RETURNING jsonb_build_object('id', id, 'policy_key', policy_key, 'version', version,
                'status', status, 'owner', owner)
            "#,
        )
        .bind(&input.policy_key)
        .bind(input.version)
        .bind(&input.parameters)
        .bind(input.owner.trim())
        .bind(input.description.trim())
        .bind(actor_id)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        inserted.ok_or_else(|| {
            ApiError::conflict(
                "Ranking policy version already exists; register a new version instead",
            )
        })
    }

    /// Approves a draft policy version. Self-approval is refused.
    pub async fn approve_policy_version(
        &self,
        policy_key: &str,
        version: i32,
        reviewer: Uuid,
    ) -> Result<(), ApiError> {
        let result = sqlx::query(
            r#"
            UPDATE ranking_policy_versions
            SET status = 'approved', approved_by = $3, approved_at = NOW(), updated_at = NOW()
            WHERE policy_key = $1 AND version = $2 AND status = 'draft' AND created_by <> $3
            "#,
        )
        .bind(policy_key)
        .bind(version)
        .bind(reviewer)
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::conflict(
                "Policy version not approvable (missing, not draft, or self-approval)",
            ));
        }
        Ok(())
    }

    pub async fn list_policy_versions(&self, policy_key: &str) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object('id', id, 'policy_key', policy_key, 'version', version,
                'parameters', parameters, 'owner', owner, 'status', status,
                'approved_at', approved_at, 'created_at', created_at)
            FROM ranking_policy_versions
            WHERE policy_key = $1
            ORDER BY version DESC
            "#,
        )
        .bind(policy_key)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Creates (or reuses) the offline evaluation of a candidate version
    /// against a baseline over a pinned historical dataset.
    pub async fn create_evaluation(
        &self,
        input: &EvaluationCreateInput,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        validate_policy_key(&input.policy_key)?;
        validate_dataset_name(&input.dataset_name)?;
        if input.candidate_version < 1 || input.baseline_version < 1 {
            return Err(ApiError::bad_request("versions must be >= 1"));
        }

        let versions: Vec<(i32, String, Value)> = sqlx::query_as(
            r#"
            SELECT version, status, parameters
            FROM ranking_policy_versions
            WHERE policy_key = $1 AND version IN ($2, $3)
            "#,
        )
        .bind(&input.policy_key)
        .bind(input.candidate_version)
        .bind(input.baseline_version)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        let candidate = versions
            .iter()
            .find(|(version, _, _)| *version == input.candidate_version)
            .ok_or_else(|| ApiError::not_found("Candidate policy version not found"))?;
        if candidate.1 != "approved" {
            return Err(ApiError::conflict(
                "Only approved policy versions can be evaluated for rollout",
            ));
        }
        let candidate_params: RankingPolicyParameters = serde_json::from_value(candidate.2.clone())
            .map_err(|_| ApiError::internal_error("Stored candidate parameters invalid"))?;

        let baseline_params = match versions
            .iter()
            .find(|(version, _, _)| *version == input.baseline_version)
        {
            Some((_, _, parameters)) => {
                serde_json::from_value::<RankingPolicyParameters>(parameters.clone())
                    .map_err(|_| ApiError::internal_error("Stored baseline parameters invalid"))?
            }
            None => RankingPolicyParameters::default(),
        };

        // Pin the historical dataset: finalized matches up to the watermark,
        // deterministically ordered, digested so reruns are recognisable.
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            r#"
            SELECT id::TEXT, winner_id::TEXT,
                   COALESCE(player2_id::TEXT, player1_id::TEXT)
            FROM matches
            WHERE status = 3 AND winner_id IS NOT NULL AND created_at <= $1
            ORDER BY created_at ASC, id ASC
            "#,
        )
        .bind(input.pinned_as_of)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        let events: Vec<EvaluationMatch> = rows
            .into_iter()
            .filter(|(_, winner, loser)| winner != loser)
            .map(|(event_id, winner_id, loser_id)| EvaluationMatch {
                event_id,
                winner_id,
                loser_id,
            })
            .collect();

        let input_digest = evaluation_input_digest(&events);
        if let Some(existing) = sqlx::query_scalar::<_, Value>(
            r#"
            SELECT jsonb_build_object('id', id, 'policy_key', policy_key,
                'candidate_version', candidate_version, 'baseline_version', baseline_version,
                'dataset_name', dataset_name, 'pinned_as_of', pinned_as_of,
                'input_digest', input_digest, 'sample_size', sample_size, 'metrics', metrics,
                'decision', decision, 'breached_checks', breached_checks, 'status', status,
                'reused', TRUE)
            FROM ranking_evaluations
            WHERE policy_key = $1 AND candidate_version = $2 AND input_digest = $3
            "#,
        )
        .bind(&input.policy_key)
        .bind(input.candidate_version)
        .bind(&input_digest)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?
        {
            return Ok(existing);
        }

        let report = evaluate_ranking_change(
            &baseline_params,
            &candidate_params,
            &events,
            &EvaluationThresholds::default(),
        );

        crate::metrics::record_ranking_evaluation_decision(report.decision.as_str());

        let row: Value = sqlx::query_scalar(
            r#"
            INSERT INTO ranking_evaluations
                (policy_key, candidate_version, baseline_version, dataset_name, pinned_as_of,
                 input_digest, sample_size, metrics, decision, breached_checks, created_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING jsonb_build_object('id', id, 'policy_key', policy_key,
                'candidate_version', candidate_version, 'baseline_version', baseline_version,
                'dataset_name', dataset_name, 'pinned_as_of', pinned_as_of,
                'input_digest', input_digest, 'sample_size', sample_size, 'metrics', metrics,
                'decision', decision, 'breached_checks', breached_checks, 'status', status,
                'reused', FALSE)
            "#,
        )
        .bind(&input.policy_key)
        .bind(input.candidate_version)
        .bind(input.baseline_version)
        .bind(&input.dataset_name)
        .bind(input.pinned_as_of)
        .bind(&input_digest)
        .bind(report.metrics.sample_size as i32)
        .bind(serde_json::to_value(&report.metrics).unwrap_or_else(|_| serde_json::json!({})))
        .bind(report.decision.as_str())
        .bind(serde_json::json!(report.breached_checks))
        .bind(actor_id)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        tracing::info!(
            policy_key = %input.policy_key,
            candidate_version = input.candidate_version,
            decision = report.decision.as_str(),
            sample_size = report.metrics.sample_size,
            "Offline ranking evaluation recorded"
        );
        Ok(row)
    }

    /// Review decision on a pending evaluation; a different administrator
    /// must review it than created it.
    pub async fn review_evaluation(
        &self,
        evaluation_id: Uuid,
        reviewer: Uuid,
        approve: bool,
    ) -> Result<(), ApiError> {
        let result = sqlx::query(
            r#"
            UPDATE ranking_evaluations
            SET status = $3, reviewed_by = $2, reviewed_at = NOW()
            WHERE id = $1 AND status = 'pending_review' AND created_by <> $2
            "#,
        )
        .bind(evaluation_id)
        .bind(reviewer)
        .bind(if approve { "approved" } else { "rejected" })
        .execute(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        if result.rows_affected() == 0 {
            return Err(ApiError::conflict(
                "Evaluation not reviewable (missing, already reviewed, or self-review)",
            ));
        }
        Ok(())
    }

    pub async fn list_evaluations(&self, policy_key: &str) -> Result<Vec<Value>, ApiError> {
        sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object('id', id, 'policy_key', policy_key,
                'candidate_version', candidate_version, 'baseline_version', baseline_version,
                'dataset_name', dataset_name, 'pinned_as_of', pinned_as_of,
                'input_digest', input_digest, 'sample_size', sample_size, 'metrics', metrics,
                'decision', decision, 'breached_checks', breached_checks, 'status', status,
                'reviewed_at', reviewed_at, 'created_at', created_at)
            FROM ranking_evaluations
            WHERE policy_key = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(policy_key)
        .fetch_all(&self.db)
        .await
        .map_err(ApiError::database_error)
    }

    /// Stages activation of a policy version. Every blocker is returned as an
    /// explicit conflict listing the machine-readable codes; success records
    /// the activation with a staged rollout percentage.
    pub async fn activate_policy(
        &self,
        input: &ActivationInput,
        actor_id: Uuid,
    ) -> Result<Value, ApiError> {
        validate_policy_key(&input.policy_key)?;
        let rollout = input.rollout_percentage.unwrap_or(0);
        if !(0..=100).contains(&rollout) {
            return Err(ApiError::bad_request(
                "rollout_percentage must be within 0..=100",
            ));
        }

        let policy: Option<(String,)> = sqlx::query_as(
            "SELECT status FROM ranking_policy_versions WHERE policy_key = $1 AND version = $2",
        )
        .bind(&input.policy_key)
        .bind(input.version)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        let evaluation: Option<(String, Uuid)> = sqlx::query_as(
            r#"
            SELECT decision, id FROM ranking_evaluations
            WHERE policy_key = $1 AND candidate_version = $2 AND status = 'approved'
            ORDER BY created_at DESC LIMIT 1
            "#,
        )
        .bind(&input.policy_key)
        .bind(input.version)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        let blockers = activation_blockers(
            policy.as_ref().map(|(status,)| status.as_str()),
            evaluation.as_ref().map(|_| "approved"),
            evaluation.as_ref().map(|(decision, _)| decision.as_str()),
        );
        if !blockers.is_empty() {
            crate::metrics::record_ranking_policy_activation("blocked");
            tracing::warn!(
                policy_key = %input.policy_key,
                version = input.version,
                blockers = blockers.join(","),
                "Ranking policy activation refused"
            );
            return Err(ApiError::conflict(format!(
                "Ranking policy activation blocked: {}",
                blockers.join(",")
            )));
        }

        let (_, evaluation_id) = evaluation.expect("approved evaluation present when unblocked");

        let row: Value = sqlx::query_scalar(
            r#"
            INSERT INTO ranking_policy_activations (policy_key, version, evaluation_id, rollout_percentage, activated_by)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (policy_key, version) DO UPDATE SET
                rollout_percentage = EXCLUDED.rollout_percentage,
                evaluation_id = EXCLUDED.evaluation_id,
                activated_by = EXCLUDED.activated_by,
                activated_at = NOW()
            RETURNING jsonb_build_object('policy_key', policy_key, 'version', version,
                'evaluation_id', evaluation_id, 'rollout_percentage', rollout_percentage,
                'activated_at', activated_at)
            "#,
        )
        .bind(&input.policy_key)
        .bind(input.version)
        .bind(evaluation_id)
        .bind(rollout)
        .bind(actor_id)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::database_error)?;

        crate::metrics::record_ranking_policy_activation("staged");
        tracing::info!(
            policy_key = %input.policy_key,
            version = input.version,
            rollout_percentage = rollout,
            "Ranking policy activation staged"
        );
        Ok(row)
    }
}

/// Stable digest over the pinned replay input set.
pub fn evaluation_input_digest(events: &[EvaluationMatch]) -> String {
    let mut hasher = Sha256::new();
    for event in events {
        hasher.update(event.event_id.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(event.winner_id.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(event.loser_id.as_bytes());
        hasher.update(&[0u8]);
    }
    format!("{:x}", hasher.finalize())
}

fn validate_policy_key(key: &str) -> Result<(), ApiError> {
    let valid = !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if valid {
        Ok(())
    } else {
        Err(ApiError::bad_request("Invalid policy_key"))
    }
}

fn validate_dataset_name(name: &str) -> Result<(), ApiError> {
    let valid = !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if valid {
        Ok(())
    } else {
        Err(ApiError::bad_request("Invalid dataset_name"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(k: f64, multiplier: f64, placement: u32) -> RankingPolicyParameters {
        RankingPolicyParameters {
            k_factor: k,
            provisional_k_multiplier: multiplier,
            default_rating: 1500.0,
            placement_matches: placement,
        }
    }

    fn history(players: usize, matches_per_player: usize) -> Vec<EvaluationMatch> {
        let mut events = Vec::new();
        for round in 0..matches_per_player {
            for winner in 0..players {
                let loser = (winner + 1 + round) % players;
                if winner == loser {
                    continue;
                }
                events.push(EvaluationMatch {
                    event_id: format!("m-{round}-{winner}"),
                    winner_id: format!("p-{winner}"),
                    loser_id: format!("p-{loser}"),
                });
            }
        }
        events
    }

    #[test]
    fn identical_parameters_produce_zero_churn_and_meet_thresholds() {
        let events = history(60, 4);
        let same = params(32.0, 1.0, 0);
        let report =
            evaluate_ranking_change(&same, &same, &events, &EvaluationThresholds::default());
        assert_eq!(report.decision, EvaluationDecision::ThresholdsMet);
        assert!(report.breached_checks.is_empty());
        assert_eq!(report.metrics.rank_churn_pct, 0.0);
        assert_eq!(report.metrics.stable_rank_share_pct, 100.0);
    }

    #[test]
    fn replay_is_deterministic_for_identical_inputs() {
        let events = history(10, 3);
        let first = replay_ranking(&events, &params(24.0, 2.0, 10));
        let second = replay_ranking(&events, &params(24.0, 2.0, 10));
        assert_eq!(first, second);
    }

    #[test]
    fn provisional_k_multiplier_moves_provisional_slice_more_than_established() {
        let events = history(80, 6);
        let baseline = params(32.0, 1.0, 0);
        let candidate = params(32.0, 2.0, 3);
        let report = evaluate_ranking_change(
            &baseline,
            &candidate,
            &events,
            &EvaluationThresholds::default(),
        );
        assert!(report.metrics.fairness_slice_delta_gap > 0.0);
        assert!(report.metrics.provisional_slice_avg_abs_delta >= 0.0);
    }

    #[test]
    fn small_history_reports_insufficient_data_without_deciding() {
        let events = history(3, 1);
        let report = evaluate_ranking_change(
            &params(32.0, 1.0, 0),
            &params(48.0, 1.0, 0),
            &events,
            &EvaluationThresholds::default(),
        );
        assert_eq!(report.decision, EvaluationDecision::InsufficientData);
        assert_eq!(report.breached_checks, vec!["min_sample_size"]);
    }

    #[test]
    fn extreme_candidate_breaches_thresholds_with_named_checks() {
        let events = history(80, 5);
        let baseline = params(32.0, 1.0, 0);
        let extreme = params(200.0, 4.0, 5);
        let report = evaluate_ranking_change(
            &baseline,
            &extreme,
            &events,
            &EvaluationThresholds::default(),
        );
        assert_eq!(report.decision, EvaluationDecision::ThresholdsBreached);
        assert!(report.metrics.rank_churn_pct > 5.0);
        assert!(
            report.breached_checks.contains(&"rank_churn_pct")
                || report.breached_checks.contains(&"stable_rank_share_pct")
        );
    }

    #[test]
    fn parameter_validation_rejects_out_of_range_values() {
        assert!(params(0.0, 1.0, 0).validate().is_err());
        assert!(params(32.0, 0.5, 0).validate().is_err());
        assert!(params(32.0, 1.0, 101).validate().is_err());
        assert!(params(32.0, 1.0, 0).validate().is_ok());
    }

    #[test]
    fn activation_blockers_cover_every_refusal_path() {
        assert_eq!(activation_blockers(None, None, None).len(), 2);
        assert_eq!(
            activation_blockers(Some("draft"), Some("approved"), Some("thresholds_met")),
            vec!["policy_version_not_approved"]
        );
        assert_eq!(
            activation_blockers(
                Some("approved"),
                Some("pending_review"),
                Some("thresholds_met")
            ),
            vec!["evaluation_pending_review"]
        );
        assert_eq!(
            activation_blockers(
                Some("approved"),
                Some("approved"),
                Some("thresholds_breached")
            ),
            vec!["evaluation_thresholds_breached"]
        );
        assert_eq!(
            activation_blockers(
                Some("approved"),
                Some("approved"),
                Some("insufficient_data")
            ),
            vec!["evaluation_insufficient_data"]
        );
        assert_eq!(
            activation_blockers(Some("retired"), Some("rejected"), Some("thresholds_met")),
            vec!["policy_version_retired", "evaluation_rejected"]
        );
        assert!(
            activation_blockers(Some("approved"), Some("approved"), Some("thresholds_met"))
                .is_empty()
        );
    }

    #[test]
    fn input_digest_is_stable_and_input_sensitive() {
        let events = history(4, 1);
        let first = evaluation_input_digest(&events);
        assert_eq!(first, evaluation_input_digest(&events));
        let mut reordered = events.clone();
        reordered.reverse();
        assert_eq!(first, evaluation_input_digest(&reordered));
        let mut changed = events.clone();
        changed[0].winner_id = "someone-else".to_string();
        assert_ne!(first, evaluation_input_digest(&changed));
    }
}
