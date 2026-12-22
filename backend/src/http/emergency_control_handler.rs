use actix_web::{web, HttpRequest, HttpResponse};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    api_error::ApiError,
    auth::middleware::ClaimsExt,
    models::operational_control::{OperationalControlKey, SetOperationalControlRequest},
    service::operational_controls::OperationalControlService,
};

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    pub limit: Option<i64>,
}

fn require_admin(req: &HttpRequest) -> Result<Uuid, ApiError> {
    let claims = req
        .claims()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
    let is_admin = claims
        .roles
        .iter()
        .any(|r| r == "admin" || r == "super_admin");
    if !is_admin {
        return Err(ApiError::forbidden("Admin access required"));
    }
    req.user_id()
        .ok_or_else(|| ApiError::unauthorized("Invalid user identity"))
}

fn parse_key(path: &str) -> Result<OperationalControlKey, ApiError> {
    OperationalControlKey::parse(path).ok_or_else(|| {
        ApiError::bad_request(
            "Unknown control key. Allowed: match_creation, payments, tournament_registration",
        )
    })
}

pub async fn list_controls(
    svc: web::Data<OperationalControlService>,
    req: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;
    let controls = svc.list().await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({ "data": controls })))
}

pub async fn get_control(
    svc: web::Data<OperationalControlService>,
    req: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;
    let key = parse_key(&path.into_inner())?;
    let control = svc.get_status(key).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({ "data": control })))
}

pub async fn set_control(
    svc: web::Data<OperationalControlService>,
    req: HttpRequest,
    path: web::Path<String>,
    body: web::Json<SetOperationalControlRequest>,
) -> Result<HttpResponse, ApiError> {
    let actor = require_admin(&req)?;
    let key = parse_key(&path.into_inner())?;
    let control = svc.set(key, actor, body.into_inner()).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({
        "data": control,
        "message": "Operational control updated"
    })))
}

pub async fn get_control_audit(
    svc: web::Data<OperationalControlService>,
    req: HttpRequest,
    path: web::Path<String>,
    query: web::Query<AuditQuery>,
) -> Result<HttpResponse, ApiError> {
    require_admin(&req)?;
    let key = parse_key(&path.into_inner())?;
    let audit = svc.list_audit(key, query.limit.unwrap_or(50)).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({ "data": audit })))
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/admin/controls")
            .route("", web::get().to(list_controls))
            .route("/{key}", web::get().to(get_control))
            .route("/{key}", web::put().to(set_control))
            .route("/{key}/audit", web::get().to(get_control_audit)),
    );
}
