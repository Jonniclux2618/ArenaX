use crate::api_error::ApiError;
use crate::auth::middleware::ClaimsExt;
use crate::db::DbPool;
use crate::middleware::security::validate_uuid;
use crate::middleware::tenant_context::{with_tenant_scope, TenantContext};
use crate::models::{
    CreateTournamentRequest, JoinTournamentRequest, PaginatedResponse, TournamentParticipant,
    TournamentStatus,
};
use crate::models::tournament::{
    TournamentChangePreview, TournamentChangePreviewRequest,
};
use crate::service::tournament_service::TournamentService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use std::sync::Arc;
use tracing::info;
use uuid::Uuid;

use crate::models::operational_control::OperationalControlKey;
use crate::service::operational_controls::OperationalControlService;

/// Standard IRS reporting threshold ($600.00, in the smallest currency unit)
/// used as the default when a tax report request doesn't specify one.
const DEFAULT_TAX_REPORTING_THRESHOLD: i64 = 60_000;

// ─── Query params ─────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct ListTournamentsQuery {
    pub status: Option<String>,
    pub game: Option<String>,
    /// 1-indexed page number (default: 1).
    pub page: Option<i32>,
    /// Rows per page, clamped to 1–100 (default: 20).
    pub limit: Option<i32>,
}

#[derive(Deserialize)]
pub struct TournamentStatisticsQuery {
    pub include_participants: Option<bool>,
    pub include_matches: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct TaxReportQuery {
    pub year: i32,
    /// Currency code winnings are aggregated in, e.g. "NGN" (default: "NGN").
    pub currency: Option<String>,
    /// Minimum total winnings (smallest currency unit) that flags a payee as
    /// needing a 1099. Defaults to the standard $600.00 threshold.
    pub threshold: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct MonthlyRevenueQuery {
    pub currency: Option<String>,
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
}

// ─── Handlers: operator bracket seeding (issue #444) ─────────────────────────

/// Body of `PUT /api/tournaments/{id}/seeding`. Field names are camelCase on
/// the wire (`playerId`, `seed`) to match the frontend API client, which sends
/// `{ seeding: [{ playerId, seed }] }`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSeedingRequest {
    pub seeding: Vec<SeedingEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedingEntry {
    pub player_id: String,
    pub seed: u32,
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

/// Return `ApiError::Forbidden` unless the caller has the `admin` role.
fn require_admin(req: &HttpRequest) -> Result<(), ApiError> {
    let claims = req
        .claims()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
    if !claims.roles.contains(&"admin".to_string()) {
        return Err(ApiError::forbidden("Admin access required"));
    }
    Ok(())
}

/// Return `ApiError::Forbidden` unless the caller may administer tournament
/// brackets — the same principal set that may create tournaments (issue #444).
/// Enforced here rather than in the shared middleware role matrix because the
/// route carries a path parameter the prefix-matching policy cannot express,
/// and because every other tournament mutation keeps its role check beside the
/// handler it protects.
fn require_organizer_or_admin(req: &HttpRequest) -> Result<(), ApiError> {
    let claims = req
        .claims()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
    let privileged = claims.roles.iter().any(|role| {
        role.eq_ignore_ascii_case("admin")
            || role.eq_ignore_ascii_case("super_admin")
            || role.eq_ignore_ascii_case("organizer")
    });
    if !privileged {
        return Err(ApiError::forbidden(
            "Only admins or organizers may change bracket seeding",
        ));
    }
    Ok(())
}

// ─── Handlers ─────────────────────────────────────────────────────────────────

/// POST /api/tournaments
///
/// Create a tournament.  Requires `admin` or `organizer` role.
pub async fn create_tournament(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    body: web::Json<CreateTournamentRequest>,
) -> Result<HttpResponse, ApiError> {
    let claims = req
        .claims()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;

    let is_privileged = claims.roles.contains(&"admin".to_string())
        || claims.roles.contains(&"organizer".to_string());
    if !is_privileged {
        return Err(ApiError::forbidden(
            "Only admins or organizers may create tournaments",
        ));
    }

    let creator_id = req
        .user_id()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;

    info!(creator_id = %creator_id, name = %body.name, "Creating tournament");

    let tournament = svc.create_tournament(creator_id, body.into_inner()).await?;

    Ok(HttpResponse::Created().json(tournament))
}

/// GET /api/tournaments
///
/// List tournaments with optional `status` and `game` filters.
/// Accepts `?page=1&limit=20` (max 100).
pub async fn list_tournaments(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    query: web::Query<ListTournamentsQuery>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id(); // optional — guests can browse

    let page = query.page.unwrap_or(1).max(1);
    let limit = query.limit.unwrap_or(20).max(1).min(100);

    let status_filter = query
        .status
        .as_deref()
        .map(|s| match s {
            "draft" => Ok(TournamentStatus::Draft),
            "upcoming" => Ok(TournamentStatus::Upcoming),
            "registration_open" => Ok(TournamentStatus::RegistrationOpen),
            "registration_closed" => Ok(TournamentStatus::RegistrationClosed),
            "in_progress" => Ok(TournamentStatus::InProgress),
            "completed" => Ok(TournamentStatus::Completed),
            "cancelled" => Ok(TournamentStatus::Cancelled),
            other => Err(ApiError::bad_request(format!(
                "Unknown tournament status: {}",
                other
            ))),
        })
        .transpose()?;

    let list = svc
        .get_tournaments(user_id, page, limit, status_filter, query.game.clone())
        .await?;

    // Re-wrap in the shared PaginatedResponse envelope so the response shape
    // is consistent with every other list endpoint in the API.
    Ok(HttpResponse::Ok().json(PaginatedResponse {
        data: list.tournaments,
        total: list.total,
        page: list.page as i64,
        limit: list.per_page as i64,
    }))
}

/// GET /api/tournaments/{id}
///
/// Get tournament details with bracket.
pub async fn get_tournament(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let tournament_id = path.into_inner();
    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let user_id = req.user_id();
    let tournament = svc.get_tournament(tournament_id, user_id).await?;

    Ok(HttpResponse::Ok().json(tournament))
}

/// GET /api/tournaments/{id}/participants
///
/// Row-level-security-scoped (#1108): runs on a connection with
/// `app.tournament_id` set to this route's `{id}`, so even a bug in the
/// query below couldn't leak another tournament's participants — the
/// database itself won't return rows outside this tenant.
pub async fn get_tournament_participants(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let tournament_id = path.into_inner();
    let ctx = req
        .extensions()
        .get::<TenantContext>()
        .cloned()
        .unwrap_or_default();

    let participants = with_tenant_scope(pool.get_ref(), &ctx, move |mut conn| async move {
        sqlx::query_as::<_, TournamentParticipant>(
            "SELECT * FROM tournament_participants WHERE tournament_id = $1 ORDER BY registered_at",
        )
        .bind(tournament_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(ApiError::DatabaseError)
    })
    .await?;

    Ok(HttpResponse::Ok().json(participants))
}

/// POST /api/tournaments/{id}/register
///
/// Register the authenticated user in the tournament, deducting the entry fee
/// from their wallet.
pub async fn register_for_tournament(
    svc: web::Data<Arc<TournamentService>>,
    controls: web::Data<OperationalControlService>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<JoinTournamentRequest>,
) -> Result<HttpResponse, ApiError> {
    controls
        .assert_not_blocked(OperationalControlKey::TournamentRegistration)
        .await?;
    let tournament_id = path.into_inner();
    let user_id = req
        .user_id()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;

    info!(
        user_id = %user_id,
        tournament_id = %tournament_id,
        payment_method = %body.payment_method,
        "Tournament registration request"
    );

    let participant = svc
        .join_tournament(user_id, tournament_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Created().json(participant))
}

/// POST /api/tournaments/{id}/start
///
/// Start the tournament and generate the initial bracket.  Admin only.
pub async fn start_tournament(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();

    info!(tournament_id = %tournament_id, "Admin starting tournament");

    svc.update_tournament_status(tournament_id, TournamentStatus::InProgress)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "message": "Tournament started and bracket generated",
        "tournament_id": tournament_id,
    })))
}

/// PUT /api/tournaments/{id}/seeding — operator bracket seeding (#444).
///
/// Applies an admin/organizer-arranged seed order for a tournament that has
/// not started yet. The UI reaches this through a drag-free keyboard flow; the
/// handler deliberately knows nothing about the interaction model so the same
/// authorization, validation and audit apply to any client.
///
/// Responses:
/// - 200 `{ data: { message, tournamentId, seeding } }` on success — the echo
///   of the applied order makes the persisted state observable to the caller;
/// - 400 when the plan does not cover the roster exactly (message names the
///   offending participant/seed) or a player id is malformed;
/// - 401/403 for missing or insufficient roles;
/// - 404 when the tournament or a plan participant is unknown;
/// - 409 when the bracket is already locked because the tournament started.
pub async fn save_seeding(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<SaveSeedingRequest>,
) -> Result<HttpResponse, ApiError> {
    require_organizer_or_admin(&req)?;

    let tournament_id = path.into_inner();
    let actor = req
        .claims()
        .map(|claims| claims.sub)
        .unwrap_or_else(|| "unknown".to_string());

    let entries: Vec<crate::services::tournament_seeding::OperatorSeedEntry> = body
        .seeding
        .iter()
        .map(|entry| crate::services::tournament_seeding::OperatorSeedEntry {
            participant_id: entry.player_id.clone(),
            seed: entry.seed,
        })
        .collect();

    let applied = svc
        .save_seeding(tournament_id, &actor, entries)
        .await?;

    info!(tournament_id = %tournament_id, operator = %actor, "Bracket seeding saved");

    let seeding: Vec<serde_json::Value> = applied
        .into_iter()
        .map(|(participant_id, seed)| {
            serde_json::json!({ "playerId": participant_id, "seed": seed })
        })
        .collect();

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "data": {
            "message": "Bracket seeding saved",
            "tournamentId": tournament_id.to_string(),
            "seeding": seeding,
        }
    })))
}

/// POST /api/tournaments/{id}/advance
///
/// Advance the tournament bracket to the next round.  Admin only.
pub async fn advance_bracket(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();

    info!(tournament_id = %tournament_id, "Advancing tournament bracket");

    svc.advance_bracket(tournament_id).await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "message": "Bracket advanced to next round",
        "tournament_id": tournament_id,
    })))
}

/// POST /api/tournaments/{id}/generate-bracket
///
/// Enqueue bracket generation in the background so large tournaments do not
/// block the HTTP request while the worker builds the bracket.
pub async fn generate_bracket_job(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();
    let job = svc.enqueue_generate_bracket_job(tournament_id).await?;

    info!(tournament_id = %tournament_id, job_id = %job.id, "Bracket generation queued");

    Ok(HttpResponse::Accepted().json(serde_json::json!({
        "job_id": job.id,
        "status": "pending"
    })))
}

/// GET /api/jobs/{job_id}
pub async fn get_job_status(
    svc: web::Data<Arc<TournamentService>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let job = svc.get_job_status(path.into_inner()).await?;
    Ok(HttpResponse::Ok().json(job))
}

/// POST /api/tournaments/{id}/distribute-prizes
///
/// Enqueue on-chain prize distribution for a completed tournament.  Admin only.
pub async fn distribute_prizes(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();
    let job = svc.enqueue_prize_distribution_job(tournament_id).await?;

    info!(tournament_id = %tournament_id, job_id = %job.id, "Prize distribution queued");

    Ok(HttpResponse::Accepted().json(serde_json::json!({
        "job_id": job.id,
        "status": "pending"
    })))
}

/// DELETE /api/tournaments/{id}
///
/// Cancel the tournament and issue refunds to all registered participants.
/// Admin only.
pub async fn cancel_tournament(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();

    info!(tournament_id = %tournament_id, "Admin cancelling tournament");

    let tournament = svc.cancel_tournament(tournament_id).await?;

    Ok(HttpResponse::Ok().json(tournament))
}

/// GET /api/tournaments/{id}/statistics
pub async fn get_tournament_statistics(
    svc: web::Data<Arc<TournamentService>>,
    path: web::Path<Uuid>,
    _query: web::Query<TournamentStatisticsQuery>,
) -> Result<HttpResponse, ApiError> {
    let tournament_id = path.into_inner();

    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let stats = svc.get_tournament_statistics(tournament_id).await?;

    Ok(HttpResponse::Ok().json(stats))
}

// ─── Financial reporting ────────────────────────────────────────────────────

/// GET /api/tournaments/{id}/prize-pool
///
/// Total prize pool for the tournament and how much has been awarded/paid.
/// Admin only.
pub async fn get_tournament_prize_pool(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();
    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let summary = svc.get_tournament_prize_pool_summary(tournament_id).await?;

    Ok(HttpResponse::Ok().json(summary))
}

/// GET /api/tournaments/{id}/revenue
///
/// Entry-fee revenue breakdown for the tournament. Admin only.
pub async fn get_tournament_revenue(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();
    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let breakdown = svc.get_tournament_revenue_breakdown(tournament_id).await?;

    Ok(HttpResponse::Ok().json(breakdown))
}

/// GET /api/tournaments/{id}/prize-distribution
///
/// Per-winner prize distribution tracking (paid/pending/failed). Admin only.
pub async fn get_tournament_prize_distribution(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();
    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let entries = svc.get_prize_distribution_tracking(tournament_id).await?;

    Ok(HttpResponse::Ok().json(entries))
}

/// GET /api/tournaments/{id}/financial-report
///
/// Combined financial report: prize pool summary, revenue breakdown, and
/// prize distribution tracking in one response. Admin only.
pub async fn get_tournament_financial_report(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let tournament_id = path.into_inner();
    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let report = svc.get_tournament_financial_report(tournament_id).await?;

    Ok(HttpResponse::Ok().json(report))
}

/// GET /api/tournaments/reports/tax
///
/// Aggregated tournament winnings per payee for a tax year, flagged for 1099
/// reporting once they cross the threshold. Admin only.
pub async fn get_tax_report(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    query: web::Query<TaxReportQuery>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let currency = query.currency.clone().unwrap_or_else(|| "NGN".to_string());
    let threshold = query.threshold.unwrap_or(DEFAULT_TAX_REPORTING_THRESHOLD);

    info!(tax_year = query.year, currency = %currency, "Generating tax report");

    let report = svc.get_tax_report(query.year, &currency, threshold).await?;

    Ok(HttpResponse::Ok().json(report))
}

/// GET /api/tournaments/reports/monthly-revenue
///
/// Month-by-month entry-fee revenue and prize payouts over a date range
/// (defaults to the last 12 months). Admin only.
pub async fn get_monthly_revenue_report(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    query: web::Query<MonthlyRevenueQuery>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;

    let currency = query.currency.clone().unwrap_or_else(|| "NGN".to_string());
    let end_date = query.end_date.unwrap_or_else(Utc::now);
    let start_date = query.start_date.unwrap_or_else(|| end_date - Duration::days(365));

    let report = svc
        .get_monthly_revenue_report(&currency, start_date, end_date)
        .await?;

    Ok(HttpResponse::Ok().json(report))
}

// ─── Change preview ───────────────────────────────────────────────────────────

/// POST /api/tournaments/{id}/preview-changes
///
/// Dry-run diff between the published tournament snapshot and a proposed edit.
/// Returns a before/after diff for schedule, rules, and capacity changes, flags
/// whether registered players are affected, and signals that explicit
/// confirmation is required when registered players would be affected.
///
/// Requires `admin` or `organizer` role. Performs no mutation.
pub async fn preview_tournament_changes(
    svc: web::Data<Arc<TournamentService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<TournamentChangePreviewRequest>,
) -> Result<HttpResponse, ApiError> {
    let claims = req
        .claims()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;

    let is_privileged = claims.roles.contains(&"admin".to_string())
        || claims.roles.contains(&"organizer".to_string());
    if !is_privileged {
        return Err(ApiError::forbidden(
            "Only admins or organizers may preview tournament changes",
        ));
    }

    let tournament_id = path.into_inner();
    validate_uuid(&tournament_id.to_string())
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    let actor_id = req
        .user_id()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;

    info!(
        actor_id = %actor_id,
        tournament_id = %tournament_id,
        "Organizer previewing tournament changes"
    );

    let preview = svc
        .preview_tournament_changes(tournament_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(preview))
}

// ─── Route configuration ──────────────────────────────────────────────────────

/// Configure all tournament routes under `/tournaments`.
///
/// Call via `.configure(crate::http::tournament_handler::configure_routes)`
/// inside the existing `/api` scope.
pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/tournaments")
            .route("", web::post().to(create_tournament))
            .route("", web::get().to(list_tournaments))
            // Cross-tournament report routes registered ahead of `/{id}` so
            // "reports" is never captured as a tournament id.
            .route("/reports/tax", web::get().to(get_tax_report))
            .route("/reports/monthly-revenue", web::get().to(get_monthly_revenue_report))
            .route("/{id}", web::get().to(get_tournament))
            .route("/{id}", web::delete().to(cancel_tournament))
            .route("/{id}/participants", web::get().to(get_tournament_participants))
            .route("/{id}/register", web::post().to(register_for_tournament))
            .route("/{id}/seeding", web::put().to(save_seeding))
            .route("/{id}/start", web::post().to(start_tournament))
            .route("/{id}/advance", web::post().to(advance_bracket))
            .route("/{id}/generate-bracket", web::post().to(generate_bracket_job))
            .route("/{id}/distribute-prizes", web::post().to(distribute_prizes))
            .route("/{id}/statistics", web::get().to(get_tournament_statistics))
            .route("/{id}/prize-pool", web::get().to(get_tournament_prize_pool))
            .route("/{id}/revenue", web::get().to(get_tournament_revenue))
            .route("/{id}/prize-distribution", web::get().to(get_tournament_prize_distribution))
            .route("/{id}/financial-report", web::get().to(get_tournament_financial_report))
            .route("/{id}/preview-changes", web::post().to(preview_tournament_changes)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[actix_web::test]
    async fn test_get_tournament_statistics() {
        // Placeholder — real test requires a running DB.
        assert!(true);
    }
}
