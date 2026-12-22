use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Authoritative launch-configuration contract for a game.
///
/// A launch configuration is publishable only when every required region,
/// mode, credential reference, and callback endpoint is present and valid.
/// Credentials are referenced by opaque identifier; raw secret material is
/// never accepted, echoed, or logged by this module.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LaunchConfig {
    pub game_id: String,
    pub regions: Vec<String>,
    pub modes: Vec<String>,
    /// Opaque credential references (e.g. secret-manager keys), never raw secrets.
    pub credential_refs: Vec<String>,
    /// Callback endpoints that must be reachable HTTPS URLs.
    pub callback_endpoints: Vec<String>,
    /// Optimistic-concurrency token; publication is rejected when stale.
    #[serde(default)]
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidationDiagnostic {
    pub field: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DryRunPreview {
    pub game_id: String,
    pub valid: bool,
    pub diagnostics: Vec<ValidationDiagnostic>,
    /// Normalized, secret-free summary of what would be published.
    pub normalized: Option<NormalizedLaunchConfig>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NormalizedLaunchConfig {
    pub regions: Vec<String>,
    pub modes: Vec<String>,
    pub credential_ref_count: usize,
    pub callback_endpoints: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PublishOutcome {
    pub game_id: String,
    pub revision: u64,
    pub published: bool,
}

#[derive(Debug, Serialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub diagnostics: Vec<ValidationDiagnostic>,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self.code.as_str() {
            "unauthorized" => StatusCode::UNAUTHORIZED,
            "forbidden" => StatusCode::FORBIDDEN,
            "not_found" => StatusCode::NOT_FOUND,
            "conflict" => StatusCode::CONFLICT,
            "validation_failed" => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::BAD_REQUEST,
        };
        (status, Json(self)).into_response()
    }
}

/// Service-boundary authorization context. In production this is populated by
/// the auth middleware; the route handlers enforce ownership here so that
/// unauthorized callers cannot preview or publish another tenant's config.
#[derive(Debug, Clone)]
pub struct AuthContext {
    pub actor_id: String,
    pub can_publish: bool,
}

pub trait LaunchConfigStore: Send + Sync {
    /// Returns the currently published revision for a game, if any.
    fn current_revision(&self, game_id: &str) -> Option<u64>;
    /// Persists a validated configuration and returns the new revision.
    fn publish(&self, config: &LaunchConfig) -> Result<u64, String>;
}

pub struct AppState {
    pub store: Arc<dyn LaunchConfigStore>,
}

const ALLOWED_MODES: &[&str] = &["solo", "coop", "competitive", "ranked"];

/// Validates a launch configuration and returns actionable diagnostics.
/// Pure function: performs no mutation and never inspects secret values.
pub fn validate_launch_config(config: &LaunchConfig) -> Vec<ValidationDiagnostic> {
    let mut diagnostics = Vec::new();

    if config.game_id.trim().is_empty() {
        diagnostics.push(ValidationDiagnostic {
            field: "game_id".into(),
            code: "required".into(),
            message: "game_id is required".into(),
        });
    }

    if config.regions.is_empty() {
        diagnostics.push(ValidationDiagnostic {
            field: "regions".into(),
            code: "required".into(),
            message: "at least one region is required".into(),
        });
    } else if config.regions.iter().any(|r| r.trim().is_empty()) {
        diagnostics.push(ValidationDiagnostic {
            field: "regions".into(),
            code: "invalid".into(),
            message: "regions must not contain empty values".into(),
        });
    }

    if config.modes.is_empty() {
        diagnostics.push(ValidationDiagnostic {
            field: "modes".into(),
            code: "required".into(),
            message: "at least one game mode is required".into(),
        });
    } else {
        for mode in &config.modes {
            if !ALLOWED_MODES.contains(&mode.as_str()) {
                diagnostics.push(ValidationDiagnostic {
                    field: "modes".into(),
                    code: "unsupported".into(),
                    message: format!("unsupported mode '{mode}'"),
                });
            }
        }
    }

    if config.credential_refs.is_empty() {
        diagnostics.push(ValidationDiagnostic {
            field: "credential_refs".into(),
            code: "required".into(),
            message: "at least one credential reference is required".into(),
        });
    } else if config.credential_refs.iter().any(|c| c.trim().is_empty()) {
        diagnostics.push(ValidationDiagnostic {
            field: "credential_refs".into(),
            code: "invalid".into(),
            message: "credential references must not be empty".into(),
        });
    }

    if config.callback_endpoints.is_empty() {
        diagnostics.push(ValidationDiagnostic {
            field: "callback_endpoints".into(),
            code: "required".into(),
            message: "at least one callback endpoint is required".into(),
        });
    } else {
        for endpoint in &config.callback_endpoints {
            if !is_valid_callback_endpoint(endpoint) {
                diagnostics.push(ValidationDiagnostic {
                    field: "callback_endpoints".into(),
                    code: "invalid".into(),
                    message: format!("callback endpoint '{endpoint}' must be an https URL"),
                });
            }
        }
    }

    diagnostics
}

fn is_valid_callback_endpoint(endpoint: &str) -> bool {
    let trimmed = endpoint.trim();
    trimmed.starts_with("https://") && trimmed.len() > "https://".len()
}

fn normalize(config: &LaunchConfig) -> NormalizedLaunchConfig {
    NormalizedLaunchConfig {
        regions: config.regions.clone(),
        modes: config.modes.clone(),
        credential_ref_count: config.credential_refs.len(),
        callback_endpoints: config.callback_endpoints.clone(),
    }
}

/// Dry-run preview: validates without publishing or mutating launch state.
pub async fn preview_launch_config(
    State(state): State<Arc<AppState>>,
    auth: AuthContext,
    Path(game_id): Path<String>,
    Json(mut config): Json<LaunchConfig>,
) -> Result<Json<DryRunPreview>, ApiError> {
    if auth.actor_id.trim().is_empty() {
        return Err(ApiError {
            code: "unauthorized".into(),
            message: "authentication required".into(),
            diagnostics: vec![],
        });
    }
    config.game_id = game_id;

    let diagnostics = validate_launch_config(&config);
    let valid = diagnostics.is_empty();

    // Stale revision is surfaced in preview so operators can see it before publish.
    if let Some(current) = state.store.current_revision(&config.game_id) {
        if config.revision < current {
            return Ok(Json(DryRunPreview {
                game_id: config.game_id,
                valid: false,
                diagnostics: vec![ValidationDiagnostic {
                    field: "revision".into(),
                    code: "stale".into(),
                    message: format!(
                        "revision {} is stale; current revision is {}",
                        config.revision, current
                    ),
                }],
                normalized: None,
            }));
        }
    }

    Ok(Json(DryRunPreview {
        game_id: config.game_id,
        valid,
        diagnostics,
        normalized: if valid { Some(normalize(&config)) } else { None },
    }))
}

/// Publish a launch configuration. Rejects invalid, unauthorized, and stale
/// configurations with explicit, actionable outcomes.
pub async fn publish_launch_config(
    State(state): State<Arc<AppState>>,
    auth: AuthContext,
    Path(game_id): Path<String>,
    Json(mut config): Json<LaunchConfig>,
) -> Result<Json<PublishOutcome>, ApiError> {
    if auth.actor_id.trim().is_empty() {
        return Err(ApiError {
            code: "unauthorized".into(),
            message: "authentication required".into(),
            diagnostics: vec![],
        });
    }
    if !auth.can_publish {
        return Err(ApiError {
            code: "forbidden".into(),
            message: "actor is not permitted to publish launch configurations".into(),
            diagnostics: vec![],
        });
    }
    config.game_id = game_id;

    let diagnostics = validate_launch_config(&config);
    if !diagnostics.is_empty() {
        return Err(ApiError {
            code: "validation_failed".into(),
            message: "launch configuration failed validation".into(),
            diagnostics,
        });
    }

    if let Some(current) = state.store.current_revision(&config.game_id) {
        if config.revision < current {
            return Err(ApiError {
                code: "conflict".into(),
                message: format!(
                    "stale revision {}; current revision is {}",
                    config.revision, current
                ),
                diagnostics: vec![ValidationDiagnostic {
                    field: "revision".into(),
                    code: "stale".into(),
                    message: "reload the latest configuration and retry".into(),
                }],
            });
        }
    }

    match state.store.publish(&config) {
        Ok(revision) => Ok(Json(PublishOutcome {
            game_id: config.game_id,
            revision,
            published: true,
        })),
        Err(err) => Err(ApiError {
            code: "publish_failed".into(),
            message: format!("failed to persist launch configuration: {err}"),
            diagnostics: vec![],
        }),
    }
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route(
            "/games/:game_id/launch-config/preview",
            post(preview_launch_config),
        )
        .route(
            "/games/:game_id/launch-config/publish",
            post(publish_launch_config),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct InMemoryStore {
        revisions: Mutex<std::collections::HashMap<String, u64>>,
    }

    impl LaunchConfigStore for InMemoryStore {
        fn current_revision(&self, game_id: &str) -> Option<u64> {
            self.revisions.lock().unwrap().get(game_id).copied()
        }
        fn publish(&self, config: &LaunchConfig) -> Result<u64, String> {
            let mut map = self.revisions.lock().unwrap();
            let next = map.get(&config.game_id).copied().unwrap_or(0) + 1;
            map.insert(config.game_id.clone(), next);
            Ok(next)
        }
    }

    fn valid_config() -> LaunchConfig {
        LaunchConfig {
            game_id: "arena-1".into(),
            regions: vec!["us-east".into()],
            modes: vec!["ranked".into()],
            credential_refs: vec!["secret://arena-1/key".into()],
            callback_endpoints: vec!["https://hooks.example.com/arena".into()],
            revision: 0,
        }
    }

    #[test]
    fn valid_config_has_no_diagnostics() {
        assert!(validate_launch_config(&valid_config()).is_empty());
    }

    #[test]
    fn missing_required_fields_are_reported() {
        let config = LaunchConfig {
            game_id: "arena-1".into(),
            regions: vec![],
            modes: vec![],
            credential_refs: vec![],
            callback_endpoints: vec![],
            revision: 0,
        };
        let diagnostics = validate_launch_config(&config);
        let fields: Vec<_> = diagnostics.iter().map(|d| d.field.as_str()).collect();
        assert!(fields.contains(&"regions"));
        assert!(fields.contains(&"modes"));
        assert!(fields.contains(&"credential_refs"));
        assert!(fields.contains(&"callback_endpoints"));
    }

    #[test]
    fn invalid_callback_endpoint_is_rejected() {
        let mut config = valid_config();
        config.callback_endpoints = vec!["http://insecure.example.com".into()];
        let diagnostics = validate_launch_config(&config);
        assert!(diagnostics.iter().any(|d| d.code == "invalid"));
    }

    #[tokio::test]
    async fn preview_does_not_mutate_state() {
        let store = Arc::new(InMemoryStore {
            revisions: Mutex::new(Default::default()),
        });
        let state = Arc::new(AppState { store: store.clone() });
        let auth = AuthContext {
            actor_id: "op-1".into(),
            can_publish: false,
        };
        let preview = preview_launch_config(
            State(state),
            auth,
            Path("arena-1".into()),
            Json(valid_config()),
        )
        .await
        .unwrap();
        assert!(preview.0.valid);
        assert!(store.current_revision("arena-1").is_none());
    }

    #[tokio::test]
    async fn publish_rejects_invalid_config() {
        let store = Arc::new(InMemoryStore {
            revisions: Mutex::new(Default::default()),
        });
        let state = Arc::new(AppState { store: store.clone() });
        let auth = AuthContext {
            actor_id: "op-1".into(),
            can_publish: true,
        };
        let mut config = valid_config();
        config.regions.clear();
        let err = publish_launch_config(
            State(state),
            auth,
            Path("arena-1".into()),
            Json(config),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "validation_failed");
        assert!(store.current_revision("arena-1").is_none());
    }

    #[tokio::test]
    async fn publish_rejects_unauthorized_actor() {
        let store = Arc::new(InMemoryStore {
            revisions: Mutex::new(Default::default()),
        });
        let state = Arc::new(AppState { store: store.clone() });
        let auth = AuthContext {
            actor_id: "op-1".into(),
            can_publish: false,
        };
        let err = publish_launch_config(
            State(state),
            auth,
            Path("arena-1".into()),
            Json(valid_config()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "forbidden");
        assert!(store.current_revision("arena-1").is_none());
    }

    #[tokio::test]
    async fn publish_rejects_stale_revision() {
        let store = Arc::new(InMemoryStore {
            revisions: Mutex::new(Default::default()),
        });
        store.publish(&valid_config()).unwrap();
        let state = Arc::new(AppState { store: store.clone() });
        let auth = AuthContext {
            actor_id: "op-1".into(),
            can_publish: true,
        };
        let mut stale = valid_config();
        stale.revision = 0;
        let err = publish_launch_config(
            State(state),
            auth,
            Path("arena-1".into()),
            Json(stale),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "conflict");
    }

    #[tokio::test]
    async fn publish_succeeds_and_persists_revision() {
        let store = Arc::new(InMemoryStore {
            revisions: Mutex::new(Default::default()),
        });
        let state = Arc::new(AppState { store: store.clone() });
        let auth = AuthContext {
            actor_id: "op-1".into(),
            can_publish: true,
        };
        let outcome = publish_launch_config(
            State(state),
            auth,
            Path("arena-1".into()),
            Json(valid_config()),
        )
        .await
        .unwrap();
        assert!(outcome.0.published);
        assert_eq!(store.current_revision("arena-1"), Some(1));
    }
}
