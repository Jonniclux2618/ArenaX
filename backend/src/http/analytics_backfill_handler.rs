//! HTTP handlers for the safe backfill scheduler (#437).
//!
//! All management endpoints are admin-only. The scope is registered under
//! `/api/analytics/governance/backfill` by
//! `analytics_governance_handler::configure_routes`.

use crate::{
    api_error::ApiError,
    auth::middleware::ClaimsExt,
    service::analytics_backfill_scheduler::{
        AnalyticsBackfillSchedulerService, BackfillJobInput, BackfillJobStatus, SchedulerRunRequest,
    },
};
use actix_web::{web, HttpRequest, HttpResponse};
use uuid::Uuid;

fn admin_id(request: &HttpRequest) -> Result<Uuid, ApiError> {
    let claims = request
        .claims()
        .ok_or_else(|| ApiError::unauthorized("User not authenticated"))?;
    if !claims
        .roles
        .iter()
        .any(|role| role == "admin" || role == "super_admin")
    {
        return Err(ApiError::forbidden("Admin access required"));
    }
    Uuid::parse_str(&claims.sub).map_err(|_| ApiError::unauthorized("Invalid user ID"))
}

pub async fn register_job(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<BackfillJobInput>,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = AnalyticsBackfillSchedulerService::new(db.get_ref().clone());
    Ok(HttpResponse::Created().json(svc.register_job(&body, actor_id).await?))
}

pub async fn list_jobs(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsBackfillSchedulerService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.list_jobs(None).await?))
}

pub async fn get_job(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsBackfillSchedulerService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.get_job(&path.into_inner()).await?))
}

pub async fn estimate_job(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsBackfillSchedulerService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.estimate_job(&path.into_inner()).await?))
}

#[derive(serde::Deserialize)]
pub struct TransitionRequest {
    pub action: String,
}

pub async fn transition_job(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
    body: web::Json<TransitionRequest>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let to = match body.action.as_str() {
        "pause" => BackfillJobStatus::Paused,
        "resume" => BackfillJobStatus::Running,
        "cancel" => BackfillJobStatus::Cancelled,
        "reset" => BackfillJobStatus::Pending,
        _ => {
            return Err(ApiError::bad_request(
                "action must be one of: pause, resume, cancel, reset",
            ))
        }
    };
    let svc = AnalyticsBackfillSchedulerService::new(db.get_ref().clone());
    svc.transition_job(&path.into_inner(), to).await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn run_scheduler_tick(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<SchedulerRunRequest>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsBackfillSchedulerService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.run_scheduler_tick(body.max_jobs.unwrap_or(5)).await?))
}
