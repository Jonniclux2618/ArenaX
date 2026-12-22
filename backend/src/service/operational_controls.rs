use crate::{
    api_error::ApiError,
    db::DbPool,
    models::operational_control::{
        OperationalControl, OperationalControlAudit, OperationalControlKey,
        OperationalControlStatus, SetOperationalControlRequest,
    },
};
use chrono::{DateTime, Utc};
use tracing::info;
use uuid::Uuid;

#[derive(Clone)]
pub struct OperationalControlService {
    pool: DbPool,
}

impl OperationalControlService {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn list(&self) -> Result<Vec<OperationalControlStatus>, ApiError> {
        let rows = sqlx::query_as::<_, OperationalControl>(
            r#"
            SELECT control_key, blocked, reason, expires_at, created_by, updated_by, version, created_at, updated_at
            FROM operational_controls
            ORDER BY control_key
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(ApiError::database_error)?;

        let mut out: Vec<OperationalControlStatus> =
            rows.into_iter().map(Self::to_status).collect();
        // Ensure all known keys are represented (read-safe defaults).
        for key in OperationalControlKey::all() {
            if !out.iter().any(|c| c.control_key == key.as_str()) {
                out.push(OperationalControlStatus {
                    control_key: key.as_str().to_string(),
                    blocked: false,
                    reason: None,
                    expires_at: None,
                    updated_at: Utc::now(),
                    version: 0,
                });
            }
        }
        out.sort_by(|a, b| a.control_key.cmp(&b.control_key));
        Ok(out)
    }

    pub async fn get_status(
        &self,
        key: OperationalControlKey,
    ) -> Result<OperationalControlStatus, ApiError> {
        let row = sqlx::query_as::<_, OperationalControl>(
            r#"
            SELECT control_key, blocked, reason, expires_at, created_by, updated_by, version, created_at, updated_at
            FROM operational_controls
            WHERE control_key = $1
            "#,
        )
        .bind(key.as_str())
        .fetch_optional(&self.pool)
        .await
        .map_err(ApiError::database_error)?;

        Ok(row
            .map(Self::to_status)
            .unwrap_or(OperationalControlStatus {
                control_key: key.as_str().to_string(),
                blocked: false,
                reason: None,
                expires_at: None,
                updated_at: Utc::now(),
                version: 0,
            }))
    }

    /// Returns an ApiError::ServiceUnavailable when the control is actively blocking.
    /// Expired blocks are treated as inactive (auto-expiry) but not mutated implicitly on read.
    pub async fn assert_not_blocked(&self, key: OperationalControlKey) -> Result<(), ApiError> {
        let status = self.get_status(key).await?;
        if Self::is_active_block(&status, Utc::now()) {
            let reason = status
                .reason
                .unwrap_or_else(|| "temporarily disabled by operator".to_string());
            return Err(ApiError::ServiceUnavailable(format!(
                "{} is temporarily disabled: {}{}",
                key.as_str(),
                reason,
                status
                    .expires_at
                    .map(|e| format!(" (expires at {})", e.to_rfc3339()))
                    .unwrap_or_default()
            )));
        }
        Ok(())
    }

    pub async fn set(
        &self,
        key: OperationalControlKey,
        actor_id: Uuid,
        req: SetOperationalControlRequest,
    ) -> Result<OperationalControlStatus, ApiError> {
        let now = Utc::now();
        self.validate_request(&req, now)?;

        let mut tx = self.pool.begin().await.map_err(ApiError::database_error)?;

        let existing = sqlx::query_as::<_, OperationalControl>(
            r#"
            SELECT control_key, blocked, reason, expires_at, created_by, updated_by, version, created_at, updated_at
            FROM operational_controls
            WHERE control_key = $1
            FOR UPDATE
            "#,
        )
        .bind(key.as_str())
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        let (prev_blocked, prev_expires) = existing
            .as_ref()
            .map(|e| (Some(e.blocked), e.expires_at))
            .unwrap_or((None, None));

        let row = sqlx::query_as::<_, OperationalControl>(
            r#"
            INSERT INTO operational_controls
                (control_key, blocked, reason, expires_at, created_by, updated_by, version, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $5, 1, $6, $6)
            ON CONFLICT (control_key) DO UPDATE SET
                blocked = EXCLUDED.blocked,
                reason = EXCLUDED.reason,
                expires_at = EXCLUDED.expires_at,
                updated_by = EXCLUDED.updated_by,
                version = operational_controls.version + 1,
                updated_at = EXCLUDED.updated_at
            RETURNING control_key, blocked, reason, expires_at, created_by, updated_by, version, created_at, updated_at
            "#,
        )
        .bind(key.as_str())
        .bind(req.blocked)
        .bind(req.reason.clone().map(|r| r.trim().to_string()).filter(|r| !r.is_empty()))
        .bind(req.expires_at)
        .bind(actor_id)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        let action = if req.blocked { "blocked" } else { "unblocked" };
        sqlx::query(
            r#"
            INSERT INTO operational_control_audit
                (id, control_key, previous_blocked, new_blocked, previous_expires_at, new_expires_at, reason, actor_id, action, request_id, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(key.as_str())
        .bind(prev_blocked)
        .bind(req.blocked)
        .bind(prev_expires)
        .bind(req.expires_at)
        .bind(req.reason.clone())
        .bind(actor_id)
        .bind(action)
        .bind(req.request_id.clone())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(ApiError::database_error)?;

        tx.commit().await.map_err(ApiError::database_error)?;

        info!(
            control_key = key.as_str(),
            blocked = req.blocked,
            actor_id = %actor_id,
            request_id = ?req.request_id,
            "Operational control updated"
        );

        Ok(Self::to_status(row))
    }

    pub async fn list_audit(
        &self,
        key: OperationalControlKey,
        limit: i64,
    ) -> Result<Vec<OperationalControlAudit>, ApiError> {
        let limit = limit.clamp(1, 200);
        let rows = sqlx::query_as::<_, OperationalControlAudit>(
            r#"
            SELECT id, control_key, previous_blocked, new_blocked, previous_expires_at, new_expires_at, reason, actor_id, action, request_id, created_at
            FROM operational_control_audit
            WHERE control_key = $1
            ORDER BY created_at DESC
            LIMIT $2
            "#,
        )
        .bind(key.as_str())
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(ApiError::database_error)?;
        Ok(rows)
    }

    fn validate_request(
        &self,
        req: &SetOperationalControlRequest,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        if req.blocked {
            let reason = req.reason.as_deref().unwrap_or("").trim();
            if reason.is_empty() {
                return Err(ApiError::bad_request(
                    "reason is required when blocking a control",
                ));
            }
            if reason.len() > 500 {
                return Err(ApiError::bad_request(
                    "reason must be 500 characters or fewer",
                ));
            }
            if let Some(expires_at) = req.expires_at {
                if expires_at <= now {
                    return Err(ApiError::bad_request("expires_at must be in the future"));
                }
            }
        } else if let Some(reason) = req.reason.as_deref() {
            if reason.len() > 500 {
                return Err(ApiError::bad_request(
                    "reason must be 500 characters or fewer",
                ));
            }
        }
        if let Some(request_id) = req.request_id.as_deref() {
            if request_id.len() > 128 {
                return Err(ApiError::bad_request(
                    "request_id must be 128 characters or fewer",
                ));
            }
        }
        Ok(())
    }

    fn is_active_block(status: &OperationalControlStatus, now: DateTime<Utc>) -> bool {
        if !status.blocked {
            return false;
        }
        match status.expires_at {
            Some(expires_at) => expires_at > now,
            None => true,
        }
    }

    fn to_status(row: OperationalControl) -> OperationalControlStatus {
        OperationalControlStatus {
            control_key: row.control_key,
            blocked: row.blocked,
            reason: row.reason,
            expires_at: row.expires_at,
            updated_at: row.updated_at,
            version: row.version,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> OperationalControlService {
        // Pool is not used by pure validation/status tests.
        // Use lazy pool with invalid URL is avoided by not calling DB methods.
        // For pure functions we construct via a dummy pool using sqlx::postgres::PgPoolOptions.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://user:pass@localhost/db")
            .expect("lazy pool");
        OperationalControlService::new(pool)
    }

    #[test]
    fn active_block_respects_expiry() {
        let now = Utc::now();
        let active = OperationalControlStatus {
            control_key: "payments".to_string(),
            blocked: true,
            reason: Some("incident".into()),
            expires_at: Some(now + chrono::Duration::minutes(5)),
            updated_at: now,
            version: 1,
        };
        let expired = OperationalControlStatus {
            expires_at: Some(now - chrono::Duration::minutes(1)),
            ..active.clone()
        };
        let cleared = OperationalControlStatus {
            blocked: false,
            ..active.clone()
        };
        assert!(OperationalControlService::is_active_block(&active, now));
        assert!(!OperationalControlService::is_active_block(&expired, now));
        assert!(!OperationalControlService::is_active_block(&cleared, now));
    }

    #[test]
    fn validate_block_requires_reason_and_future_expiry() {
        let svc = svc();
        let now = Utc::now();
        let missing_reason = SetOperationalControlRequest {
            blocked: true,
            reason: Some("   ".into()),
            expires_at: None,
            request_id: None,
        };
        assert!(svc.validate_request(&missing_reason, now).is_err());

        let past = SetOperationalControlRequest {
            blocked: true,
            reason: Some("incident".into()),
            expires_at: Some(now - chrono::Duration::seconds(1)),
            request_id: None,
        };
        assert!(svc.validate_request(&past, now).is_err());

        let ok = SetOperationalControlRequest {
            blocked: true,
            reason: Some("incident".into()),
            expires_at: Some(now + chrono::Duration::minutes(10)),
            request_id: Some("req-1".into()),
        };
        assert!(svc.validate_request(&ok, now).is_ok());
    }

    #[test]
    fn validate_unblock_allows_missing_reason() {
        let svc = svc();
        let now = Utc::now();
        let ok = SetOperationalControlRequest {
            blocked: false,
            reason: None,
            expires_at: None,
            request_id: None,
        };
        assert!(svc.validate_request(&ok, now).is_ok());
    }
}
