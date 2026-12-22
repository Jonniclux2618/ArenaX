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

const CONTROL_COLUMNS: &str = "control_key, blocked, reason, expires_at, capacity_percent, created_by, updated_by, version, created_at, updated_at";
const AUDIT_COLUMNS: &str = "id, control_key, previous_blocked, new_blocked, previous_expires_at, new_expires_at, previous_capacity_percent, new_capacity_percent, reason, actor_id, action, request_id, created_at";

#[derive(Clone)]
pub struct OperationalControlService {
    pool: DbPool,
}

impl OperationalControlService {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn list(&self) -> Result<Vec<OperationalControlStatus>, ApiError> {
        let query =
            format!("SELECT {CONTROL_COLUMNS} FROM operational_controls ORDER BY control_key");
        let rows = sqlx::query_as::<_, OperationalControl>(&query)
            .fetch_all(&self.pool)
            .await
            .map_err(ApiError::database_error)?;

        let mut out: Vec<OperationalControlStatus> =
            rows.into_iter().map(Self::to_status).collect();
        for key in OperationalControlKey::all() {
            if !out.iter().any(|c| c.control_key == key.as_str()) {
                out.push(Self::default_status(key));
            }
        }
        out.sort_by(|a, b| a.control_key.cmp(&b.control_key));
        Ok(out)
    }

    pub async fn get_status(
        &self,
        key: OperationalControlKey,
    ) -> Result<OperationalControlStatus, ApiError> {
        let query =
            format!("SELECT {CONTROL_COLUMNS} FROM operational_controls WHERE control_key = $1");
        let row = sqlx::query_as::<_, OperationalControl>(&query)
            .bind(key.as_str())
            .fetch_optional(&self.pool)
            .await
            .map_err(ApiError::database_error)?;

        Ok(row
            .map(Self::to_status)
            .unwrap_or_else(|| Self::default_status(key)))
    }

    /// Returns an ApiError::ServiceUnavailable when the control is actively blocking,
    /// including when capacity reaches 100% (capacity-aware maintenance mode).
    /// Expired blocks are treated as inactive (auto-expiry) but not mutated implicitly on read.
    pub async fn assert_not_blocked(&self, key: OperationalControlKey) -> Result<(), ApiError> {
        let status = self.get_status(key).await?;
        if Self::is_active_block(&status, Utc::now()) {
            let reason = status
                .reason
                .clone()
                .unwrap_or_else(|| "temporarily disabled by operator".to_string());
            let capacity = status
                .capacity_percent
                .filter(|_| status.capacity_exhausted())
                .map(|p| format!(" (capacity exhausted: {}%)", p))
                .unwrap_or_default();
            return Err(ApiError::ServiceUnavailable(format!(
                "{} is temporarily disabled: {}{}{}",
                key.as_str(),
                reason,
                capacity,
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

        let select_sql = format!(
            "SELECT {CONTROL_COLUMNS} FROM operational_controls WHERE control_key = $1 FOR UPDATE"
        );
        let existing = sqlx::query_as::<_, OperationalControl>(&select_sql)
            .bind(key.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        let (prev_blocked, prev_expires, prev_capacity) = existing
            .as_ref()
            .map(|e| (Some(e.blocked), e.expires_at, e.capacity_percent))
            .unwrap_or((None, None, None));

        let upsert_sql = format!(
            r#"
            INSERT INTO operational_controls
                (control_key, blocked, reason, expires_at, capacity_percent, created_by, updated_by, version, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $6, 1, $7, $7)
            ON CONFLICT (control_key) DO UPDATE SET
                blocked = EXCLUDED.blocked,
                reason = EXCLUDED.reason,
                expires_at = EXCLUDED.expires_at,
                capacity_percent = EXCLUDED.capacity_percent,
                updated_by = EXCLUDED.updated_by,
                version = operational_controls.version + 1,
                updated_at = EXCLUDED.updated_at
            RETURNING {CONTROL_COLUMNS}
            "#
        );
        let row = sqlx::query_as::<_, OperationalControl>(&upsert_sql)
            .bind(key.as_str())
            .bind(req.blocked)
            .bind(
                req.reason
                    .clone()
                    .map(|r| r.trim().to_string())
                    .filter(|r| !r.is_empty()),
            )
            .bind(req.expires_at)
            .bind(req.capacity_percent)
            .bind(actor_id)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(ApiError::database_error)?;

        let action = if req.blocked {
            "blocked"
        } else if req.capacity_percent == Some(100) {
            "capacity_maintenance"
        } else {
            "unblocked"
        };
        let audit_sql = format!(
            r#"
            INSERT INTO operational_control_audit
                ({AUDIT_COLUMNS})
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
            "#
        );
        sqlx::query(&audit_sql)
            .bind(Uuid::new_v4())
            .bind(key.as_str())
            .bind(prev_blocked)
            .bind(req.blocked)
            .bind(prev_expires)
            .bind(req.expires_at)
            .bind(prev_capacity)
            .bind(req.capacity_percent)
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
            capacity_percent = ?req.capacity_percent,
            action,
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
        let query = format!(
            "SELECT {AUDIT_COLUMNS} FROM operational_control_audit WHERE control_key = $1 ORDER BY created_at DESC LIMIT $2"
        );
        let rows = sqlx::query_as::<_, OperationalControlAudit>(&query)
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
        if let Some(capacity) = req.capacity_percent {
            if !(0..=100).contains(&capacity) {
                return Err(ApiError::bad_request(
                    "capacity_percent must be between 0 and 100",
                ));
            }
        }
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
            return status.capacity_exhausted();
        }
        match status.expires_at {
            Some(expires_at) => expires_at > now,
            None => true,
        }
    }

    fn default_status(key: OperationalControlKey) -> OperationalControlStatus {
        OperationalControlStatus {
            control_key: key.as_str().to_string(),
            blocked: false,
            maintenance_mode: false,
            reason: None,
            expires_at: None,
            capacity_percent: None,
            updated_at: Utc::now(),
            version: 0,
        }
    }

    fn to_status(row: OperationalControl) -> OperationalControlStatus {
        let maintenance_mode = Self::is_active_block(
            &OperationalControlStatus {
                control_key: row.control_key.clone(),
                blocked: row.blocked,
                maintenance_mode: false,
                reason: row.reason.clone(),
                expires_at: row.expires_at,
                capacity_percent: row.capacity_percent,
                updated_at: row.updated_at,
                version: row.version,
            },
            Utc::now(),
        );
        OperationalControlStatus {
            control_key: row.control_key,
            blocked: row.blocked,
            maintenance_mode,
            reason: row.reason,
            expires_at: row.expires_at,
            capacity_percent: row.capacity_percent,
            updated_at: row.updated_at,
            version: row.version,
        }
    }
}

trait CapacityExhausted {
    fn capacity_exhausted(&self) -> bool;
}

impl CapacityExhausted for OperationalControlStatus {
    fn capacity_exhausted(&self) -> bool {
        self.capacity_percent.map(|p| p >= 100).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svc() -> OperationalControlService {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://user:pass@localhost/db")
            .expect("lazy pool");
        OperationalControlService::new(pool)
    }

    fn status() -> OperationalControlStatus {
        let now = Utc::now();
        OperationalControlStatus {
            control_key: "payments".to_string(),
            blocked: true,
            maintenance_mode: true,
            reason: Some("incident".into()),
            expires_at: Some(now + chrono::Duration::minutes(5)),
            capacity_percent: None,
            updated_at: now,
            version: 1,
        }
    }

    #[test]
    fn active_block_respects_expiry() {
        let now = Utc::now();
        let active = status();
        let expired = OperationalControlStatus {
            expires_at: Some(now - chrono::Duration::minutes(1)),
            ..active.clone()
        };
        let cleared = OperationalControlStatus {
            blocked: false,
            maintenance_mode: false,
            ..active.clone()
        };
        assert!(OperationalControlService::is_active_block(&active, now));
        assert!(!OperationalControlService::is_active_block(&expired, now));
        assert!(!OperationalControlService::is_active_block(&cleared, now));
    }

    #[test]
    fn capacity_exhaustion_enters_maintenance_mode_at_boundary() {
        let now = Utc::now();
        let saturated = OperationalControlStatus {
            blocked: false,
            capacity_percent: Some(100),
            ..status()
        };
        let near_saturated = OperationalControlStatus {
            blocked: false,
            capacity_percent: Some(99),
            ..status()
        };
        assert!(saturated.capacity_exhausted());
        assert!(OperationalControlService::is_active_block(&saturated, now));
        assert!(!near_saturated.capacity_exhausted());
        assert!(!OperationalControlService::is_active_block(
            &near_saturated,
            now
        ));
    }

    #[test]
    fn validate_block_requires_reason_and_future_expiry() {
        let svc = svc();
        let now = Utc::now();
        let missing_reason = SetOperationalControlRequest {
            blocked: true,
            reason: Some("   ".into()),
            expires_at: None,
            capacity_percent: None,
            request_id: None,
        };
        assert!(svc.validate_request(&missing_reason, now).is_err());

        let past = SetOperationalControlRequest {
            blocked: true,
            reason: Some("incident".into()),
            expires_at: Some(now - chrono::Duration::seconds(1)),
            capacity_percent: None,
            request_id: None,
        };
        assert!(svc.validate_request(&past, now).is_err());

        let ok = SetOperationalControlRequest {
            blocked: true,
            reason: Some("incident".into()),
            expires_at: Some(now + chrono::Duration::minutes(10)),
            capacity_percent: Some(85),
            request_id: Some("req-1".into()),
        };
        assert!(svc.validate_request(&ok, now).is_ok());
    }

    #[test]
    fn validate_capacity_bounds_and_unblock() {
        let svc = svc();
        let now = Utc::now();
        for invalid in [-1, 101] {
            let req = SetOperationalControlRequest {
                blocked: false,
                reason: None,
                expires_at: None,
                capacity_percent: Some(invalid),
                request_id: None,
            };
            assert!(svc.validate_request(&req, now).is_err());
        }
        let ok = SetOperationalControlRequest {
            blocked: false,
            reason: None,
            expires_at: None,
            capacity_percent: Some(40),
            request_id: None,
        };
        assert!(svc.validate_request(&ok, now).is_ok());
    }
}
