use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Authoritative launch-configuration contract for a game launch.
///
/// This type is the single source of truth for what must be present before a
/// launch configuration may be published. Validation is pure and side-effect
/// free so it can be reused by both the publish path and the dry-run preview.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameLaunchConfig {
    pub game_id: String,
    pub regions: Vec<String>,
    pub modes: Vec<String>,
    /// Opaque credential references (never raw secrets).
    pub credential_refs: Vec<String>,
    pub callback_endpoint: String,
    /// Monotonic version used to detect stale publish attempts.
    pub version: u64,
}

/// Lifecycle state of a launch configuration.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LaunchConfigState {
    Draft,
    Validated,
    Published,
}

/// A single actionable validation diagnostic.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidationIssue {
    pub field: String,
    pub code: String,
    pub message: String,
}

/// Result of validating a launch configuration. Contains no secret values.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidationReport {
    pub valid: bool,
    pub issues: Vec<ValidationIssue>,
}

/// Explicit, actionable outcomes for publish attempts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PublishOutcome {
    Published { version: u64 },
    Invalid { issues: Vec<ValidationIssue> },
    Unauthorized { reason: String },
    Stale { current_version: u64, attempted_version: u64 },
}

impl GameLaunchConfig {
    /// Validate required regions, modes, credentials, and callback endpoint.
    ///
    /// Returns a report with every issue found so operators can fix all
    /// problems in one pass. Never echoes credential values.
    pub fn validate(&self) -> ValidationReport {
        let mut issues = Vec::new();

        if self.game_id.trim().is_empty() {
            issues.push(ValidationIssue {
                field: "game_id".into(),
                code: "missing_game_id".into(),
                message: "game_id is required".into(),
            });
        }

        if self.regions.is_empty() {
            issues.push(ValidationIssue {
                field: "regions".into(),
                code: "missing_regions".into(),
                message: "at least one region is required".into(),
            });
        } else if self.regions.iter().any(|r| r.trim().is_empty()) {
            issues.push(ValidationIssue {
                field: "regions".into(),
                code: "empty_region".into(),
                message: "regions must not contain empty values".into(),
            });
        }

        if self.modes.is_empty() {
            issues.push(ValidationIssue {
                field: "modes".into(),
                code: "missing_modes".into(),
                message: "at least one mode is required".into(),
            });
        } else if self.modes.iter().any(|m| m.trim().is_empty()) {
            issues.push(ValidationIssue {
                field: "modes".into(),
                code: "empty_mode".into(),
                message: "modes must not contain empty values".into(),
            });
        }

        if self.credential_refs.is_empty() {
            issues.push(ValidationIssue {
                field: "credential_refs".into(),
                code: "missing_credentials".into(),
                message: "at least one credential reference is required".into(),
            });
        } else if self.credential_refs.iter().any(|c| c.trim().is_empty()) {
            issues.push(ValidationIssue {
                field: "credential_refs".into(),
                code: "empty_credential_ref".into(),
                message: "credential references must not be empty".into(),
            });
        }

        if !is_valid_callback_endpoint(&self.callback_endpoint) {
            issues.push(ValidationIssue {
                field: "callback_endpoint".into(),
                code: "invalid_callback_endpoint".into(),
                message: "callback_endpoint must be an https URL".into(),
            });
        }

        ValidationReport {
            valid: issues.is_empty(),
            issues,
        }
    }

    /// Dry-run preview: validate without publishing or mutating state.
    pub fn dry_run(&self) -> ValidationReport {
        self.validate()
    }

    /// Attempt to publish this configuration.
    ///
    /// `authorized` is enforced at the service boundary; `current_version` is
    /// the persisted version used to reject stale publish attempts.
    pub fn publish(&self, authorized: bool, current_version: u64) -> PublishOutcome {
        if !authorized {
            return PublishOutcome::Unauthorized {
                reason: "caller is not authorized to publish launch configuration".into(),
            };
        }

        if self.version < current_version {
            return PublishOutcome::Stale {
                current_version,
                attempted_version: self.version,
            };
        }

        let report = self.validate();
        if !report.valid {
            return PublishOutcome::Invalid {
                issues: report.issues,
            };
        }

        PublishOutcome::Published {
            version: self.version,
        }
    }
}

fn is_valid_callback_endpoint(endpoint: &str) -> bool {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("https://") {
        return false;
    }
    let rest = &trimmed["https://".len()..];
    let host = rest.split('/').next().unwrap_or("");
    !host.is_empty() && !host.contains(' ')
}

/// Deduplicate regions/modes while preserving order, useful for normalization
/// before validation or persistence.
pub fn dedupe_preserving_order(values: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for v in values {
        if seen.insert(v.clone()) {
            out.push(v.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn valid_config_publishes() {
        let cfg = valid_config();
        assert!(cfg.dry_run().valid);
        assert_eq!(cfg.publish(true, 1), PublishOutcome::Published { version: 1 });
    }

    #[test]
    fn missing_required_fields_are_reported() {
        let cfg = GameLaunchConfig {
            game_id: "".into(),
            regions: vec![],
            modes: vec![],
            credential_refs: vec![],
            callback_endpoint: "http://insecure".into(),
            version: 1,
        };
        let report = cfg.dry_run();
        assert!(!report.valid);
        let codes: Vec<_> = report.issues.iter().map(|i| i.code.as_str()).collect();
        assert!(codes.contains(&"missing_game_id"));
        assert!(codes.contains(&"missing_regions"));
        assert!(codes.contains(&"missing_modes"));
        assert!(codes.contains(&"missing_credentials"));
        assert!(codes.contains(&"invalid_callback_endpoint"));
    }

    #[test]
    fn publish_blocks_invalid_config() {
        let mut cfg = valid_config();
        cfg.regions.clear();
        match cfg.publish(true, 1) {
            PublishOutcome::Invalid { issues } => {
                assert!(issues.iter().any(|i| i.code == "missing_regions"));
            }
            other => panic!("expected Invalid, got {:?}", other),
        }
    }

    #[test]
    fn publish_rejects_unauthorized() {
        let cfg = valid_config();
        assert!(matches!(cfg.publish(false, 1), PublishOutcome::Unauthorized { .. }));
    }

    #[test]
    fn publish_rejects_stale_version() {
        let mut cfg = valid_config();
        cfg.version = 1;
        assert_eq!(
            cfg.publish(true, 2),
            PublishOutcome::Stale { current_version: 2, attempted_version: 1 }
        );
    }

    #[test]
    fn dedupe_preserves_order() {
        let vals = vec!["a".to_string(), "b".to_string(), "a".to_string()];
        assert_eq!(dedupe_preserving_order(&vals), vec!["a".to_string(), "b".to_string()]);
    }
}
