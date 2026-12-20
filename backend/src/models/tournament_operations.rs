use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
