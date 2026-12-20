use actix_web::{web, HttpRequest, HttpResponse, Result};
use serde::Deserialize;
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

use crate::api_error::ApiError;
use crate::auth::middleware::ClaimsExt;
use crate::db::DbPool;
use crate::models::{ApiResponse, HistoryCursor, PaginatedResponse, PaginationParams};
use crate::service::email_service::{EmailCategory, EmailService};
use crate::service::notification_service::{
    NewNotification, NotificationChannel, NotificationRow, NotificationService,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateNotificationRequest {
    #[serde(rename = "type")]
    pub typ: Option<String>,
    pub title: String,
    pub message: Option<String>,
    pub link: Option<String>,
    pub link_label: Option<String>,
}

/// Body of `PUT /api/notifications/preferences` (issue #445). Exactly one
/// target is accepted per request — `channel`+`enabled` for a delivery-channel
/// toggle, or `category`+`subscribed` for an email product-category toggle —
/// so a malformed double-target body is rejected with an explicit message
/// instead of being resolved by field order.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateNotificationPreferenceRequest {
    pub channel: Option<String>,
    pub enabled: Option<bool>,
    pub category: Option<String>,
    pub subscribed: Option<bool>,
}

fn notification_to_json(row: NotificationRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.id.to_string(),
        "type": row.typ,
        "title": row.title,
        "message": row.message,
        "link": row.link,
        "linkLabel": row.link_label,
        "read": row.read,
        "createdAt": row.created_at.to_rfc3339()
    })
}

/// Builds the follow-on cursor boundary from a raw keyset-mode row. Rows the
/// SQL layer cannot decode yield `None`, which the caller treats as "no more
/// pages" rather than guessing a boundary.
fn cursor_from_row(row: &sqlx::pg::PgRow) -> Option<HistoryCursor> {
    let created_at: chrono::DateTime<chrono::Utc> = row.try_get("created_at").ok()?;
    let id: Uuid = row.try_get("id").ok()?;
    Some(HistoryCursor {
        created_at_micros: created_at.timestamp_micros(),
        id: id.to_string(),
    })
}

/// Serialises one raw keyset-mode row using the exact field names of
/// [`notification_to_json`], so cursor-mode and page-mode payloads are
/// indistinguishable apart from the extra `nextCursor`.
fn notification_row_to_json(row: &sqlx::pg::PgRow) -> serde_json::Value {
    let id: Uuid = row.try_get("id").unwrap_or_default();
    let created_at: chrono::DateTime<chrono::Utc> =
        row.try_get("created_at").unwrap_or_else(|_| chrono::Utc::now());
    serde_json::json!({
        "id": id.to_string(),
        "type": row.try_get::<String, _>("type").unwrap_or_default(),
        "title": row.try_get::<String, _>("title").unwrap_or_default(),
        "message": row.try_get::<String, _>("message").unwrap_or_default(),
        "link": row.try_get::<Option<String>, _>("link").unwrap_or(None),
        "linkLabel": row.try_get::<Option<String>, _>("link_label").unwrap_or(None),
        "read": row.try_get::<bool, _>("read").unwrap_or(false),
        "createdAt": created_at.to_rfc3339()
    })
}

// ─── Unified notification preference center (issue #445) ──────────────────────

/// Preference payload shared by GET and PUT, so a successful PUT can echo the
/// exact state the next GET would return.
async fn preference_payload(
    user_id: Uuid,
    pool: &crate::db::DbPool,
    notification_service: &NotificationService,
) -> Result<serde_json::Value, ApiError> {
    let channels = notification_service
        .get_channel_preferences(user_id)
        .await?;

    let email_service = EmailService::from_env(pool.clone());
    let categories = email_service.preferences(user_id).await?;

    let channels_json: Vec<serde_json::Value> = channels
        .into_iter()
        .map(|(channel, enabled)| serde_json::json!({ "channel": channel, "enabled": enabled }))
        .collect();

    let categories_json: Vec<serde_json::Value> = categories
        .iter()
        .map(|pref| {
            serde_json::json!({
                "category": pref.category.as_str(),
                "subscribed": pref.subscribed,
                "optional": pref.category.is_optional(),
            })
        })
        .collect();

    Ok(serde_json::json!({
        "channels": channels_json,
        "categories": categories_json,
        // Mandatory notices are named in-band so every client renders the same
        // explanation instead of each inventing its own.
        "mandatoryCategories": [EmailCategory::AccountSecurity.as_str()],
        "mandatoryNotice":
            "Account-security notices are always delivered on every enabled \
             channel and by email even when all optional categories are off; \
             they cannot be disabled here."
    }))
}

/// GET /api/notifications/preferences — the caller's channel toggles and email
/// product-category opt-outs (issue #445). Scoped to the claims-derived user id;
/// no request-supplied user id is trusted.
pub async fn get_notification_preferences(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    notification_service: web::Data<Arc<NotificationService>>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;
    let data = preference_payload(user_id, pool.get_ref(), notification_service.get_ref()).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({ "data": data })))
}

/// PUT /api/notifications/preferences — flip one channel or one email category.
///
/// - 200 with the full preference payload on success (also when the value
///   repeats the stored one — retries and double-submits are safe);
/// - 400 with an actionable message for an unknown channel/category, a missing
///   value, or a body targeting both a channel and a category at once;
/// - 401 when unauthenticated.
pub async fn update_notification_preferences(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    notification_service: web::Data<Arc<NotificationService>>,
    body: web::Json<UpdateNotificationPreferenceRequest>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;

    let targets_channel = body.channel.is_some();
    let targets_category = body.category.is_some();
    if targets_channel == targets_category {
        return Err(ApiError::bad_request(
            "provide exactly one target: either 'channel' with 'enabled', or 'category' with 'subscribed'",
        ));
    }

    if let Some(raw_channel) = body.channel.as_deref() {
        let channel = NotificationChannel::from_str(raw_channel)
            .map_err(ApiError::bad_request)?;
        let enabled = body
            .enabled
            .ok_or_else(|| ApiError::bad_request("'enabled' is required with 'channel'"))?;
        notification_service
            .set_channel_preference(user_id, channel, enabled)
            .await?;
    } else {
        let raw_category = body
            .category
            .as_deref()
            .ok_or_else(|| ApiError::bad_request("'category' is required"))?;
        let category = EmailCategory::from_str(raw_category).ok_or_else(|| {
            ApiError::bad_request(format!(
                "unknown email category '{raw_category}'; expected one of tournament_registration, match_result, achievement, weekly_digest"
            ))
        })?;
        let subscribed = body
            .subscribed
            .ok_or_else(|| ApiError::bad_request("'subscribed' is required with 'category'"))?;
        let email_service = EmailService::from_env(pool.get_ref().clone());
        // The service refuses to switch off the mandatory security category,
        // so that attempt surfaces as a 400 with its own message.
        email_service
            .set_preference(user_id, category, subscribed)
            .await?;
    }

    let data = preference_payload(user_id, pool.get_ref(), notification_service.get_ref()).await?;
    Ok(HttpResponse::Ok().json(serde_json::json!({ "data": data })))
}

/// Route registration for the user-scoped notification preference surface
/// (issue #445). Mounted inside the `/api` scope by `main.rs`, producing
/// `/api/notifications/preferences`.
pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/notifications")
            .route(
                "/preferences",
                web::get().to(get_notification_preferences),
            )
            .route(
                "/preferences",
                web::put().to(update_notification_preferences),
            ),
    );
}


/// GET /api/notifications - List user notifications (requires auth)
///
/// Supports two paging styles (issue #447):
/// - `?page=&limit=` / `?offset=&limit=` — the original page/offset envelope,
///   unchanged byte-for-byte for existing clients;
/// - `?cursor=<opaque>&limit=` — keyset paging bounded on
///   `(created_at, id)`. Newer rows inserted above the boundary never
///   duplicate already-delivered rows and rows deleted above the boundary
///   never shift the window, so long feeds resume exactly where they stopped.
///   Cursor-mode responses additionally carry `nextCursor`, present only while
///   more rows may exist.
pub async fn get_notifications(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    query: web::Query<PaginationParams>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;

    let limit = query.resolved_limit();

    // Cursor mode: keyset paging immune to inserts/deletes around the window.
    if let Some(raw_cursor) = query.cursor.as_deref() {
        let cursor = HistoryCursor::parse(raw_cursor)
            .map_err(ApiError::bad_request)?;

        let rows = sqlx::query(
            r#"
            SELECT id, user_id, type, title, message, link, link_label, read, created_at
            FROM notifications
            WHERE user_id = $1
              AND (created_at < $2 OR (created_at = $2 AND id < $3))
            ORDER BY created_at DESC, id DESC
            LIMIT $4
            "#,
        )
        .bind(user_id)
        .bind(
            chrono::DateTime::from_timestamp_micros(cursor.created_at_micros)
                .ok_or_else(|| ApiError::bad_request("cursor timestamp is out of range"))?,
        )
        .bind(
            Uuid::parse_str(&cursor.id).map_err(|_| {
                ApiError::bad_request("cursor row id segment is not a valid id")
            })?,
        )
        .bind(limit + 1)
        .fetch_all(pool.as_ref())
        .await
        .map_err(ApiError::DatabaseError)?;

        let has_more = rows.len() as i64 > limit;
        let page_rows: Vec<_> = rows.into_iter().take(limit as usize).collect();

        let next_cursor = if has_more {
            page_rows.last().and_then(cursor_from_row).map(|c| c.encode())
        } else {
            None
        };

        let data: Vec<serde_json::Value> = page_rows
            .iter()
            .map(notification_row_to_json)
            .collect();

        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM notifications WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(pool.as_ref())
        .await
        .map_err(ApiError::DatabaseError)?;

        return Ok(HttpResponse::Ok().json(
            PaginatedResponse::new(data, total, &query).with_next_cursor(next_cursor),
        ));
    }

    let offset = query.sql_offset();

    let rows = sqlx::query_as::<_, NotificationRow>(
        r#"
        SELECT id, user_id, type, title, message, link, link_label, read, created_at
        FROM notifications
        WHERE user_id = $1
        ORDER BY created_at DESC
        LIMIT $2 OFFSET $3
        "#,
    )
    .bind(user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool.as_ref())
    .await
    .map_err(ApiError::DatabaseError)?;

    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM notifications WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool.as_ref())
    .await
    .map_err(ApiError::DatabaseError)?;

    let data: Vec<serde_json::Value> = rows.into_iter().map(notification_to_json).collect();

    Ok(HttpResponse::Ok().json(PaginatedResponse::new(data, total, &query)))
}

/// POST /api/notifications - Create notification, fanned out to every
/// channel the user has enabled (in-app/push/email) (#1107).
pub async fn create_notification(
    req: HttpRequest,
    notification_service: web::Data<Arc<NotificationService>>,
    body: web::Json<CreateNotificationRequest>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;

    let typ = body.typ.as_deref().unwrap_or("info").to_string();
    let message = body.message.as_deref().unwrap_or("").to_string();

    let row = notification_service
        .create_and_fan_out(NewNotification {
            user_id,
            typ,
            title: body.title.clone(),
            message,
            link: body.link.clone(),
            link_label: body.link_label.clone(),
        })
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse {
        data: notification_to_json(row),
    }))
}

/// PATCH /api/notifications/:id/read - Mark as read (requires auth)
pub async fn mark_notification_read(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;
    let id = path.into_inner();

    let result = sqlx::query(
        r#"
        UPDATE notifications
        SET read = true
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .bind(id)
    .bind(user_id)
    .execute(pool.as_ref())
    .await
    .map_err(ApiError::DatabaseError)?;

    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }

    Ok(HttpResponse::Ok().json(ApiResponse {
        data: serde_json::json!({ "ok": true }),
    }))
}

/// PATCH /api/notifications/read-all - Mark all as read (requires auth)
pub async fn mark_all_read(
    req: HttpRequest,
    pool: web::Data<DbPool>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;

    sqlx::query(
        r#"
        UPDATE notifications
        SET read = true
        WHERE user_id = $1
        "#,
    )
    .bind(user_id)
    .execute(pool.as_ref())
    .await
    .map_err(ApiError::DatabaseError)?;

    Ok(HttpResponse::Ok().json(ApiResponse {
        data: serde_json::json!({ "ok": true }),
    }))
}

/// DELETE /api/notifications/:id - Delete notification (requires auth)
pub async fn delete_notification(
    req: HttpRequest,
    pool: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, ApiError> {
    let user_id = req.user_id().ok_or(ApiError::Unauthorized)?;
    let id = path.into_inner();

    let result = sqlx::query(
        r#"
        DELETE FROM notifications
        WHERE id = $1 AND user_id = $2
        "#,
    )
    .bind(id)
    .bind(user_id)
    .execute(pool.as_ref())
    .await
    .map_err(ApiError::DatabaseError)?;

    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }

    Ok(HttpResponse::Ok().json(ApiResponse {
        data: serde_json::json!({ "ok": true }),
    }))
}
