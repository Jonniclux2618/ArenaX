use std::sync::Arc;

use actix_web::{web, HttpRequest, HttpResponse};
use uuid::Uuid;

use crate::api_error::ApiError;
use crate::auth::middleware::ClaimsExt;
use crate::models::{
    CreateTournamentTemplateRequest, CreateTournamentTemplateVersionRequest,
    PublishTournamentTemplateRequest,
};
use crate::service::tournament_operations_service::TournamentOperationsService;

fn require_organizer(req: &HttpRequest) -> Result<(Uuid, bool), ApiError> {
    let claims = req
        .claims()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
    let user_id = req
        .user_id()
        .ok_or_else(|| ApiError::unauthorized("Authentication required"))?;
    let is_admin = claims.roles.contains(&"admin".to_string());
    let is_organizer = claims.roles.contains(&"organizer".to_string());
    if !is_admin && !is_organizer {
        return Err(ApiError::forbidden("Admin or organizer access required"));
    }
    Ok((user_id, is_admin))
}

pub async fn create_template(
    svc: web::Data<Arc<TournamentOperationsService>>,
    req: HttpRequest,
    body: web::Json<CreateTournamentTemplateRequest>,
) -> Result<HttpResponse, ApiError> {
    let (owner_id, _) = require_organizer(&req)?;
    let version = svc.create_template(owner_id, body.into_inner()).await?;
    Ok(HttpResponse::Created().json(version))
}

pub async fn create_template_version(
    svc: web::Data<Arc<TournamentOperationsService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<CreateTournamentTemplateVersionRequest>,
) -> Result<HttpResponse, ApiError> {
    let (actor_id, is_admin) = require_organizer(&req)?;
    let version = svc
        .create_template_version(actor_id, is_admin, path.into_inner(), body.into_inner())
        .await?;
    Ok(HttpResponse::Created().json(version))
}

pub async fn publish_template(
    svc: web::Data<Arc<TournamentOperationsService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<PublishTournamentTemplateRequest>,
) -> Result<HttpResponse, ApiError> {
    let (actor_id, is_admin) = require_organizer(&req)?;
    let publication = svc
        .publish_template(actor_id, is_admin, path.into_inner(), body.into_inner())
        .await?;
    Ok(HttpResponse::Created().json(publication))
}

pub async fn list_template_versions(
    svc: web::Data<Arc<TournamentOperationsService>>,
    req: HttpRequest,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let (actor_id, is_admin) = require_organizer(&req)?;
    let versions = svc
        .list_template_versions(actor_id, is_admin, path.into_inner())
        .await?;
    Ok(HttpResponse::Ok().json(versions))
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/tournaments")
            .route("/templates", web::post().to(create_template))
            .route(
                "/templates/{id}/versions",
                web::post().to(create_template_version),
            )
            .route(
                "/templates/{id}/versions",
                web::get().to(list_template_versions),
            )
            .route("/templates/{id}/publish", web::post().to(publish_template)),
    );
}
