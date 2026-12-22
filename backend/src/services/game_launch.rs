use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Authoritative launch-configuration contract owned by the game launch service.
/// Publication is only permitted after `validate` succeeds; `dry_run` exposes the
/// same diagnostics without mutating launch state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameLaunchConfig {
    pub game_id: String,
    pub regions: Vec<String>,
    pub modes: Vec<String>,
    /// Opaque credential references (never raw secrets).
    pub credential_refs: Vec<String>,
    pub callback_endpoint: String,
    /// Monotonic version used to reject stale publish attempts.
    pub version: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidationIssue {
    pub field: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidationReport {
    pub valid: bool,
    pub issues: Vec<ValidationIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DryRunPreview {
    pub game_id: String,
    pub version: u64,
    pub report: ValidationReport,
    /// Redacted summary safe for operator display and telemetry.
    pub summary: LaunchSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchSummary {
    pub region_count: usize,
    pub mode_count: usize,
    pub credential_ref_count: usize,
    pub callback_host: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchError {
    Unauthorized,
    StaleVersion { current: u64, provided: u64 },
    ValidationFailed(ValidationReport),
    NotFound,
}

impl LaunchError {
    pub fn code(&self) -> &'static str {
        match self {
            LaunchError::Unauthorized => "unauthorized",
            LaunchError::StaleVersion { .. } => "stale_version",
            LaunchError::ValidationFailed(_) => "validation_failed",
            LaunchError::NotFound => "not_found",
        }
    }
}

/// Persistence boundary; implementations must be idempotent on `game_id`.
pub trait LaunchStore {
    fn current_version(&self, game_id: &str) -> Option<u64>;
    fn save(&mut self, config: &GameLaunchConfig) -> Result<(), LaunchError>;
}

pub struct GameLaunchService<S: LaunchStore> {
    store: S,
}

impl<S: LaunchStore> GameLaunchService<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    /// Validate required regions, modes, credentials, and callback endpoint.
    pub fn validate(config: &GameLaunchConfig) -> ValidationReport {
        let mut issues = Vec::new();

        if config.game_id.trim().is_empty() {
            issues.push(issue("game_id", "required", "game_id is required"));
        }
        if config.regions.is_empty() {
            issues.push(issue("regions", "required", "at least one region is required"));
        } else if has_duplicates(&config.regions) {
            issues.push(issue("regions", "duplicate", "regions must be unique"));
        }
        if config.modes.is_empty() {
            issues.push(issue("modes", "required", "at least one mode is required"));
        } else if has_duplicates(&config.modes) {
            issues.push(issue("modes", "duplicate", "modes must be unique"));
        }
        if config.credential_refs.is_empty() {
            issues.push(issue(
                "credential_refs",
                "required",
                "at least one credential reference is required",
            ));
        } else if config.credential_refs.iter().any(|c| c.trim().is_empty()) {
            issues.push(issue(
                "credential_refs",
                "invalid",
                "credential references must be non-empty",
            ));
        }
        if !is_valid_callback(&config.callback_endpoint) {
            issues.push(issue(
                "callback_endpoint",
                "invalid",
                "callback endpoint must be an https URL",
            ));
        }

        ValidationReport {
            valid: issues.is_empty(),
            issues,
        }
    }

    /// Dry-run preview: returns diagnostics without publishing or mutating state.
    pub fn dry_run(&self, config: &GameLaunchConfig) -> DryRunPreview {
        let report = Self::validate(config);
        DryRunPreview {
            game_id: config.game_id.clone(),
            version: config.version,
            report,
            summary: summarize(config),
        }
    }

    /// Publish a launch configuration. Rejects unauthorized, stale, and invalid
    /// configurations with explicit, actionable errors. Idempotent for the same
    /// version and content.
    pub fn publish(
        &mut self,
        config: &GameLaunchConfig,
        authorized: bool,
    ) -> Result<ValidationReport, LaunchError> {
        if !authorized {
            return Err(LaunchError::Unauthorized);
        }

        if let Some(current) = self.store.current_version(&config.game_id) {
            if config.version < current {
                return Err(LaunchError::StaleVersion {
                    current,
                    provided: config.version,
                });
            }
            if config.version == current {
                // Idempotent retry: re-validate and return without re-saving.
                let report = Self::validate(config);
                return if report.valid {
                    Ok(report)
                } else {
                    Err(LaunchError::ValidationFailed(report))
                };
            }
        }

        let report = Self::validate(config);
        if !report.valid {
            return Err(LaunchError::ValidationFailed(report));
        }

        self.store.save(config)?;
        Ok(report)
    }
}

fn issue(field: &str, code: &str, message: &str) -> ValidationIssue {
    ValidationIssue {
        field: field.to_string(),
        code: code.to_string(),
        message: message.to_string(),
    }
}

fn has_duplicates(items: &[String]) -> bool {
    let mut seen = HashSet::new();
    items.iter().any(|item| !seen.insert(item))
}

fn is_valid_callback(endpoint: &str) -> bool {
    let trimmed = endpoint.trim();
    trimmed.starts_with("https://") && trimmed.len() > "https://".len()
}

fn summarize(config: &GameLaunchConfig) -> LaunchSummary {
    let callback_host = config
        .callback_endpoint
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string();
    LaunchSummary {
        region_count: config.regions.len(),
        mode_count: config.modes.len(),
        credential_ref_count: config.credential_refs.len(),
        callback_host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct MemoryStore {
        versions: std::collections::HashMap<String, u64>,
    }

    impl LaunchStore for MemoryStore {
        fn current_version(&self, game_id: &str) -> Option<u64> {
            self.versions.get(game_id).copied()
        }
        fn save(&mut self, config: &GameLaunchConfig) -> Result<(), LaunchError> {
            self.versions.insert(config.game_id.clone(), config.version);
            Ok(())
        }
    }

    fn valid_config() -> GameLaunchConfig {
        GameLaunchConfig {
            game_id: "arena-1".into(),
            regions: vec!["us-east".into()],
            modes: vec!["ranked".into()],
            credential_refs: vec!["secret://arena-1/key".into()],
            callback_endpoint: "https://hooks.example.com/launch".into(),
            version: 1,
        }
    }

    #[test]
    fn dry_run_reports_valid_without_mutating() {
        let service = GameLaunchService::new(MemoryStore::default());
        let preview = service.dry_run(&valid_config());
        assert!(preview.report.valid);
        assert_eq!(preview.summary.region_count, 1);
        assert_eq!(preview.summary.callback_host, "hooks.example.com");
    }

    #[test]
    fn validation_flags_missing_fields() {
        let mut cfg = valid_config();
        cfg.regions.clear();
        cfg.modes.clear();
        cfg.credential_refs.clear();
        cfg.callback_endpoint = "http://insecure".into();
        let report = GameLaunchService::<MemoryStore>::validate(&cfg);
        assert!(!report.valid);
        let fields: Vec<_> = report.issues.iter().map(|i| i.field.as_str()).collect();
        assert!(fields.contains(&"regions"));
        assert!(fields.contains(&"modes"));
        assert!(fields.contains(&"credential_refs"));
        assert!(fields.contains(&"callback_endpoint"));
    }

    #[test]
    fn publish_rejects_unauthorized_and_invalid() {
        let mut service = GameLaunchService::new(MemoryStore::default());
        assert_eq!(
            service.publish(&valid_config(), false),
            Err(LaunchError::Unauthorized)
        );
        let mut bad = valid_config();
        bad.regions.clear();
        assert!(matches!(
            service.publish(&bad, true),
            Err(LaunchError::ValidationFailed(_))
        ));
    }

    #[test]
    fn publish_is_idempotent_and_rejects_stale() {
        let mut service = GameLaunchService::new(MemoryStore::default());
        assert!(service.publish(&valid_config(), true).is_ok());
        // Same version retry is idempotent.
        assert!(service.publish(&valid_config(), true).is_ok());
        // Older version is rejected as stale.
        let mut stale = valid_config();
        stale.version = 0;
        assert_eq!(
            service.publish(&stale, true),
            Err(LaunchError::StaleVersion {
                current: 1,
                provided: 0
            })
        );
    }
}
