use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use std::sync::Arc;
use uuid::Uuid;

use crate::AppState;

/// Authoritative owner: this module owns ranked-season lifecycle state.
/// Lifecycle: Draft -> Enrollment -> Active -> Finalized (terminal).
/// Finalized seasons and their rating snapshots are immutable.

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SeasonStatus {
    Draft,
    Enrollment,
    Active,
    Finalized,
}

impl SeasonStatus {
    fn as_str(&self) -> &'static str {
        match self {
            SeasonStatus::Draft => "draft",
            SeasonStatus::Enrollment => "enrollment",
            SeasonStatus::Active => "active",
            SeasonStatus::Finalized => "finalized",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "draft" => Some(SeasonStatus::Draft),
            "enrollment" => Some(SeasonStatus::Enrollment),
            "active" => Some(SeasonStatus::Active),
            "finalized" => Some(SeasonStatus::Finalized),
            _ => None,
        }
    }
}

#[derive(Debug, FromRow, Serialize)]
pub struct RankedSeason {
    pub id: Uuid,
    pub name: String,
    pub status: String,
    pub enrollment_opens_at: DateTime<Utc>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub result_cutoff_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, FromRow, Serialize)]
pub struct SeasonEnrollment {
    pub season_id: Uuid,
    pub user_id: Uuid,
    pub enrolled_at: DateTime<Utc>,
}

#[derive(Debug, FromRow, Serialize)]
pub struct SeasonRatingSnapshot {
    pub season_id: Uuid,
    pub user_id: Uuid,
    pub rating: i32,
    pub captured_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct CreateSeasonRequest {
    pub name: String,
    pub enrollment_opens_at: DateTime<Utc>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub result_cutoff_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct ApiError {
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

fn error_response(status: StatusCode, code: &'static str, message: impl Into<String>) -> Response {
    (status, Json(ApiError::new(code, message))).into_response()
}

fn validate_window(req: &CreateSeasonRequest) -> Result<(), ApiError> {
    if req.name.trim().is_empty() {
        return Err(ApiError::new("invalid_name", "season name must not be empty"));
    }
    if req.enrollment_opens_at >= req.starts_at {
        return Err(ApiError::new(
            "invalid_window",
            "enrollment_opens_at must be before starts_at",
        ));
    }
    if req.starts_at >= req.ends_at {
        return Err(ApiError::new("invalid_window", "starts_at must be before ends_at"));
    }
    if req.ends_at > req.result_cutoff_at {
        return Err(ApiError::new(
            "invalid_window",
            "result_cutoff_at must be at or after ends_at",
        ));
    }
    Ok(())
}

/// Create a ranked season in Draft status. Operator-only.
pub async fn create_season(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateSeasonRequest>,
) -> Response {
    if let Err(err) = validate_window(&req) {
        return error_response(StatusCode::BAD_REQUEST, err.code, err.message);
    }

    let result = sqlx::query_as::<_, RankedSeason>(
        r#"INSERT INTO ranked_seasons
            (id, name, status, enrollment_opens_at, starts_at, ends_at, result_cutoff_at, created_at, updated_at)
           VALUES ($1, $2, 'draft', $3, $4, $5, $6, NOW(), NOW())
           RETURNING *"#,
    )
    .bind(Uuid::new_v4())
    .bind(req.name.trim())
    .bind(req.enrollment_opens_at)
    .bind(req.starts_at)
    .bind(req.ends_at)
    .bind(req.result_cutoff_at)
    .fetch_one(&state.db)
    .await;

    match result {
        Ok(season) => (StatusCode::CREATED, Json(season)).into_response(),
        Err(e) => {
            tracing::error!(error = %e, "failed to create ranked season");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to create season")
        }
    }
}

/// Transition a season to Enrollment. Idempotent: re-requesting from Enrollment is a no-op.
pub async fn open_enrollment(
    State(state): State<Arc<AppState>>,
    Path(season_id): Path<Uuid>,
) -> Response {
    let current = match sqlx::query_as::<_, RankedSeason>(
        "SELECT * FROM ranked_seasons WHERE id = $1",
    )
    .bind(season_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(s)) => s,
        Ok(None) => return error_response(StatusCode::NOT_FOUND, "season_not_found", "season does not exist"),
        Err(e) => {
            tracing::error!(error = %e, "failed to load season");
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to load season");
        }
    };

    match SeasonStatus::parse(&current.status) {
        Some(SeasonStatus::Enrollment) => return (StatusCode::OK, Json(current)).into_response(),
        Some(SeasonStatus::Draft) => {}
        _ => {
            return error_response(
                StatusCode::CONFLICT,
                "invalid_transition",
                format!("cannot open enrollment from status '{}'", current.status),
            )
        }
    }

    let updated = sqlx::query_as::<_, RankedSeason>(
        "UPDATE ranked_seasons SET status = 'enrollment', updated_at = NOW() WHERE id = $1 AND status = 'draft' RETURNING *",
    )
    .bind(season_id)
    .fetch_optional(&state.db)
    .await;

    match updated {
        Ok(Some(season)) => {
            tracing::info!(season_id = %season.id, "ranked season enrollment opened");
            (StatusCode::OK, Json(season)).into_response()
        }
        Ok(None) => error_response(StatusCode::CONFLICT, "stale_state", "season state changed concurrently"),
        Err(e) => {
            tracing::error!(error = %e, "failed to open enrollment");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to open enrollment")
        }
    }
}

/// Enroll the authenticated user. Idempotent per (season, user).
pub async fn enroll(
    State(state): State<Arc<AppState>>,
    Path(season_id): Path<Uuid>,
    user_id: Uuid,
) -> Response {
    let season = match sqlx::query_as::<_, RankedSeason>(
        "SELECT * FROM ranked_seasons WHERE id = $1",
    )
    .bind(season_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(s)) => s,
        Ok(None) => return error_response(StatusCode::NOT_FOUND, "season_not_found", "season does not exist"),
        Err(e) => {
            tracing::error!(error = %e, "failed to load season");
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to load season");
        }
    };

    if SeasonStatus::parse(&season.status) != Some(SeasonStatus::Enrollment) {
        return error_response(
            StatusCode::CONFLICT,
            "enrollment_closed",
            format!("enrollment is not open (status '{}')", season.status),
        );
    }

    let now = Utc::now();
    if now < season.enrollment_opens_at || now >= season.starts_at {
        return error_response(
            StatusCode::CONFLICT,
            "outside_enrollment_window",
            "current time is outside the enrollment window",
        );
    }

    let result = sqlx::query_as::<_, SeasonEnrollment>(
        r#"INSERT INTO season_enrollments (season_id, user_id, enrolled_at)
           VALUES ($1, $2, NOW())
           ON CONFLICT (season_id, user_id) DO UPDATE SET user_id = EXCLUDED.user_id
           RETURNING *"#,
    )
    .bind(season_id)
    .bind(user_id)
    .fetch_one(&state.db)
    .await;

    match result {
        Ok(enrollment) => {
            tracing::info!(season_id = %season_id, user_id = %user_id, "user enrolled in ranked season");
            (StatusCode::OK, Json(enrollment)).into_response()
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to enroll user");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to enroll")
        }
    }
}

/// Idempotent rollover: finalize an ended season, snapshot ratings, and open the next.
/// Finalized ratings are never mutated; snapshots are insert-once.
pub async fn rollover(
    State(state): State<Arc<AppState>>,
    Path(season_id): Path<Uuid>,
) -> Response {
    let season = match sqlx::query_as::<_, RankedSeason>(
        "SELECT * FROM ranked_seasons WHERE id = $1",
    )
    .bind(season_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(Some(s)) => s,
        Ok(None) => return error_response(StatusCode::NOT_FOUND, "season_not_found", "season does not exist"),
        Err(e) => {
            tracing::error!(error = %e, "failed to load season");
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to load season");
        }
    };

    // Idempotent: already finalized returns current state.
    if SeasonStatus::parse(&season.status) == Some(SeasonStatus::Finalized) {
        return (StatusCode::OK, Json(season)).into_response();
    }

    if SeasonStatus::parse(&season.status) != Some(SeasonStatus::Active) {
        return error_response(
            StatusCode::CONFLICT,
            "invalid_transition",
            format!("cannot roll over season in status '{}'", season.status),
        );
    }

    let now = Utc::now();
    if now < season.result_cutoff_at {
        return error_response(
            StatusCode::CONFLICT,
            "result_cutoff_not_reached",
            "result cutoff has not been reached; rollover is not yet allowed",
        );
    }

    let mut tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            tracing::error!(error = %e, "failed to begin rollover transaction");
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to begin rollover");
        }
    };

    // Snapshot ratings once; ON CONFLICT preserves immutability of prior snapshots.
    if let Err(e) = sqlx::query(
        r#"INSERT INTO season_rating_snapshots (season_id, user_id, rating, captured_at)
           SELECT $1, user_id, rating, NOW() FROM player_ratings
           ON CONFLICT (season_id, user_id) DO NOTHING"#,
    )
    .bind(season_id)
    .execute(&mut *tx)
    .await
    {
        tracing::error!(error = %e, "failed to snapshot ratings");
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to snapshot ratings");
    }

    let finalized = match sqlx::query_as::<_, RankedSeason>(
        "UPDATE ranked_seasons SET status = 'finalized', updated_at = NOW() WHERE id = $1 AND status = 'active' RETURNING *",
    )
    .bind(season_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(Some(s)) => s,
        Ok(None) => {
            let _ = tx.rollback().await;
            return error_response(StatusCode::CONFLICT, "stale_state", "season state changed concurrently");
        }
        Err(e) => {
            tracing::error!(error = %e, "failed to finalize season");
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to finalize season");
        }
    };

    if let Err(e) = tx.commit().await {
        tracing::error!(error = %e, "failed to commit rollover");
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to commit rollover");
    }

    tracing::info!(season_id = %finalized.id, "ranked season finalized and ratings snapshotted");
    (StatusCode::OK, Json(finalized)).into_response()
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/ranked-seasons", post(create_season))
        .route("/ranked-seasons/:id/enrollment/open", post(open_enrollment))
        .route("/ranked-seasons/:id/enroll", post(enroll))
        .route("/ranked-seasons/:id/rollover", post(rollover))
        .route("/ranked-seasons/:id", get(get_season))
}

pub async fn get_season(
    State(state): State<Arc<AppState>>,
    Path(season_id): Path<Uuid>,
) -> Response {
    match sqlx::query_as::<_, RankedSeason>("SELECT * FROM ranked_seasons WHERE id = $1")
        .bind(season_id)
        .fetch_optional(&state.db)
        .await
    {
        Ok(Some(season)) => (StatusCode::OK, Json(season)).into_response(),
        Ok(None) => error_response(StatusCode::NOT_FOUND, "season_not_found", "season does not exist"),
        Err(e) => {
            tracing::error!(error = %e, "failed to load season");
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", "failed to load season")
        }
    }
}
