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
