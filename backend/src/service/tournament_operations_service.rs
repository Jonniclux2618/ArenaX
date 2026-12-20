use std::sync::Arc;

use chrono::Utc;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::types::Json;
use sqlx::FromRow;
use uuid::Uuid;

use crate::api_error::ApiError;
use crate::db::DbPool;
use crate::models::{
    CreateTournamentRequest, CreateTournamentTemplateRequest,
    CreateTournamentTemplateVersionRequest, PublishTournamentTemplateRequest, TournamentTemplate,
    TournamentTemplatePublication, TournamentTemplateVersion,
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
