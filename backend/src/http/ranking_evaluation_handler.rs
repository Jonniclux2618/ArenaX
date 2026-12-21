//! HTTP handlers for offline ranking evaluation and staged activation (#436).
//!
//! All endpoints are admin-only. The scope is registered under
//! `/api/analytics/governance/ranking` by
//! `analytics_governance_handler::configure_routes`.

use crate::{
    api_error::ApiError,
    auth::middleware::ClaimsExt,
    service::ranking_evaluation::{
        ActivationInput, EvaluationCreateInput, PolicyVersionInput, RankingEvaluationService,
        ReviewRequest,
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

pub async fn register_policy_version(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<PolicyVersionInput>,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    Ok(HttpResponse::Created().json(svc.register_policy_version(&body, actor_id).await?))
}

pub async fn approve_policy_version(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<(String, i32)>,
) -> Result<HttpResponse, ApiError> {
    let reviewer = admin_id(&request)?;
    let (policy_key, version) = path.into_inner();
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    svc.approve_policy_version(&policy_key, version, reviewer)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_policy_versions(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.list_policy_versions(&path.into_inner()).await?))
}

pub async fn create_evaluation(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<EvaluationCreateInput>,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    let result = svc.create_evaluation(&body, actor_id).await?;
    let reused = result
        .as_object()
        .and_then(|obj| obj.get("reused"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let status = if reused {
        actix_web::http::StatusCode::OK
    } else {
        actix_web::http::StatusCode::CREATED
    };
    Ok(HttpResponse::build(status).json(result))
}

pub async fn review_evaluation(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<ReviewRequest>,
) -> Result<HttpResponse, ApiError> {
    let reviewer = admin_id(&request)?;
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    svc.review_evaluation(path.into_inner(), reviewer, body.approve)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_evaluations(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(svc.list_evaluations(&path.into_inner()).await?))
}

pub async fn activate_policy(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<ActivationInput>,
) -> Result<HttpResponse, ApiError> {
    let actor_id = admin_id(&request)?;
    let svc = RankingEvaluationService::new(db.get_ref().clone());
    Ok(HttpResponse::Created().json(svc.activate_policy(&body, actor_id).await?))
}
