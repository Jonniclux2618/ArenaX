//! HTTP API for game-studio integration key provisioning, rotation,
//! revocation, and audit.
//!
//! All management routes are operator-only (`admin` / `super_admin`) in
//! addition to the shared authorization policy. Responses return key material
//! only in registration, provisioning, and rotation responses; list and audit
//! responses contain metadata only.

use crate::auth::middleware::ClaimsExt;
use crate::service::studio_key_service::{
    Actor, ProvisionKeyRequest, RegisterStudioRequest, RevokeKeyRequest, RotateKeyRequest,
    StudioAuditEvent, StudioKeyError, StudioKeyService, StudioKeySummary,
};
use actix_web::{http::StatusCode, web, HttpRequest, HttpResponse, ResponseError};
use serde::{de::DeserializeOwned, Serialize};
use std::fmt;
use std::sync::Arc;
use uuid::Uuid;

/// Thin HTTP wrapper translating typed service errors into stable JSON bodies.
#[derive(Debug)]
pub struct StudioApiError(pub StudioKeyError);

impl fmt::Display for StudioApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for StudioApiError {}

impl From<StudioKeyError> for StudioApiError {
    fn from(error: StudioKeyError) -> Self {
        Self(error)
    }
}

impl ResponseError for StudioApiError {
    fn status_code(&self) -> StatusCode {
        StatusCode::from_u16(self.0.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
    }

    fn error_response(&self) -> HttpResponse {
        HttpResponse::build(self.status_code()).json(self.0.to_json())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StudioKeysResponse {
    studio_id: Uuid,
    keys: Vec<StudioKeySummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StudioAuditResponse {
    studio_id: Uuid,
    events: Vec<StudioAuditEvent>,
}

fn parse_body<T: DeserializeOwned>(body: &web::Bytes) -> Result<T, StudioApiError> {
    if body.is_empty() {
        return Err(StudioKeyError::MalformedRequest {
            message: "request body is empty".to_string(),
        }
        .into());
    }
    serde_json::from_slice(body).map_err(|error| {
        StudioKeyError::MalformedRequest {
            message: format!("malformed JSON body: {error}"),
        }
        .into()
    })
}

fn parse_uuid(field: &'static str, raw: &str) -> Result<Uuid, StudioApiError> {
    Uuid::parse_str(raw.trim()).map_err(|_| {
        StudioKeyError::Validation {
            field,
            message: "must be a valid UUID".to_string(),
        }
        .into()
    })
}

fn operator_actor(req: &HttpRequest) -> Result<Actor, StudioApiError> {
    let claims = req.claims().ok_or_else(|| StudioKeyError::Unauthorized {
        message: "authentication required".to_string(),
    })?;
    let user_id = Uuid::parse_str(&claims.sub).map_err(|_| StudioKeyError::Unauthorized {
        message: "invalid actor identity in token".to_string(),
    })?;
    let is_operator = claims
        .roles
        .iter()
        .any(|role| role.eq_ignore_ascii_case("admin") || role.eq_ignore_ascii_case("super_admin"));
    if !is_operator {
        return Err(StudioKeyError::Forbidden {
            message: "operator role required".to_string(),
        }
        .into());
    }
    Ok(Actor::operator(user_id))
}

fn idempotency_key(req: &HttpRequest) -> Result<String, StudioApiError> {
    match req.headers().get("Idempotency-Key") {
        Some(value) => value.to_str().map(str::to_string).map_err(|_| {
            StudioKeyError::Validation {
                field: "Idempotency-Key",
                message: "must be a valid ASCII header value".to_string(),
            }
            .into()
        }),
        None => Err(StudioKeyError::Validation {
            field: "Idempotency-Key",
            message: "header is required for registration".to_string(),
        }
        .into()),
    }
}

async fn register_studio(
    req: HttpRequest,
    service: web::Data<Arc<StudioKeyService>>,
    body: web::Bytes,
) -> Result<HttpResponse, StudioApiError> {
    let actor = operator_actor(&req)?;
    let idempotency_key = idempotency_key(&req)?;
    let request: RegisterStudioRequest = parse_body(&body)?;
    let response = service.register_studio(actor, request, &idempotency_key)?;
    Ok(HttpResponse::build(StatusCode::CREATED).json(response))
}

async fn provision_key(
    req: HttpRequest,
    service: web::Data<Arc<StudioKeyService>>,
    path: web::Path<String>,
    body: web::Bytes,
) -> Result<HttpResponse, StudioApiError> {
    let actor = operator_actor(&req)?;
    let studio_id = parse_uuid("studioId", &path)?;
    let request: ProvisionKeyRequest = parse_body(&body)?;
    let response = service.provision_key(actor, studio_id, request)?;
    Ok(HttpResponse::build(StatusCode::CREATED).json(response))
}

async fn list_keys(
    req: HttpRequest,
    service: web::Data<Arc<StudioKeyService>>,
    path: web::Path<String>,
) -> Result<HttpResponse, StudioApiError> {
    let actor = operator_actor(&req)?;
    let studio_id = parse_uuid("studioId", &path)?;
    let keys = service.list_keys(actor, studio_id)?;
    Ok(HttpResponse::Ok().json(StudioKeysResponse { studio_id, keys }))
}

async fn rotate_key(
    req: HttpRequest,
    service: web::Data<Arc<StudioKeyService>>,
    path: web::Path<(String, String)>,
    body: web::Bytes,
) -> Result<HttpResponse, StudioApiError> {
    let actor = operator_actor(&req)?;
    let (studio_raw, key_raw) = path.into_inner();
    let studio_id = parse_uuid("studioId", &studio_raw)?;
    let key_id = parse_uuid("keyId", &key_raw)?;
    let request: RotateKeyRequest = parse_body(&body)?;
    let response = service.rotate_key(actor, studio_id, key_id, request)?;
    Ok(HttpResponse::Ok().json(response))
}

async fn revoke_key(
    req: HttpRequest,
    service: web::Data<Arc<StudioKeyService>>,
    path: web::Path<(String, String)>,
    body: web::Bytes,
) -> Result<HttpResponse, StudioApiError> {
    let actor = operator_actor(&req)?;
    let (studio_raw, key_raw) = path.into_inner();
    let studio_id = parse_uuid("studioId", &studio_raw)?;
    let key_id = parse_uuid("keyId", &key_raw)?;
    let request: RevokeKeyRequest = parse_body(&body)?;
    let response = service.revoke_key(actor, studio_id, key_id, request)?;
    Ok(HttpResponse::Ok().json(response))
}

async fn list_audit_events(
    req: HttpRequest,
    service: web::Data<Arc<StudioKeyService>>,
    path: web::Path<String>,
) -> Result<HttpResponse, StudioApiError> {
    let actor = operator_actor(&req)?;
    let studio_id = parse_uuid("studioId", &path)?;
    let events = service.list_audit_events(actor, studio_id)?;
    Ok(HttpResponse::Ok().json(StudioAuditResponse { studio_id, events }))
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/v1/studios")
            .route("/register", web::post().to(register_studio))
            .route("/{studio_id}/keys", web::post().to(provision_key))
            .route("/{studio_id}/keys", web::get().to(list_keys))
            .route(
                "/{studio_id}/keys/{key_id}/rotate",
                web::post().to(rotate_key),
            )
            .route(
                "/{studio_id}/keys/{key_id}/revoke",
                web::post().to(revoke_key),
            )
            .route("/{studio_id}/audit", web::get().to(list_audit_events)),
    );
}
