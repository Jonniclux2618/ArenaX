//! HTTP handlers for identity-resolution collision detection (#439).
//!
//! Admin-only collision reports are registered under
//! `/api/analytics/governance/identity-collisions`. The subject-owned
//! link/unlink paths forward to the existing analytics handler.

use crate::{
    api_error::ApiError, auth::middleware::ClaimsExt,
    service::identity_resolution::IdentityResolutionService,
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

/// Computes and persists one aggregate collision report.
/// Returns counts, rates, and status only — no raw identifiers.
pub async fn compute_collision_report(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = IdentityResolutionService::new(db.get_ref().clone());
    Ok(HttpResponse::Created().json(svc.compute_collision_report(actor_id).await?))
}

/// Lists recent aggregate collision reports (counts and statuses only).
pub async fn list_collision_reports(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = IdentityResolutionService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.list_collision_reports().await?))
}

/// Quarantine summary: aggregate counts by collision reason, no identifiers.
pub async fn quarantine_summary(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = IdentityResolutionService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.quarantine_summary().await?))
}
