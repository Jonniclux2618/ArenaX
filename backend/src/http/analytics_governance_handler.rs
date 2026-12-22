use crate::{
    api_error::ApiError,
    auth::middleware::ClaimsExt,
    service::analytics_governance::{
        AnalyticsGovernanceService, DatasetContractInput, QualityEventInput, QualityThresholdInput,
        RetentionExceptionInput,
    },
    service::analytics_retention_tiers::{
        AnalyticsRetentionTierService, RetentionTierInput, TieredPurgeRequest,
    },
    service::analytics_synthetic_data::{
        AnalyticsSyntheticDataService, SyntheticDatasetInput,
    },
};
use actix_web::{web, HttpRequest, HttpResponse};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct AccessGrantRequest {
    pub dataset_name: String,
    pub user_id: Uuid,
    pub review_days: i32,
}

#[derive(Debug, Deserialize)]
pub struct AccessRevokeRequest {
    pub dataset_name: String,
    pub user_id: Uuid,
}

#[derive(Debug, Deserialize)]
pub struct RetentionPurgeRequest {
    pub dataset_name: String,
    pub dry_run: bool,
    pub batch_limit: i64,
}

#[derive(Debug, Deserialize)]
pub struct ReviewExceptionRequest {
    pub approve: bool,
}

#[derive(Debug, Deserialize)]
pub struct SyntheticGenerateRequest {
    pub dataset_name: String,
    pub seed: i64,
    pub record_count: i32,
}

#[derive(Debug, Deserialize)]
pub struct PurgeProofQuery {
    pub dataset_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SyntheticRunQuery {
    pub dataset_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct QualitySummaryQuery {
    pub dataset_name: String,
    pub event_type: String,
}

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

fn actor_id(request: &HttpRequest) -> Result<Uuid, ApiError> {
    request
        .user_id()
        .ok_or_else(|| ApiError::unauthorized("User not authenticated"))
}

pub async fn put_contract(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<DatasetContractInput>,
) -> Result<HttpResponse, ApiError> {
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    service.put_contract(&body, admin_id(&request)?).await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_contracts(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(service.list_contracts().await?))
}

pub async fn grant_access(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<AccessGrantRequest>,
) -> Result<HttpResponse, ApiError> {
    let id = admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    let grant_id = service
        .grant_access(&body.dataset_name, body.user_id, id, body.review_days)
        .await?;
    Ok(HttpResponse::Created().json(serde_json::json!({ "grant_id": grant_id })))
}

pub async fn revoke_access(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<AccessRevokeRequest>,
) -> Result<HttpResponse, ApiError> {
    let id = admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    service
        .revoke_access(&body.dataset_name, body.user_id, id)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_access(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(service.list_access_grants().await?))
}

pub async fn put_threshold(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<QualityThresholdInput>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    service.put_threshold(&body).await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn publish_event(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<QualityEventInput>,
) -> Result<HttpResponse, ApiError> {
    let claims = request
        .claims()
        .ok_or_else(|| ApiError::unauthorized("User not authenticated"))?;
    let user_id = actor_id(&request)?;
    let is_admin = claims
        .roles
        .iter()
        .any(|role| role == "admin" || role == "super_admin");
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    let result = service.publish_event(&body, user_id, is_admin).await?;
    let status = match result.status.as_str() {
        "healthy" => actix_web::http::StatusCode::ACCEPTED,
        "degraded" => actix_web::http::StatusCode::ACCEPTED,
        _ => actix_web::http::StatusCode::UNPROCESSABLE_ENTITY,
    };
    Ok(HttpResponse::build(status).json(result))
}

pub async fn quality_summary(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<QualitySummaryQuery>,
) -> Result<HttpResponse, ApiError> {
    let claims = request
        .claims()
        .ok_or_else(|| ApiError::unauthorized("User not authenticated"))?;
    let user_id = actor_id(&request)?;
    let is_admin = claims
        .roles
        .iter()
        .any(|role| role == "admin" || role == "super_admin");
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(
        service
            .quality_summary(&query.dataset_name, &query.event_type, user_id, is_admin)
            .await?,
    ))
}

pub async fn run_purge(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<RetentionPurgeRequest>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(
        service
            .run_retention_purge(&body.dataset_name, body.dry_run, body.batch_limit)
            .await?,
    ))
}

pub async fn create_retention_exception(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<RetentionExceptionInput>,
) -> Result<HttpResponse, ApiError> {
    let id = admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    let exception_id = service.create_retention_exception(&body, id).await?;
    Ok(HttpResponse::Created().json(serde_json::json!({ "exception_id": exception_id })))
}

pub async fn review_retention_exception(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    exception_id: web::Path<Uuid>,
    body: web::Json<ReviewExceptionRequest>,
) -> Result<HttpResponse, ApiError> {
    let id = admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    service
        .review_retention_exception(exception_id.into_inner(), id, body.approve)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_retention_runs(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsGovernanceService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(service.list_retention_runs().await?))
}

// #440 governed synthetic datasets for analytics development
pub async fn put_synthetic_dataset(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<SyntheticDatasetInput>,
) -> Result<HttpResponse, ApiError> {
    let service = AnalyticsSyntheticDataService::new(db.get_ref().clone());
    service
        .register_dataset(&body, admin_id(&request)?)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_synthetic_datasets(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsSyntheticDataService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(service.list_datasets().await?))
}

pub async fn generate_synthetic_dataset(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<SyntheticGenerateRequest>,
) -> Result<HttpResponse, ApiError> {
    let service = AnalyticsSyntheticDataService::new(db.get_ref().clone());
    let result = service
        .generate(
            &body.dataset_name,
            body.seed,
            body.record_count,
            admin_id(&request)?,
        )
        .await?;
    let status = if result.reused {
        actix_web::http::StatusCode::OK
    } else {
        actix_web::http::StatusCode::CREATED
    };
    Ok(HttpResponse::build(status).json(result))
}

pub async fn list_synthetic_runs(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<SyntheticRunQuery>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsSyntheticDataService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(
        service
            .list_runs(query.dataset_name.as_deref())
            .await?,
    ))
}

pub async fn purge_synthetic_dataset(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsSyntheticDataService::new(db.get_ref().clone());
    let deleted = service.purge_dataset(&path.into_inner()).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({ "deleted_records": deleted })))
}

// #441 retention tiers for raw, derived, and aggregate data
pub async fn put_retention_tier(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<RetentionTierInput>,
) -> Result<HttpResponse, ApiError> {
    let service = AnalyticsRetentionTierService::new(db.get_ref().clone());
    service
        .upsert_tier_policy(&body, admin_id(&request)?)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}

pub async fn list_retention_tiers(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsRetentionTierService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(service.list_tier_policies().await?))
}

pub async fn run_tiered_purge(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<TieredPurgeRequest>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsRetentionTierService::new(db.get_ref().clone());
    let results = service
        .run_tiered_purge(&body.dataset_name, body.dry_run, body.batch_limit)
        .await?;
    let any_incomplete = results.iter().any(|result| result.status == "incomplete");
    let status = if any_incomplete {
        actix_web::http::StatusCode::CONFLICT
    } else {
        actix_web::http::StatusCode::OK
    };
    Ok(HttpResponse::build(status).json(results))
}

pub async fn list_purge_proofs(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<PurgeProofQuery>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let service = AnalyticsRetentionTierService::new(db.get_ref().clone());
    Ok(HttpResponse::Ok().json(
        service
            .list_purge_proofs(query.dataset_name.as_deref())
            .await?,
    ))
}

#[derive(Debug, Deserialize)]
pub struct ScorecardQuery {
    pub entity_name: String,
}
#[derive(Debug, Deserialize)]
pub struct ScorecardComputeRequest {
    pub entity_name: String,
}
#[derive(Debug, Deserialize)]
pub struct MetricLineageQuery {
    pub metric_name: String,
}
#[derive(Debug, Deserialize)]
pub struct FeatureListQuery {
    pub model_name: String,
}
#[derive(Debug, Deserialize)]
pub struct EventTimeEvaluateQuery {
    pub dataset_name: String,
    pub event_at: chrono::DateTime<chrono::Utc>,
}

pub async fn put_event_time_policy(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<crate::service::analytics_data_governance::EventTimePolicyInput>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    svc.upsert_event_time_policy(&body, admin_id(&request)?)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}
pub async fn list_event_time_policies(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.list_event_time_policies().await?))
}
pub async fn get_event_time_policy(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    path: web::Path<String>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.get_event_time_policy(&path.into_inner()).await?))
}
pub async fn evaluate_event_time(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<EventTimeEvaluateQuery>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(
        svc.evaluate_event_time(&query.dataset_name, query.event_at, chrono::Utc::now())
            .await?,
    ))
}
pub async fn upsert_scorecard_threshold(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<crate::service::analytics_data_governance::ScorecardThresholdInput>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    svc.upsert_scorecard_threshold(&body, admin_id(&request)?)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}
pub async fn list_scorecard_thresholds(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.list_scorecard_thresholds().await?))
}
pub async fn compute_scorecard(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<ScorecardComputeRequest>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(
        svc.compute_scorecard(&body.entity_name, admin_id(&request)?)
            .await?,
    ))
}
pub async fn list_scorecards(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<ScorecardQuery>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.list_scorecards(&query.entity_name).await?))
}
pub async fn upsert_metric_lineage(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<crate::service::analytics_data_governance::MetricLineageInput>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    svc.upsert_metric_lineage(&body, admin_id(&request)?)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}
pub async fn list_metric_lineage(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.list_metric_lineage().await?))
}
pub async fn get_metric_lineage(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<MetricLineageQuery>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.get_metric_lineage(&query.metric_name).await?))
}
pub async fn create_feature_definition(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<crate::service::analytics_data_governance::FeatureDefinitionInput>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Created().json(
        svc.create_feature_definition(&body, admin_id(&request)?)
            .await?,
    ))
}
pub async fn approve_feature_definition(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    id: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    svc.approve_feature_definition(id.into_inner(), admin_id(&request)?)
        .await?;
    Ok(HttpResponse::NoContent().finish())
}
pub async fn list_feature_definitions(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    query: web::Query<FeatureListQuery>,
) -> Result<HttpResponse, ApiError> {
    admin_id(&request)?;
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.list_feature_definitions(&query.model_name).await?))
}
pub async fn compute_feature(
    db: web::Data<sqlx::PgPool>,
    request: HttpRequest,
    body: web::Json<crate::service::analytics_data_governance::FeatureComputeInput>,
) -> Result<HttpResponse, ApiError> {
    let svc = crate::service::analytics_data_governance::AnalyticsDataGovernanceService::new(
        db.get_ref().clone(),
    );
    Ok(HttpResponse::Ok().json(svc.compute_feature(&body, admin_id(&request)?).await?))
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/analytics/governance")
            .route("/datasets", web::get().to(list_contracts))
            .route("/datasets", web::put().to(put_contract))
            .route("/access", web::get().to(list_access))
            .route("/access/grant", web::post().to(grant_access))
            .route("/access/revoke", web::post().to(revoke_access))
            .route("/thresholds", web::put().to(put_threshold))
            .route("/events", web::post().to(publish_event))
            .route("/events/summary", web::get().to(quality_summary))
            .route("/retention/purge", web::post().to(run_purge))
            .route("/retention/runs", web::get().to(list_retention_runs))
            .route(
                "/retention/exceptions",
                web::post().to(create_retention_exception),
            )
            .route(
                "/retention/exceptions/{exception_id}/review",
                web::post().to(review_retention_exception),
            )
            // #432 event-time / late-arrival
            .route(
                "/event-time-policies",
                web::get().to(list_event_time_policies),
            )
            .route("/event-time-policies", web::put().to(put_event_time_policy))
            .route(
                "/event-time-policies/evaluate",
                web::get().to(evaluate_event_time),
            )
            .route(
                "/event-time-policies/{dataset_name}",
                web::get().to(get_event_time_policy),
            )
            // #433 quality scorecards
            .route(
                "/scorecards/thresholds",
                web::get().to(list_scorecard_thresholds),
            )
            .route(
                "/scorecards/thresholds",
                web::put().to(upsert_scorecard_threshold),
            )
            .route("/scorecards/compute", web::post().to(compute_scorecard))
            .route("/scorecards", web::get().to(list_scorecards))
            // #434 metric lineage
            .route("/lineage", web::get().to(list_metric_lineage))
            .route("/lineage", web::put().to(upsert_metric_lineage))
            .route("/lineage/metric", web::get().to(get_metric_lineage))
            // #435 versioned feature computation
            .route(
                "/features/definitions",
                web::get().to(list_feature_definitions),
            )
            .route(
                "/features/definitions",
                web::post().to(create_feature_definition),
            )
            .route(
                "/features/definitions/{id}/approve",
                web::post().to(approve_feature_definition),
            )
            .route("/features/compute", web::post().to(compute_feature))
            // #440 governed synthetic datasets for analytics development
            .route(
                "/synthetic/datasets",
                web::get().to(list_synthetic_datasets),
            )
            .route(
                "/synthetic/datasets",
                web::put().to(put_synthetic_dataset),
            )
            .route(
                "/synthetic/generate",
                web::post().to(generate_synthetic_dataset),
            )
            .route("/synthetic/runs", web::get().to(list_synthetic_runs))
            .route(
                "/synthetic/datasets/{dataset_name}",
                web::delete().to(purge_synthetic_dataset),
            )
            // #441 retention tiers with automated purge proofs
            .route("/retention/tiers", web::get().to(list_retention_tiers))
            .route("/retention/tiers", web::put().to(put_retention_tier))
            .route(
                "/retention/tiers/purge",
                web::post().to(run_tiered_purge),
            )
            .route(
                "/retention/proofs",
                web::get().to(list_purge_proofs),
            )
            // #436 offline ranking evaluation and staged activation
            .route(
                "/ranking/policy-versions",
                web::post().to(crate::http::ranking_evaluation_handler::register_policy_version),
            )
            .route(
                "/ranking/policy-versions/{policy_key}",
                web::get().to(crate::http::ranking_evaluation_handler::list_policy_versions),
            )
            .route(
                "/ranking/policy-versions/{policy_key}/{version}/approve",
                web::post().to(crate::http::ranking_evaluation_handler::approve_policy_version),
            )
            .route(
                "/ranking/evaluations",
                web::post().to(crate::http::ranking_evaluation_handler::create_evaluation),
            )
            .route(
                "/ranking/evaluations/{policy_key}",
                web::get().to(crate::http::ranking_evaluation_handler::list_evaluations),
            )
            .route(
                "/ranking/evaluations/{id}/review",
                web::post().to(crate::http::ranking_evaluation_handler::review_evaluation),
            )
            .route(
                "/ranking/activations",
                web::post().to(crate::http::ranking_evaluation_handler::activate_policy),
            )
            // #437 safe backfill scheduler
            .route(
                "/backfill/jobs",
                web::post().to(crate::http::analytics_backfill_handler::register_job),
            )
            .route(
                "/backfill/jobs",
                web::get().to(crate::http::analytics_backfill_handler::list_jobs),
            )
            .route(
                "/backfill/jobs/{job_key}",
                web::get().to(crate::http::analytics_backfill_handler::get_job),
            )
            .route(
                "/backfill/jobs/{job_key}/estimate",
                web::get().to(crate::http::analytics_backfill_handler::estimate_job),
            )
            .route(
                "/backfill/jobs/{job_key}/transition",
                web::post().to(crate::http::analytics_backfill_handler::transition_job),
            )
            .route(
                "/backfill/scheduler/run",
                web::post().to(crate::http::analytics_backfill_handler::run_scheduler_tick),
            )
            // #438 cross-service read projection contracts
            .route(
                "/projections",
                web::put().to(crate::http::analytics_projection_handler::upsert_contract),
            )
            .route(
                "/projections",
                web::get().to(crate::http::analytics_projection_handler::list_contracts),
            )
            .route(
                "/projections/{projection_name}",
                web::get().to(crate::http::analytics_projection_handler::get_contract),
            )
            .route(
                "/projections/{projection_name}/approve",
                web::post().to(crate::http::analytics_projection_handler::approve_contract),
            )
            .route(
                "/projections/{projection_name}/evaluate",
                web::post().to(crate::http::analytics_projection_handler::evaluate_contract),
            )
            .route(
                "/projections/{projection_name}/conformance",
                web::get().to(crate::http::analytics_projection_handler::list_conformance_checks),
            )
            // #439 identity-resolution collision detection
            .route(
                "/identity-collisions",
                web::post().to(crate::http::identity_resolution_handler::compute_collision_report),
            )
            .route(
                "/identity-collisions",
                web::get().to(crate::http::identity_resolution_handler::list_collision_reports),
            )
            .route(
                "/identity-collisions/quarantine",
                web::get().to(crate::http::identity_resolution_handler::quarantine_summary),
            ),
    );
}
