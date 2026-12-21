use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::api_error::FieldError;

use super::tournament::CreateTournamentRequest;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTournamentTemplateRequest {
    pub name: String,
    pub rules: CreateTournamentRequest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTournamentTemplateVersionRequest {
    pub rules: CreateTournamentRequest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishTournamentTemplateRequest {
    pub version: i32,
    pub name: Option<String>,
    pub start_time: Option<DateTime<Utc>>,
    pub registration_deadline: Option<DateTime<Utc>>,
    pub reviewed_changes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentTemplate {
    pub id: Uuid,
    pub owner_id: Uuid,
    pub name: String,
    pub current_version: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentTemplateVersion {
    pub id: Uuid,
    pub template_id: Uuid,
    pub version: i32,
    pub rules: CreateTournamentRequest,
    pub immutable_hash: String,
    pub changed_fields: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentTemplatePublication {
    pub id: Uuid,
    pub template_id: Uuid,
    pub template_version: i32,
    pub tournament_id: Uuid,
    pub published_by: Uuid,
    pub reviewed_changes: Vec<String>,
    pub published_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfflineMatchResultPayload {
    pub result_id: Uuid,
    pub tournament_id: Uuid,
    pub match_id: Uuid,
    pub winner_id: Option<Uuid>,
    pub player1_score: i32,
    pub player2_score: i32,
    pub captured_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineMatchResultRequest {
    pub payload: OfflineMatchResultPayload,
    pub public_key: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineMatchResult {
    pub id: Uuid,
    pub result_id: Uuid,
    pub tournament_id: Uuid,
    pub match_id: Uuid,
    pub payload: OfflineMatchResultPayload,
    pub public_key: String,
    pub signature: String,
    pub status: String,
    pub conflict_reason: Option<String>,
    pub reconciled_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineMatchResultReconciliation {
    pub status: String,
    pub result_id: Uuid,
    pub match_id: Uuid,
    pub online_status: String,
    pub conflict_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentOperationsQuery {
    pub stalled_after_minutes: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentOperationsReport {
    pub generated_at: DateTime<Utc>,
    pub stalled_after_minutes: i32,
    pub stalled_rounds: Vec<StalledRound>,
    pub unassigned_matches: Vec<UnassignedMatch>,
    pub expired_reservations: Vec<ExpiredReservation>,
    pub pending_disputes: Vec<PendingDispute>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StalledRound {
    pub tournament_id: Uuid,
    pub round_id: Uuid,
    pub round_number: i32,
    pub status: String,
    pub updated_at: DateTime<Utc>,
    pub corrective_link: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnassignedMatch {
    pub tournament_id: Uuid,
    pub match_id: Uuid,
    pub round_id: Option<Uuid>,
    pub match_number: i32,
    pub status: String,
    pub player1_id: Option<Uuid>,
    pub player2_id: Option<Uuid>,
    pub corrective_link: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpiredReservation {
    pub tournament_id: Uuid,
    pub player_id: Uuid,
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub corrective_link: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingDispute {
    pub dispute_id: Uuid,
    pub match_id: Uuid,
    pub disputing_player_id: Uuid,
    pub reason: String,
    pub status: i32,
    pub created_at: DateTime<Utc>,
    pub corrective_link: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RulePackValidationReport {
    pub valid: bool,
    pub errors: Vec<FieldError>,
}

impl RulePackValidationReport {
    pub fn from_errors(errors: Vec<FieldError>) -> Self {
        Self {
            valid: errors.is_empty(),
            errors,
        }
    }
}

pub struct TournamentRulePackValidator;

impl TournamentRulePackValidator {
    pub fn validate_request(request: &CreateTournamentRequest) -> Vec<FieldError> {
        let mut errors = Vec::new();

        if request.name.trim().len() < 3 {
            errors.push(FieldError::new(
                "name",
                "length",
                "Tournament name must contain at least 3 characters",
            ));
        }
        if request.name.len() > 255 {
            errors.push(FieldError::new(
                "name",
                "length",
                "Tournament name cannot exceed 255 characters",
            ));
        }
        if request.game.trim().is_empty() {
            errors.push(FieldError::new(
                "game",
                "required",
                "Tournament game is required",
            ));
        }
        if request.game.len() > 50 {
            errors.push(FieldError::new(
                "game",
                "length",
                "Tournament game cannot exceed 50 characters",
            ));
        }
        if !(2..=1_000).contains(&request.max_participants) {
            errors.push(FieldError::new(
                "max_participants",
                "range",
                "max_participants must be between 2 and 1000",
            ));
        }
        if request.entry_fee < 0 {
            errors.push(FieldError::new(
                "entry_fee",
                "range",
                "entry_fee cannot be negative",
            ));
        }
        if request.entry_fee_currency.trim().is_empty() {
            errors.push(FieldError::new(
                "entry_fee_currency",
                "required",
                "entry_fee_currency is required",
            ));
        }
        if request.start_time <= Utc::now() {
            errors.push(FieldError::new(
                "start_time",
                "future",
                "start_time must be in the future",
            ));
        }
        if request.registration_deadline >= request.start_time {
            errors.push(FieldError::new(
                "registration_deadline",
                "ordering",
                "registration_deadline must be before start_time",
            ));
        }
        if let (Some(min), Some(max)) = (request.min_skill_level, request.max_skill_level) {
            if min > max {
                errors.push(FieldError::new(
                    "eligibility.max_skill_level",
                    "conflict",
                    "max_skill_level cannot be below min_skill_level",
                ));
            }
        }
        if request.parse_timezone().is_err() {
            errors.push(FieldError::new(
                "timezone",
                "invalid",
                "timezone must be a valid IANA timezone",
            ));
        }
        if let Some(rules) = &request.rules {
            errors.extend(Self::validate_rule_pack_json(rules));
        }

        errors
    }

    pub fn validate_rule_pack_json(rules: &str) -> Vec<FieldError> {
        let value = match serde_json::from_str::<Value>(rules) {
            Ok(value) => value,
            Err(error) => {
                return vec![FieldError::new(
                    "rules",
                    "json",
                    format!("rules must be valid JSON: {error}"),
                )];
            }
        };
        Self::validate_rule_pack_value(&value)
    }

    fn validate_rule_pack_value(value: &Value) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let Some(rule_pack) = value.as_object() else {
            return vec![FieldError::new(
                "rules",
                "object",
                "rules must be a JSON object",
            )];
        };

        match rule_pack.get("version").and_then(Value::as_u64) {
            Some(1) => {}
            Some(_) => errors.push(FieldError::new(
                "rules.version",
                "unsupported",
                "Only rule pack version 1 is supported",
            )),
            None => errors.push(FieldError::new(
                "rules.version",
                "required",
                "rules.version is required",
            )),
        }

        if let Some(scoring) = rule_pack.get("scoring") {
            if let Some(scoring) = scoring.as_object() {
                let win_condition = scoring.get("win_condition").and_then(Value::as_str);
                match win_condition {
                    Some("highest_score") | Some("rounds") => {}
                    Some("first_to_target") => {
                        if scoring
                            .get("target_score")
                            .and_then(Value::as_i64)
                            .is_none_or(|target| target <= 0)
                        {
                            errors.push(FieldError::new(
                                "rules.scoring.target_score",
                                "range",
                                "target_score must be a positive integer for first_to_target",
                            ));
                        }
                    }
                    Some(_) => errors.push(FieldError::new(
                        "rules.scoring.win_condition",
                        "unsupported",
                        "win_condition must be highest_score, first_to_target, or rounds",
                    )),
                    None => errors.push(FieldError::new(
                        "rules.scoring.win_condition",
                        "required",
                        "rules.scoring.win_condition is required",
                    )),
                }
                if win_condition == Some("rounds")
                    && scoring
                        .get("round_count")
                        .and_then(Value::as_i64)
                        .is_none_or(|count| count <= 0)
                {
                    errors.push(FieldError::new(
                        "rules.scoring.round_count",
                        "range",
                        "round_count must be a positive integer for rounds",
                    ));
                }
            } else {
                errors.push(FieldError::new(
                    "rules.scoring",
                    "object",
                    "rules.scoring must be an object",
                ));
            }
        }

        if let Some(eligibility) = rule_pack.get("eligibility") {
            if let Some(eligibility) = eligibility.as_object() {
                let min = eligibility.get("min_skill_level").and_then(Value::as_i64);
                let max = eligibility.get("max_skill_level").and_then(Value::as_i64);
                if let (Some(min), Some(max)) = (min, max) {
                    if min > max {
                        errors.push(FieldError::new(
                            "rules.eligibility.max_skill_level",
                            "conflict",
                            "max_skill_level cannot be below min_skill_level",
                        ));
                    }
                }
            } else {
                errors.push(FieldError::new(
                    "rules.eligibility",
                    "object",
                    "rules.eligibility must be an object",
                ));
            }
        }

        if let Some(timing) = rule_pack.get("timing") {
            if let Some(timing) = timing.as_object() {
                if timing
                    .get("round_duration_seconds")
                    .and_then(Value::as_i64)
                    .is_none_or(|duration| duration <= 0)
                {
                    errors.push(FieldError::new(
                        "rules.timing.round_duration_seconds",
                        "range",
                        "round_duration_seconds must be a positive integer",
                    ));
                }
            } else {
                errors.push(FieldError::new(
                    "rules.timing",
                    "object",
                    "rules.timing must be an object",
                ));
            }
        }

        errors
    }
}

#[cfg(test)]
mod rule_pack_tests {
    use super::*;

    #[test]
    fn accepts_supported_rule_pack() {
        let errors = TournamentRulePackValidator::validate_rule_pack_json(
            r#"{
                "version": 1,
                "scoring": {
                    "win_condition": "first_to_target",
                    "target_score": 10
                },
                "eligibility": {
                    "min_skill_level": 100,
                    "max_skill_level": 200
                },
                "timing": {
                    "round_duration_seconds": 300
                }
            }"#,
        );
        assert!(errors.is_empty(), "{errors:?}");
    }

    #[test]
    fn reports_field_paths_for_invalid_rule_pack() {
        let errors = TournamentRulePackValidator::validate_rule_pack_json(
            r#"{
                "version": 99,
                "scoring": {
                    "win_condition": "first_to_target"
                },
                "eligibility": {
                    "min_skill_level": 200,
                    "max_skill_level": 100
                },
                "timing": {
                    "round_duration_seconds": 0
                }
            }"#,
        );
        let fields = errors
            .iter()
            .map(|error| error.field.as_str())
            .collect::<Vec<_>>();
        assert!(fields.contains(&"rules.version"));
        assert!(fields.contains(&"rules.scoring.target_score"));
        assert!(fields.contains(&"rules.eligibility.max_skill_level"));
        assert!(fields.contains(&"rules.timing.round_duration_seconds"));
    }
}
