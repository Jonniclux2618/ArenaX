//! HTTP handlers for cross-service read projection contracts (#438).
//!
//! All management endpoints are admin-only. The scope is registered under
//! `/api/analytics/governance/projections` by
//! `analytics_governance_handler::configure_routes`.

use crate::{
    api_error::ApiError,
    auth::middleware::ClaimsExt,
    service::analytics_projection_contracts::{
        AnalyticsProjectionContractService, ObservedProjection, ProjectionContractInput,
    },
};
use actix_web::{web, HttpRequest, HttpResponse};
use serde::Deserialize;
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

pub async fn upsert_contract(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<ProjectionContractInput>,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = AnalyticsProjectionContractService::new(db.get_ref().clone());
    svc.upsert_contract(&body, actor_id).await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn approve_contract(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    let reviewer = admin_id(&request)?;
    let svc = AnalyticsProjectionContractService::new(db.get_ref().clone());
    svc.approve_contract(&path.into_inner(), reviewer).await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_contracts(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsProjectionContractService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.list_contracts().await?))
}

pub async fn get_contract(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsProjectionContractService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.get_contract(&path.into_inner()).await?))
}

pub async fn evaluate_contract(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
    body: web::Json<ObservedProjection>,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = AnalyticsProjectionContractService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(
        svc.evaluate_contract(&path.into_inner(), &body, actor_id, chrono::Utc::now())
            .await?,
    ))
}

pub async fn list_conformance_checks(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = AnalyticsProjectionContractService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.list_conformance_checks(&path.into_inner()).await?))
}
