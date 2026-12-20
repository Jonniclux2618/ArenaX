use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{Duration, Utc};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use sqlx::FromRow;
use uuid::Uuid;

use crate::api_error::ApiError;
use crate::db::DbPool;
use crate::models::{
    CreateTournamentRequest, CreateTournamentTemplateRequest,
    CreateTournamentTemplateVersionRequest, ExpiredReservation, OfflineMatchResult,
    OfflineMatchResultPayload, OfflineMatchResultReconciliation, OfflineMatchResultRequest,
    PendingDispute, PublishTournamentTemplateRequest, StalledRound, TournamentOperationsReport,
    TournamentTemplate, TournamentTemplatePublication, TournamentTemplateVersion, UnassignedMatch,
};
use crate::service::tournament_service::TournamentService;

#[derive(Debug, FromRow)]
struct TemplateRow {
    id: Uuid,
    owner_id: Uuid,
    name: String,
    current_version: i32,
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct TemplateVersionRow {
    id: Uuid,
    template_id: Uuid,
    version: i32,
    rules_json: Json<CreateTournamentRequest>,
    immutable_hash: String,
    changed_fields: Json<Vec<String>>,
    created_at: chrono::DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct OfflineResultRow {
    id: Uuid,
    result_id: Uuid,
    tournament_id: Uuid,
    match_id: Uuid,
    payload_json: Json<OfflineMatchResultPayload>,
    public_key: String,
    signature: String,
    status: String,
    conflict_reason: Option<String>,
    reconciled_at: Option<chrono::DateTime<Utc>>,
    created_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct TournamentMatchResultRow {
    status: String,
    player1_id: Option<Uuid>,
    player2_id: Option<Uuid>,
    winner_id: Option<Uuid>,
    player1_score: Option<i32>,
    player2_score: Option<i32>,
}

#[derive(Debug, FromRow)]
struct StalledRoundRow {
    tournament_id: Uuid,
    round_id: Uuid,
    round_number: i32,
    status: String,
    updated_at: chrono::DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct UnassignedMatchRow {
    tournament_id: Uuid,
    match_id: Uuid,
    round_id: Option<Uuid>,
    match_number: i32,
    status: String,
    player1_id: Option<Uuid>,
    player2_id: Option<Uuid>,
}

#[derive(Debug, FromRow)]
struct ExpiredReservationRow {
    tournament_id: Uuid,
    player_id: Uuid,
    status: String,
    expires_at: chrono::DateTime<Utc>,
}

#[derive(Debug, FromRow)]
struct PendingDisputeRow {
    dispute_id: Uuid,
    match_id: Uuid,
    disputing_player_id: Uuid,
    reason: String,
    status: i32,
    created_at: chrono::DateTime<Utc>,
}

pub struct TournamentOperationsService {
    db_pool: DbPool,
    tournament_service: Arc<TournamentService>,
}

impl TournamentOperationsService {
    pub fn new(db_pool: DbPool, tournament_service: Arc<TournamentService>) -> Self {
        Self {
            db_pool,
            tournament_service,
        }
    }

    pub async fn create_template(
        &self,
        owner_id: Uuid,
        request: CreateTournamentTemplateRequest,
    ) -> Result<TournamentTemplateVersion, ApiError> {
        if request.name.trim().is_empty() {
            return Err(ApiError::bad_request("Template name is required"));
        }
        self.validate_request(&request.rules)?;

        let template_id = Uuid::new_v4();
        let version_id = Uuid::new_v4();
        let rules_json = serde_json::to_value(&request.rules)
            .map_err(|error| ApiError::internal_error(error.to_string()))?;
        let immutable_hash = hash_json(&rules_json)?;
        let now = Utc::now();

        let mut tx = self
            .db_pool
            .begin()
            .await
            .map_err(ApiError::database_error)?;

        sqlx::query(
            r#"INSERT INTO tournament_templates
               (id, owner_id, name, current_version, created_at, updated_at)
               VALUES ($1, $2, $3, 1, $4, $4)"#,
        )
        .bind(template_id)
        .bind(owner_id)
        .bind(request.name)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        sqlx::query(
            r#"INSERT INTO tournament_template_versions
               (id, template_id, version, rules_json, immutable_hash, changed_fields, created_at)
               VALUES ($1, $2, 1, $3, $4, '[]'::jsonb, $5)"#,
        )
        .bind(version_id)
        .bind(template_id)
        .bind(Json(request.rules))
        .bind(&immutable_hash)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        self.audit_in_tx(
            &mut tx,
            owner_id,
            "template_created",
            "tournament_template",
            template_id,
            serde_json::json!({ "template_id": template_id, "version": 1 }),
        )
        .await?;

        tx.commit().await.map_err(ApiError::database_error)?;

        Ok(TournamentTemplateVersion {
            id: version_id,
            template_id,
            version: 1,
            rules: serde_json::from_value(rules_json)
                .map_err(|error| ApiError::internal_error(error.to_string()))?,
            immutable_hash,
            changed_fields: Vec::new(),
            created_at: now,
        })
    }

    pub async fn create_template_version(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        template_id: Uuid,
        request: CreateTournamentTemplateVersionRequest,
    ) -> Result<TournamentTemplateVersion, ApiError> {
        self.validate_request(&request.rules)?;

        let mut tx = self
            .db_pool
            .begin()
            .await
            .map_err(ApiError::database_error)?;

        let template = self.get_template_for_update(&mut tx, template_id).await?;
        self.ensure_owner(actor_id, is_admin, &template)?;

        let previous = sqlx::query_as::<_, TemplateVersionRow>(
            r#"SELECT id, template_id, version, rules_json, immutable_hash,
                      changed_fields, created_at
               FROM tournament_template_versions
               WHERE template_id = $1 AND version = $2"#,
        )
        .bind(template_id)
        .bind(template.current_version)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Template version not found"))?;

        let current_json = serde_json::to_value(&request.rules)
            .map_err(|error| ApiError::internal_error(error.to_string()))?;
        let previous_json = serde_json::to_value(&previous.rules_json.0)
            .map_err(|error| ApiError::internal_error(error.to_string()))?;
        let changed_fields = diff_json(&previous_json, &current_json);
        let immutable_hash = hash_json(&current_json)?;
        let version = template.current_version + 1;
        let version_id = Uuid::new_v4();
        let now = Utc::now();

        sqlx::query(
            r#"INSERT INTO tournament_template_versions
               (id, template_id, version, rules_json, immutable_hash, changed_fields, created_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        )
        .bind(version_id)
        .bind(template_id)
        .bind(version)
        .bind(Json(request.rules.clone()))
        .bind(&immutable_hash)
        .bind(Json(changed_fields.clone()))
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        sqlx::query(
            r#"UPDATE tournament_templates
               SET current_version = $1, updated_at = $2
               WHERE id = $3"#,
        )
        .bind(version)
        .bind(now)
        .bind(template_id)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        self.audit_in_tx(
            &mut tx,
            actor_id,
            "template_version_created",
            "tournament_template_version",
            version_id,
            serde_json::json!({
                "template_id": template_id,
                "version": version,
                "changed_fields": changed_fields,
            }),
        )
        .await?;

        tx.commit().await.map_err(ApiError::database_error)?;

        Ok(TournamentTemplateVersion {
            id: version_id,
            template_id,
            version,
            rules: request.rules,
            immutable_hash,
            changed_fields,
            created_at: now,
        })
    }

    pub async fn publish_template(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        template_id: Uuid,
        request: PublishTournamentTemplateRequest,
    ) -> Result<TournamentTemplatePublication, ApiError> {
        let template = self.get_template(template_id).await?;
        self.ensure_owner(actor_id, is_admin, &template)?;

        let version = self
            .get_template_version(template_id, request.version)
            .await?;
        let changed_fields = if request.version > 1 {
            let previous = self
                .get_template_version(template_id, request.version - 1)
                .await?;
            diff_json(
                &serde_json::to_value(&previous.rules)
                    .map_err(|error| ApiError::internal_error(error.to_string()))?,
                &serde_json::to_value(&version.rules)
                    .map_err(|error| ApiError::internal_error(error.to_string()))?,
            )
        } else {
            Vec::new()
        };

        ensure_changes_reviewed(&changed_fields, &request.reviewed_changes)?;

        let mut rules = version.rules;
        if let Some(name) = request.name {
            rules.name = name;
        }
        if let Some(start_time) = request.start_time {
            rules.start_time = start_time;
        }
        if let Some(registration_deadline) = request.registration_deadline {
            rules.registration_deadline = registration_deadline;
        }
        self.validate_request(&rules)?;

        let tournament = self
            .tournament_service
            .create_tournament(actor_id, rules)
            .await?;

        let publication_id = Uuid::new_v4();
        let published_at = Utc::now();
        let mut tx = self
            .db_pool
            .begin()
            .await
            .map_err(ApiError::database_error)?;

        sqlx::query(
            r#"INSERT INTO tournament_template_publications
               (id, template_id, template_version, tournament_id, published_by,
                reviewed_changes, published_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7)"#,
        )
        .bind(publication_id)
        .bind(template_id)
        .bind(request.version)
        .bind(tournament.id)
        .bind(actor_id)
        .bind(Json(request.reviewed_changes.clone()))
        .bind(published_at)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        self.audit_in_tx(
            &mut tx,
            actor_id,
            "template_published",
            "tournament_template_publication",
            publication_id,
            serde_json::json!({
                "template_id": template_id,
                "version": request.version,
                "tournament_id": tournament.id,
                "reviewed_changes": request.reviewed_changes,
            }),
        )
        .await?;

        tx.commit().await.map_err(ApiError::database_error)?;

        Ok(TournamentTemplatePublication {
            id: publication_id,
            template_id,
            template_version: request.version,
            tournament_id: tournament.id,
            published_by: actor_id,
            reviewed_changes: request.reviewed_changes,
            published_at,
        })
    }

    pub async fn list_template_versions(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        template_id: Uuid,
    ) -> Result<Vec<TournamentTemplateVersion>, ApiError> {
        let template = self.get_template(template_id).await?;
        self.ensure_owner(actor_id, is_admin, &template)?;

        let rows = sqlx::query_as::<_, TemplateVersionRow>(
            r#"SELECT id, template_id, version, rules_json, immutable_hash,
                      changed_fields, created_at
               FROM tournament_template_versions
               WHERE template_id = $1
               ORDER BY version ASC"#,
        )
        .bind(template_id)
        .fetch_all(&self.db_pool)
        .await
        .map_err(ApiError::database_error)?;

        Ok(rows.into_iter().map(template_version_from_row).collect())
    }

    pub async fn queue_offline_result(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        tournament_id: Uuid,
        request: OfflineMatchResultRequest,
    ) -> Result<OfflineMatchResult, ApiError> {
        if request.payload.tournament_id != tournament_id {
            return Err(ApiError::bad_request(
                "Offline result tournament does not match route tournament",
            ));
        }

        let now = Utc::now();
        if request.payload.captured_at > now {
            return Err(ApiError::bad_request(
                "Offline result captured_at cannot be in the future",
            ));
        }
        if request.payload.captured_at < now - Duration::days(30) {
            return Err(ApiError::bad_request(
                "Offline result is stale; capture a fresh signed result",
            ));
        }

        self.ensure_tournament_manager(actor_id, is_admin, tournament_id)
            .await?;
        verify_result_signature(&request)?;

        let match_tournament_id = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT tournament_id FROM tournament_matches WHERE id = $1",
        )
        .bind(request.payload.match_id)
        .fetch_optional(&self.db_pool)
        .await
        .map_err(ApiError::database_error)?
        .flatten()
        .ok_or_else(|| ApiError::not_found("Tournament match not found"))?;

        if match_tournament_id != tournament_id {
            return Err(ApiError::bad_request(
                "Offline result match does not belong to this tournament",
            ));
        }

        let mut tx = self
            .db_pool
            .begin()
            .await
            .map_err(ApiError::database_error)?;
        let result_id = Uuid::new_v4();
        let inserted = sqlx::query(
            r#"INSERT INTO offline_match_results
               (id, result_id, tournament_id, match_id, payload_json, public_key,
                signature, status, created_at, updated_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7, 'queued', NOW(), NOW())
               ON CONFLICT (result_id) DO NOTHING"#,
        )
        .bind(result_id)
        .bind(request.payload.result_id)
        .bind(tournament_id)
        .bind(request.payload.match_id)
        .bind(Json(request.payload.clone()))
        .bind(&request.public_key)
        .bind(&request.signature)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?
        .rows_affected();

        let row = sqlx::query_as::<_, OfflineResultRow>(
            r#"SELECT id, result_id, tournament_id, match_id, payload_json,
                      public_key, signature, status, conflict_reason,
                      reconciled_at, created_at, updated_at
               FROM offline_match_results
               WHERE result_id = $1"#,
        )
        .bind(request.payload.result_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Offline result not found"))?;

        let existing = offline_result_from_row(row);
        if existing.payload != request.payload
            || existing.public_key != request.public_key
            || existing.signature != request.signature
        {
            return Err(ApiError::conflict(
                "The same offline result id was already used with a different payload",
            ));
        }

        if inserted > 0 {
            self.audit_in_tx(
                &mut tx,
                actor_id,
                "offline_result_queued",
                "offline_match_result",
                existing.id,
                serde_json::json!({
                    "result_id": existing.result_id,
                    "tournament_id": tournament_id,
                    "match_id": existing.match_id,
                }),
            )
            .await?;
        }

        tx.commit().await.map_err(ApiError::database_error)?;

        Ok(existing)
    }

    pub async fn reconcile_offline_result(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        tournament_id: Uuid,
        result_id: Uuid,
    ) -> Result<OfflineMatchResultReconciliation, ApiError> {
        self.ensure_tournament_manager(actor_id, is_admin, tournament_id)
            .await?;

        let mut tx = self
            .db_pool
            .begin()
            .await
            .map_err(ApiError::database_error)?;
        let offline = sqlx::query_as::<_, OfflineResultRow>(
            r#"SELECT id, result_id, tournament_id, match_id, payload_json,
                      public_key, signature, status, conflict_reason,
                      reconciled_at, created_at, updated_at
               FROM offline_match_results
               WHERE result_id = $1 AND tournament_id = $2
               FOR UPDATE"#,
        )
        .bind(result_id)
        .bind(tournament_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Offline result not found"))?;

        let match_row = sqlx::query_as::<_, TournamentMatchResultRow>(
            r#"SELECT status, player1_id, player2_id, winner_id,
                      player1_score, player2_score
               FROM tournament_matches
               WHERE id = $1 AND tournament_id = $2
               FOR UPDATE"#,
        )
        .bind(offline.match_id)
        .bind(tournament_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Tournament match not found"))?;

        let payload = offline.payload_json.0;
        let online_status = match_row.status.clone();
        let report = if offline.status == "reconciled" {
            OfflineMatchResultReconciliation {
                status: "already_reconciled".to_string(),
                result_id,
                match_id: offline.match_id,
                online_status,
                conflict_reason: None,
            }
        } else if offline.status == "conflict" {
            OfflineMatchResultReconciliation {
                status: "conflict".to_string(),
                result_id,
                match_id: offline.match_id,
                online_status,
                conflict_reason: offline.conflict_reason,
            }
        } else if online_status == "completed" {
            let matches_online = match_row.winner_id == payload.winner_id
                && match_row.player1_score == Some(payload.player1_score)
                && match_row.player2_score == Some(payload.player2_score);
            if matches_online {
                mark_offline_reconciled(&mut tx, offline.id).await?;
                self.audit_in_tx(
                    &mut tx,
                    actor_id,
                    "offline_result_reconciled",
                    "offline_match_result",
                    offline.id,
                    serde_json::json!({
                        "result_id": result_id,
                        "match_id": offline.match_id,
                        "outcome": "already_matches",
                    }),
                )
                .await?;
                OfflineMatchResultReconciliation {
                    status: "reconciled".to_string(),
                    result_id,
                    match_id: offline.match_id,
                    online_status,
                    conflict_reason: None,
                }
            } else {
                let reason = "Online completed result conflicts with the signed local result";
                mark_offline_conflict(&mut tx, offline.id, reason).await?;
                self.audit_in_tx(
                    &mut tx,
                    actor_id,
                    "offline_result_conflict",
                    "offline_match_result",
                    offline.id,
                    serde_json::json!({
                        "result_id": result_id,
                        "match_id": offline.match_id,
                        "reason": reason,
                    }),
                )
                .await?;
                OfflineMatchResultReconciliation {
                    status: "conflict".to_string(),
                    result_id,
                    match_id: offline.match_id,
                    online_status,
                    conflict_reason: Some(reason.to_string()),
                }
            }
        } else if matches!(
            online_status.as_str(),
            "pending" | "scheduled" | "in_progress"
        ) {
            let winner_is_participant = payload.winner_id.is_none()
                || payload.winner_id == match_row.player1_id
                || payload.winner_id == match_row.player2_id;
            if !winner_is_participant {
                let reason = "Signed winner is not a participant in the online match";
                mark_offline_conflict(&mut tx, offline.id, reason).await?;
                self.audit_in_tx(
                    &mut tx,
                    actor_id,
                    "offline_result_conflict",
                    "offline_match_result",
                    offline.id,
                    serde_json::json!({
                        "result_id": result_id,
                        "match_id": offline.match_id,
                        "reason": reason,
                    }),
                )
                .await?;
                OfflineMatchResultReconciliation {
                    status: "conflict".to_string(),
                    result_id,
                    match_id: offline.match_id,
                    online_status,
                    conflict_reason: Some(reason.to_string()),
                }
            } else {
                sqlx::query(
                    r#"UPDATE tournament_matches
                       SET winner_id = $1, player1_score = $2, player2_score = $3,
                           status = 'completed', completed_at = $4, updated_at = NOW()
                       WHERE id = $5 AND tournament_id = $6"#,
                )
                .bind(payload.winner_id)
                .bind(payload.player1_score)
                .bind(payload.player2_score)
                .bind(payload.captured_at)
                .bind(offline.match_id)
                .bind(tournament_id)
                .execute(&mut *tx)
                .await
                .map_err(ApiError::database_error)?;

                mark_offline_reconciled(&mut tx, offline.id).await?;
                self.audit_in_tx(
                    &mut tx,
                    actor_id,
                    "offline_result_reconciled",
                    "offline_match_result",
                    offline.id,
                    serde_json::json!({
                        "result_id": result_id,
                        "match_id": offline.match_id,
                        "outcome": "applied",
                    }),
                )
                .await?;
                OfflineMatchResultReconciliation {
                    status: "reconciled".to_string(),
                    result_id,
                    match_id: offline.match_id,
                    online_status,
                    conflict_reason: None,
                }
            }
        } else {
            let reason =
                format!("Online match status '{online_status}' cannot accept an offline result");
            mark_offline_conflict(&mut tx, offline.id, &reason).await?;
            self.audit_in_tx(
                &mut tx,
                actor_id,
                "offline_result_conflict",
                "offline_match_result",
                offline.id,
                serde_json::json!({
                    "result_id": result_id,
                    "match_id": offline.match_id,
                    "reason": reason,
                }),
            )
            .await?;
            OfflineMatchResultReconciliation {
                status: "conflict".to_string(),
                result_id,
                match_id: offline.match_id,
                online_status,
                conflict_reason: Some(reason),
            }
        };

        tx.commit().await.map_err(ApiError::database_error)?;
        Ok(report)
    }

    pub async fn get_operations_report(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        stalled_after_minutes: i32,
    ) -> Result<TournamentOperationsReport, ApiError> {
        let stalled_after_minutes = stalled_after_minutes.clamp(5, 1_440);
        let mut tx = self
            .db_pool
            .begin()
            .await
            .map_err(ApiError::database_error)?;

        let stalled_rows = if is_admin {
            sqlx::query_as::<_, StalledRoundRow>(
                r#"SELECT tr.tournament_id, tr.id AS round_id, tr.round_number,
                          tr.status, tr.updated_at
                   FROM tournament_rounds tr
                   JOIN tournaments t ON t.id = tr.tournament_id
                   WHERE tr.status = 'in_progress'
                     AND tr.updated_at < NOW() - ($1 * INTERVAL '1 minute')
                   ORDER BY tr.updated_at ASC"#,
            )
            .bind(stalled_after_minutes)
            .fetch_all(&mut *tx)
            .await
        } else {
            sqlx::query_as::<_, StalledRoundRow>(
                r#"SELECT tr.tournament_id, tr.id AS round_id, tr.round_number,
                          tr.status, tr.updated_at
                   FROM tournament_rounds tr
                   JOIN tournaments t ON t.id = tr.tournament_id
                   WHERE t.created_by = $1
                     AND tr.status = 'in_progress'
                     AND tr.updated_at < NOW() - ($2 * INTERVAL '1 minute')
                   ORDER BY tr.updated_at ASC"#,
            )
            .bind(actor_id)
            .bind(stalled_after_minutes)
            .fetch_all(&mut *tx)
            .await
        }
        .map_err(ApiError::database_error)?;

        let unassigned_rows = if is_admin {
            sqlx::query_as::<_, UnassignedMatchRow>(
                r#"SELECT tm.tournament_id, tm.id AS match_id, tm.round_id,
                          tm.match_number, tm.status, tm.player1_id, tm.player2_id
                   FROM tournament_matches tm
                   JOIN tournaments t ON t.id = tm.tournament_id
                   WHERE tm.status IN ('pending', 'scheduled')
                     AND (tm.player1_id IS NULL OR tm.player2_id IS NULL)
                   ORDER BY tm.created_at ASC"#,
            )
            .fetch_all(&mut *tx)
            .await
        } else {
            sqlx::query_as::<_, UnassignedMatchRow>(
                r#"SELECT tm.tournament_id, tm.id AS match_id, tm.round_id,
                          tm.match_number, tm.status, tm.player1_id, tm.player2_id
                   FROM tournament_matches tm
                   JOIN tournaments t ON t.id = tm.tournament_id
                   WHERE t.created_by = $1
                     AND tm.status IN ('pending', 'scheduled')
                     AND (tm.player1_id IS NULL OR tm.player2_id IS NULL)
                   ORDER BY tm.created_at ASC"#,
            )
            .bind(actor_id)
            .fetch_all(&mut *tx)
            .await
        }
        .map_err(ApiError::database_error)?;

        let expired_rows = if is_admin {
            sqlx::query_as::<_, ExpiredReservationRow>(
                r#"SELECT pr.tournament_id, pr.player_id, pr.status, pr.expires_at
                   FROM payment_reservations pr
                   JOIN tournaments t ON t.id = pr.tournament_id
                   WHERE pr.status = 'reserved' AND pr.expires_at <= NOW()
                   ORDER BY pr.expires_at ASC"#,
            )
            .fetch_all(&mut *tx)
            .await
        } else {
            sqlx::query_as::<_, ExpiredReservationRow>(
                r#"SELECT pr.tournament_id, pr.player_id, pr.status, pr.expires_at
                   FROM payment_reservations pr
                   JOIN tournaments t ON t.id = pr.tournament_id
                   WHERE t.created_by = $1
                     AND pr.status = 'reserved'
                     AND pr.expires_at <= NOW()
                   ORDER BY pr.expires_at ASC"#,
            )
            .bind(actor_id)
            .fetch_all(&mut *tx)
            .await
        }
        .map_err(ApiError::database_error)?;

        let dispute_rows = if is_admin {
            sqlx::query_as::<_, PendingDisputeRow>(
                r#"SELECT md.id AS dispute_id, md.match_id,
                          md.disputing_player_id, md.reason, md.status, md.created_at
                   FROM match_disputes md
                   JOIN matches m ON m.id = md.match_id
                   JOIN tournaments t ON t.id = m.tournament_id
                   WHERE md.status = 0
                   ORDER BY md.created_at ASC"#,
            )
            .fetch_all(&mut *tx)
            .await
        } else {
            sqlx::query_as::<_, PendingDisputeRow>(
                r#"SELECT md.id AS dispute_id, md.match_id,
                          md.disputing_player_id, md.reason, md.status, md.created_at
                   FROM match_disputes md
                   JOIN matches m ON m.id = md.match_id
                   JOIN tournaments t ON t.id = m.tournament_id
                   WHERE t.created_by = $1 AND md.status = 0
                   ORDER BY md.created_at ASC"#,
            )
            .bind(actor_id)
            .fetch_all(&mut *tx)
            .await
        }
        .map_err(ApiError::database_error)?;

        let stalled_rounds = stalled_rows
            .into_iter()
            .map(|row| StalledRound {
                tournament_id: row.tournament_id,
                round_id: row.round_id,
                round_number: row.round_number,
                status: row.status,
                updated_at: row.updated_at,
                corrective_link: format!("/api/tournaments/{}/advance", row.tournament_id),
            })
            .collect::<Vec<_>>();
        let unassigned_matches = unassigned_rows
            .into_iter()
            .map(|row| UnassignedMatch {
                tournament_id: row.tournament_id,
                match_id: row.match_id,
                round_id: row.round_id,
                match_number: row.match_number,
                status: row.status,
                player1_id: row.player1_id,
                player2_id: row.player2_id,
                corrective_link: format!("/tournaments/{}/bracket", row.tournament_id),
            })
            .collect::<Vec<_>>();
        let expired_reservations = expired_rows
            .into_iter()
            .map(|row| ExpiredReservation {
                tournament_id: row.tournament_id,
                player_id: row.player_id,
                status: row.status,
                expires_at: row.expires_at,
                corrective_link: format!("/api/tournaments/{}/register", row.tournament_id),
            })
            .collect::<Vec<_>>();
        let pending_disputes = dispute_rows
            .into_iter()
            .map(|row| PendingDispute {
                dispute_id: row.dispute_id,
                match_id: row.match_id,
                disputing_player_id: row.disputing_player_id,
                reason: row.reason,
                status: row.status,
                created_at: row.created_at,
                corrective_link: format!("/api/disputes/{}", row.dispute_id),
            })
            .collect::<Vec<_>>();

        self.audit_in_tx(
            &mut tx,
            actor_id,
            "operations_viewed",
            "tournament_operations",
            Uuid::new_v4(),
            serde_json::json!({
                "is_admin": is_admin,
                "stalled_after_minutes": stalled_after_minutes,
                "stalled_rounds": stalled_rounds.len(),
                "unassigned_matches": unassigned_matches.len(),
                "expired_reservations": expired_reservations.len(),
                "pending_disputes": pending_disputes.len(),
            }),
        )
        .await?;

        tx.commit().await.map_err(ApiError::database_error)?;

        Ok(TournamentOperationsReport {
            generated_at: Utc::now(),
            stalled_after_minutes,
            stalled_rounds,
            unassigned_matches,
            expired_reservations,
            pending_disputes,
        })
    }

    async fn get_template(&self, template_id: Uuid) -> Result<TournamentTemplate, ApiError> {
        let row = sqlx::query_as::<_, TemplateRow>(
            r#"SELECT id, owner_id, name, current_version, created_at, updated_at
               FROM tournament_templates WHERE id = $1"#,
        )
        .bind(template_id)
        .fetch_optional(&self.db_pool)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Template not found"))?;

        Ok(template_from_row(row))
    }

    async fn get_template_for_update(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        template_id: Uuid,
    ) -> Result<TournamentTemplate, ApiError> {
        let row = sqlx::query_as::<_, TemplateRow>(
            r#"SELECT id, owner_id, name, current_version, created_at, updated_at
               FROM tournament_templates WHERE id = $1 FOR UPDATE"#,
        )
        .bind(template_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Template not found"))?;

        Ok(template_from_row(row))
    }

    async fn get_template_version(
        &self,
        template_id: Uuid,
        version: i32,
    ) -> Result<TournamentTemplateVersion, ApiError> {
        let row = sqlx::query_as::<_, TemplateVersionRow>(
            r#"SELECT id, template_id, version, rules_json, immutable_hash,
                      changed_fields, created_at
               FROM tournament_template_versions
               WHERE template_id = $1 AND version = $2"#,
        )
        .bind(template_id)
        .bind(version)
        .fetch_optional(&self.db_pool)
        .await
        .map_err(ApiError::database_error)?
        .ok_or_else(|| ApiError::not_found("Template version not found"))?;

        Ok(template_version_from_row(row))
    }

    fn ensure_owner(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        template: &TournamentTemplate,
    ) -> Result<(), ApiError> {
        if !is_admin && actor_id != template.owner_id {
            return Err(ApiError::forbidden("Template belongs to another organizer"));
        }
        Ok(())
    }

    async fn ensure_tournament_manager(
        &self,
        actor_id: Uuid,
        is_admin: bool,
        tournament_id: Uuid,
    ) -> Result<(), ApiError> {
        if is_admin {
            return Ok(());
        }

        let owner_id = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT created_by FROM tournaments WHERE id = $1",
        )
        .bind(tournament_id)
        .fetch_optional(&self.db_pool)
        .await
        .map_err(ApiError::database_error)?
        .flatten()
        .ok_or_else(|| ApiError::not_found("Tournament not found"))?;

        if owner_id != actor_id {
            return Err(ApiError::forbidden(
                "Tournament belongs to another organizer",
            ));
        }
        Ok(())
    }

    fn validate_request(&self, request: &CreateTournamentRequest) -> Result<(), ApiError> {
        if request.name.trim().is_empty() {
            return Err(ApiError::bad_request("Tournament name is required"));
        }
        if request.game.trim().is_empty() {
            return Err(ApiError::bad_request("Tournament game is required"));
        }
        if request.max_participants < 2 {
            return Err(ApiError::bad_request(
                "Tournament must have at least 2 participants",
            ));
        }
        if request.entry_fee < 0 {
            return Err(ApiError::bad_request("Entry fee cannot be negative"));
        }
        if request.start_time <= Utc::now() {
            return Err(ApiError::bad_request("Start time must be in the future"));
        }
        if request.registration_deadline >= request.start_time {
            return Err(ApiError::bad_request(
                "Registration deadline must be before start time",
            ));
        }
        request.parse_timezone().map_err(ApiError::bad_request)?;
        Ok(())
    }

    async fn audit_in_tx(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        actor_id: Uuid,
        action: &str,
        entity_type: &str,
        entity_id: Uuid,
        details: Value,
    ) -> Result<(), ApiError> {
        sqlx::query(
            r#"INSERT INTO tournament_operations_audit
               (id, actor_id, action, entity_type, entity_id, details, created_at)
               VALUES ($1, $2, $3, $4, $5, $6, NOW())"#,
        )
        .bind(Uuid::new_v4())
        .bind(actor_id)
        .bind(action)
        .bind(entity_type)
        .bind(entity_id)
        .bind(Json(details))
        .execute(&mut **tx)
        .await
        .map_err(ApiError::database_error)?;
        Ok(())
    }
}

fn template_from_row(row: TemplateRow) -> TournamentTemplate {
    TournamentTemplate {
        id: row.id,
        owner_id: row.owner_id,
        name: row.name,
        current_version: row.current_version,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn template_version_from_row(row: TemplateVersionRow) -> TournamentTemplateVersion {
    TournamentTemplateVersion {
        id: row.id,
        template_id: row.template_id,
        version: row.version,
        rules: row.rules_json.0,
        immutable_hash: row.immutable_hash,
        changed_fields: row.changed_fields.0,
        created_at: row.created_at,
    }
}

fn offline_result_from_row(row: OfflineResultRow) -> OfflineMatchResult {
    OfflineMatchResult {
        id: row.id,
        result_id: row.result_id,
        tournament_id: row.tournament_id,
        match_id: row.match_id,
        payload: row.payload_json.0,
        public_key: row.public_key,
        signature: row.signature,
        status: row.status,
        conflict_reason: row.conflict_reason,
        reconciled_at: row.reconciled_at,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn verify_result_signature(request: &OfflineMatchResultRequest) -> Result<(), ApiError> {
    let payload = serde_json::to_vec(&request.payload)
        .map_err(|error| ApiError::internal_error(error.to_string()))?;
    let public_key_bytes = STANDARD
        .decode(&request.public_key)
        .map_err(|_| ApiError::bad_request("Invalid base64 public key"))?;
    let public_key_array: [u8; 32] = public_key_bytes
        .try_into()
        .map_err(|_| ApiError::bad_request("Ed25519 public key must be 32 bytes"))?;
    let signature_bytes = STANDARD
        .decode(&request.signature)
        .map_err(|_| ApiError::bad_request("Invalid base64 signature"))?;
    let signature_array: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| ApiError::bad_request("Ed25519 signature must be 64 bytes"))?;

    let verifying_key = VerifyingKey::from_bytes(&public_key_array)
        .map_err(|_| ApiError::bad_request("Invalid Ed25519 public key"))?;
    let signature = Signature::from_bytes(&signature_array);
    verifying_key
        .verify_strict(&payload, &signature)
        .map_err(|_| ApiError::bad_request("Offline result signature is invalid"))?;
    Ok(())
}

async fn mark_offline_reconciled(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    offline_id: Uuid,
) -> Result<(), ApiError> {
    sqlx::query(
        r#"UPDATE offline_match_results
               SET status = 'reconciled', reconciled_at = NOW(), updated_at = NOW()
               WHERE id = $1"#,
    )
    .bind(offline_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::database_error)?;
    Ok(())
}

async fn mark_offline_conflict(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    offline_id: Uuid,
    reason: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        r#"UPDATE offline_match_results
               SET status = 'conflict', conflict_reason = $1, updated_at = NOW()
               WHERE id = $2"#,
    )
    .bind(reason)
    .bind(offline_id)
    .execute(&mut **tx)
    .await
    .map_err(ApiError::database_error)?;
    Ok(())
}

fn hash_json(value: &Value) -> Result<String, ApiError> {
    let bytes =
        serde_json::to_vec(value).map_err(|error| ApiError::internal_error(error.to_string()))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn diff_json(previous: &Value, current: &Value) -> Vec<String> {
    let mut fields = Vec::new();
    diff_json_at("rules", previous, current, &mut fields);
    fields.sort();
    fields.dedup();
    fields
}

fn diff_json_at(path: &str, previous: &Value, current: &Value, fields: &mut Vec<String>) {
    if previous == current {
        return;
    }

    match (previous, current) {
        (Value::Object(previous), Value::Object(current)) => {
            let mut keys = previous.keys().chain(current.keys()).collect::<Vec<_>>();
            keys.sort();
            keys.dedup();
            for key in keys {
                let previous_value = previous.get(key).unwrap_or(&Value::Null);
                let current_value = current.get(key).unwrap_or(&Value::Null);
                diff_json_at(
                    &format!("{path}.{key}"),
                    previous_value,
                    current_value,
                    fields,
                );
            }
        }
        _ => fields.push(path.to_string()),
    }
}

fn ensure_changes_reviewed(
    changed_fields: &[String],
    reviewed_changes: &[String],
) -> Result<(), ApiError> {
    let mut expected = changed_fields.to_vec();
    expected.sort();
    expected.dedup();
    let mut reviewed = reviewed_changes.to_vec();
    reviewed.sort();
    reviewed.dedup();

    if expected != reviewed {
        return Err(ApiError::bad_request(format!(
            "Reviewed changes must exactly match changed fields: expected {:?}, received {:?}",
            expected, reviewed
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;

    use super::*;

    fn signed_request() -> OfflineMatchResultRequest {
        let payload = OfflineMatchResultPayload {
            result_id: Uuid::new_v4(),
            tournament_id: Uuid::new_v4(),
            match_id: Uuid::new_v4(),
            winner_id: Some(Uuid::new_v4()),
            player1_score: 3,
            player2_score: 1,
            captured_at: Utc::now(),
        };
        let signing_key = SigningKey::generate(&mut OsRng);
        let payload_bytes = serde_json::to_vec(&payload).expect("payload serializes");
        let signature = signing_key.sign(&payload_bytes);
        OfflineMatchResultRequest {
            payload,
            public_key: STANDARD.encode(signing_key.verifying_key().to_bytes()),
            signature: STANDARD.encode(signature.to_bytes()),
        }
    }

    #[test]
    fn verifies_signed_offline_result() {
        let request = signed_request();
        assert!(verify_result_signature(&request).is_ok());
    }

    #[test]
    fn rejects_tampered_offline_result() {
        let mut request = signed_request();
        request.payload.player1_score += 1;
        assert!(verify_result_signature(&request).is_err());
    }
}
