use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum OperationalControlKey {
    MatchCreation,
    Payments,
    TournamentRegistration,
}

impl OperationalControlKey {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MatchCreation => "match_creation",
            Self::Payments => "payments",
            Self::TournamentRegistration => "tournament_registration",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "match_creation" => Some(Self::MatchCreation),
            "payments" => Some(Self::Payments),
            "tournament_registration" => Some(Self::TournamentRegistration),
            _ => None,
        }
    }

    pub fn all() -> [Self; 3] {
        [
            Self::MatchCreation,
            Self::Payments,
            Self::TournamentRegistration,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct OperationalControl {
    pub control_key: String,
    pub blocked: bool,
    pub reason: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub capacity_percent: Option<i16>,
    pub created_by: Option<Uuid>,
    pub updated_by: Option<Uuid>,
    pub version: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OperationalControlStatus {
    pub control_key: String,
    pub blocked: bool,
    pub maintenance_mode: bool,
    pub reason: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub capacity_percent: Option<i16>,
    pub updated_at: DateTime<Utc>,
    pub version: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SetOperationalControlRequest {
    pub blocked: bool,
    pub reason: Option<String>,
    /// RFC3339 timestamp. Required when blocked=true unless clearing is intended by caller; null means no expiry.
    pub expires_at: Option<DateTime<Utc>>,
    /// Observed capacity utilization (0-100) for this product capability. 100 enters capacity-aware maintenance mode.
    pub capacity_percent: Option<i16>,
    /// Optional client-supplied idempotency/request correlation token for audit.
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct OperationalControlAudit {
    pub id: Uuid,
    pub control_key: String,
    pub previous_blocked: Option<bool>,
    pub new_blocked: bool,
    pub previous_expires_at: Option<DateTime<Utc>>,
    pub new_expires_at: Option<DateTime<Utc>>,
    pub previous_capacity_percent: Option<i16>,
    pub new_capacity_percent: Option<i16>,
    pub reason: Option<String>,
    pub actor_id: Option<Uuid>,
    pub action: String,
    pub request_id: Option<String>,
    pub created_at: DateTime<Utc>,
}
