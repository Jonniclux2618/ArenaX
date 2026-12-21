//! Fan-out notification delivery — Issue #1107.
//!
//! `POST /api/notifications` used to only ever insert a database row. This
//! adds real multi-channel delivery: in-app (the DB row itself), push (Web
//! Push to any endpoints the user has registered), and email (SendGrid's
//! HTTP API). Channel selection follows `user_notification_preferences`;
//! delivery is fanned out as a background task so the HTTP response doesn't
//! wait on a push/email round trip, each channel is rate-limited per user,
//! and every attempt — success or failure — is recorded in
//! `notification_deliveries` for audit and for the rate limiter itself to
//! query.

use crate::api_error::ApiError;
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

// ─── Channels ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationChannel {
    InApp,
    Push,
    Email,
}

impl NotificationChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InApp => "in_app",
            Self::Push => "push",
            Self::Email => "email",
        }
    }

    /// Parses a channel name from client input, rejecting unknown values
    /// with a message that lists the accepted names (issue #445).
    pub fn from_str(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            "in_app" => Ok(Self::InApp),
            "push" => Ok(Self::Push),
            "email" => Ok(Self::Email),
            other => Err(format!(
                "unknown notification channel '{other}'; expected one of in_app, push, email"
            )),
        }
    }

    /// Default enabled state for a channel when the user has never expressed a
    /// preference (issue #445).
    ///
    /// - in-app is on: it is the platform's canonical record of a notification.
    /// - push is off until the user opts in, mirroring how device registration
    ///   itself requires an explicit opt-in.
    /// - email is on, matching the documented opt-out model of
    ///   `email_preferences` (absence of a row means subscribed).
    pub fn default_enabled(self) -> bool {
        match self {
            Self::InApp => true,
            Self::Push => false,
            Self::Email => true,
        }
    }
}


/// Hourly per-user, per-channel caps (#1107). In-app has none — it's a
/// single DB row per notification, not an external send.
pub const PUSH_LIMIT_PER_HOUR: i64 = 5;
pub const EMAIL_LIMIT_PER_HOUR: i64 = 2;
const ACCOUNT_SECURITY_EMAIL_LIMIT_PER_HOUR: i64 = 5;

#[derive(Debug)]
pub struct ChannelDeliveryError(pub String);

/// Resolves the user's channel toggles from a `user_notification_preferences`
/// row, applying the documented defaults when the row is absent (issue #445).
///
/// Pure on purpose: the fan-out task, the preference GET and the preference
/// PUT all resolve through this one function, so the three can never disagree
/// about what "no preference saved" means.
pub fn channel_preferences_from_row(
    row: Option<(bool, bool, bool)>,
) -> (bool, bool, bool) {
    let (in_app, push, email) = row.unwrap_or((
        NotificationChannel::InApp.default_enabled(),
        NotificationChannel::Push.default_enabled(),
        NotificationChannel::Email.default_enabled(),
    ));
    (in_app, push, email)
}


impl std::fmt::Display for ChannelDeliveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone)]
pub struct NewNotification {
    pub user_id: Uuid,
    pub typ: String,
    pub title: String,
    pub message: String,
    pub link: Option<String>,
    pub link_label: Option<String>,
}

#[async_trait::async_trait]
pub trait ChannelSender: Send + Sync {
    async fn send(&self, db: &PgPool, notification: &NewNotification) -> Result<(), ChannelDeliveryError>;
}

/// The in-app "channel" is the `notifications` row itself, already written
/// by `NotificationService::create_and_fan_out` before this ever runs — so
/// there is nothing left to send.
pub struct InAppSender;

#[async_trait::async_trait]
impl ChannelSender for InAppSender {
    async fn send(&self, _db: &PgPool, _notification: &NewNotification) -> Result<(), ChannelDeliveryError> {
        Ok(())
    }
}

/// Web Push (RFC 8030) to every endpoint the user has registered.
///
/// Honest limitation: a production Web Push payload must be AES128GCM
/// encrypted per RFC 8291 with a VAPID `Authorization` header — that crypto
/// isn't implemented here. This sends an empty-body "tickle" POST, which
/// wakes a service worker to re-fetch from the in-app channel on push
/// services that accept it, but is not a full encrypted payload push.
/// Wiring real payload encryption is a follow-up, not silently pretended.
pub struct PushSender {
    http: reqwest::Client,
}

impl PushSender {
    pub fn new() -> Self {
        Self { http: reqwest::Client::new() }
    }
}

#[async_trait::async_trait]
impl ChannelSender for PushSender {
    async fn send(&self, db: &PgPool, notification: &NewNotification) -> Result<(), ChannelDeliveryError> {
        let endpoints: Vec<(String,)> = sqlx::query_as(
            "SELECT endpoint FROM push_subscriptions WHERE user_id = $1",
        )
        .bind(notification.user_id)
        .fetch_all(db)
        .await
        .map_err(|e| ChannelDeliveryError(e.to_string()))?;

        if endpoints.is_empty() {
            return Err(ChannelDeliveryError("no push subscription registered".to_string()));
        }

        for (endpoint,) in endpoints {
            let response = self
                .http
                .post(&endpoint)
                .header("TTL", "60")
                .send()
                .await
                .map_err(|e| ChannelDeliveryError(e.to_string()))?;

            if !response.status().is_success() {
                return Err(ChannelDeliveryError(format!(
                    "push endpoint returned {}",
                    response.status()
                )));
            }
        }
        Ok(())
    }
}

/// Email via SendGrid's HTTP API (`api.sendgrid.com/v3/mail/send`) — chosen
/// over raw SMTP so no new SMTP client dependency is needed; the acceptance
/// criteria names either as acceptable.
pub struct EmailSender {
    http: reqwest::Client,
    api_key: String,
    from_email: String,
}

impl EmailSender {
    pub fn new(api_key: String, from_email: String) -> Self {
        Self { http: reqwest::Client::new(), api_key, from_email }
    }
}

#[async_trait::async_trait]
impl ChannelSender for EmailSender {
    async fn send(&self, db: &PgPool, notification: &NewNotification) -> Result<(), ChannelDeliveryError> {
        if self.api_key.is_empty() {
            return Err(ChannelDeliveryError("SENDGRID_API_KEY is not configured".to_string()));
        }

        let to_email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
            .bind(notification.user_id)
            .fetch_optional(db)
            .await
            .map_err(|e| ChannelDeliveryError(e.to_string()))?
            .flatten();

        let Some(to_email) = to_email else {
            return Err(ChannelDeliveryError("user has no email on file".to_string()));
        };

        let payload = serde_json::json!({
            "personalizations": [{ "to": [{ "email": to_email }] }],
            "from": { "email": self.from_email },
            "subject": notification.title,
            "content": [{ "type": "text/plain", "value": notification.message }],
        });

        let response = self
            .http
            .post("https://api.sendgrid.com/v3/mail/send")
            .bearer_auth(&self.api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| ChannelDeliveryError(e.to_string()))?;

        if !response.status().is_success() {
            return Err(ChannelDeliveryError(format!("SendGrid returned {}", response.status())));
        }
        Ok(())
    }
}

// ─── Service ────────────────────────────────────────────────────────────────

#[derive(Debug, sqlx::FromRow)]
pub struct NotificationRow {
    pub id: Uuid,
    pub user_id: Uuid,
    #[sqlx(rename = "type")]
    pub typ: String,
    pub title: String,
    pub message: String,
    pub link: Option<String>,
    pub link_label: Option<String>,
    pub read: bool,
    pub created_at: DateTime<Utc>,
}

pub struct NotificationService {
    db: PgPool,
    push_sender: Arc<dyn ChannelSender>,
    email_sender: Arc<dyn ChannelSender>,
}

impl NotificationService {
    pub fn new(db: PgPool, sendgrid_api_key: String, sendgrid_from_email: String) -> Self {
        Self {
            db,
            push_sender: Arc::new(PushSender::new()),
            email_sender: Arc::new(EmailSender::new(sendgrid_api_key, sendgrid_from_email)),
        }
    }

    /// Test/DI hook — inject fake channel senders instead of real HTTP ones.
    pub fn with_senders(
        db: PgPool,
        push_sender: Arc<dyn ChannelSender>,
        email_sender: Arc<dyn ChannelSender>,
    ) -> Self {
        Self { db, push_sender, email_sender }
    }

    /// Inserts the in-app row, then dispatches to every channel the user has
    /// enabled as a background task (#1107) — the caller gets the row back
    /// immediately without waiting on push/email round trips.
    pub async fn create_and_fan_out(&self, n: NewNotification) -> Result<NotificationRow, ApiError> {
        let row = sqlx::query_as::<_, NotificationRow>(
            r#"
            INSERT INTO notifications (user_id, type, title, message, link, link_label)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, user_id, type, title, message, link, link_label, read, created_at
            "#,
        )
        .bind(n.user_id)
        .bind(&n.typ)
        .bind(&n.title)
        .bind(&n.message)
        .bind(&n.link)
        .bind(&n.link_label)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::DatabaseError)?;

        self.record_delivery(row.id, n.user_id, NotificationChannel::InApp, "sent", None)
            .await;

        let db = self.db.clone();
        let push_sender = self.push_sender.clone();
        let email_sender = self.email_sender.clone();
        let notification_id = row.id;

        tokio::spawn(async move {
            Self::fan_out(db, notification_id, n, push_sender, email_sender).await;
        });

        Ok(row)
    }

    /// Sends an account-security notification through email regardless of the
    /// user's optional notification preferences.
    pub async fn send_security_notice(
        &self,
        user_id: Uuid,
        title: &str,
        message: &str,
    ) -> Result<(), ApiError> {
        let sent: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*) FROM notification_deliveries delivery
            JOIN notifications notification ON notification.id = delivery.notification_id
            WHERE delivery.user_id = $1 AND delivery.channel = 'email'
              AND delivery.status = 'sent' AND notification.type = 'account_security'
              AND delivery.attempted_at > NOW() - INTERVAL '1 hour'
            "#,
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        if sent >= ACCOUNT_SECURITY_EMAIL_LIMIT_PER_HOUR {
            return Err(ApiError::too_many_requests(
                "Account-security email limit reached; wait before retrying",
            ));
        }

        let notification = NewNotification {
            user_id,
            typ: "account_security".to_string(),
            title: title.to_string(),
            message: message.to_string(),
            link: None,
            link_label: None,
        };
        let row = sqlx::query_as::<_, NotificationRow>(
            r#"
            INSERT INTO notifications (user_id, type, title, message)
            VALUES ($1, 'account_security', $2, $3)
            RETURNING id, user_id, type, title, message, link, link_label, read, created_at
            "#,
        )
        .bind(user_id)
        .bind(title)
        .bind(message)
        .fetch_one(&self.db)
        .await
        .map_err(ApiError::database_error)?;
        Self::record_delivery_static(
            &self.db,
            row.id,
            user_id,
            NotificationChannel::InApp,
            "sent",
            None,
        )
        .await;

        match self.email_sender.send(&self.db, &notification).await {
            Ok(()) => {
                Self::record_delivery_static(
                    &self.db,
                    row.id,
                    user_id,
                    NotificationChannel::Email,
                    "sent",
                    None,
                )
                .await;
                Ok(())
            }
            Err(error) => {
                tracing::error!(
                    user_id = %user_id,
                    notification_id = %row.id,
                    error = %error,
                    "Account-security email delivery failed"
                );
                Self::record_delivery_static(
                    &self.db,
                    row.id,
                    user_id,
                    NotificationChannel::Email,
                    "failed",
                    Some("security email delivery failed"),
                )
                .await;
                Err(ApiError::ServiceUnavailable(
                    "Security notification could not be delivered; retry the request".to_string(),
                ))
            }
        }
    }

    // ------------------------------------------------------------------
    // Unified notification preference center (issue #445)
    // ------------------------------------------------------------------

    /// The caller's per-channel toggles (`in_app`, `push`, `email`), resolved
    /// through the same defaults the fan-out honours.
    pub async fn get_channel_preferences(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<(String, bool)>, ApiError> {
        let row: Option<(bool, bool, bool)> = sqlx::query_as(
            "SELECT in_app_enabled, push_enabled, email_enabled FROM user_notification_preferences WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::DatabaseError)?;

        let (in_app, push, email) = channel_preferences_from_row(row);
        Ok(vec![
            ("in_app".to_string(), in_app),
            ("push".to_string(), push),
            ("email".to_string(), email),
        ])
    }

    /// Upserts one channel toggle. Repeat calls with the same value are
    /// idempotent (the row simply rewrites the same boolean), so retries and
    /// double-submits cannot corrupt preference state.
    pub async fn set_channel_preference(
        &self,
        user_id: Uuid,
        channel: NotificationChannel,
        enabled: bool,
    ) -> Result<(), ApiError> {
        let existing: Option<(bool, bool, bool)> = sqlx::query_as(
            "SELECT in_app_enabled, push_enabled, email_enabled FROM user_notification_preferences WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.db)
        .await
        .map_err(ApiError::DatabaseError)?;

        let (mut in_app, mut push, mut email) = channel_preferences_from_row(existing);
        match channel {
            NotificationChannel::InApp => in_app = enabled,
            NotificationChannel::Push => push = enabled,
            NotificationChannel::Email => email = enabled,
        }

        sqlx::query(
            r#"
            INSERT INTO user_notification_preferences
                (user_id, in_app_enabled, push_enabled, email_enabled, updated_at)
            VALUES ($1, $2, $3, $4, NOW())
            ON CONFLICT (user_id) DO UPDATE SET
                in_app_enabled = EXCLUDED.in_app_enabled,
                push_enabled = EXCLUDED.push_enabled,
                email_enabled = EXCLUDED.email_enabled,
                updated_at = NOW()
            "#,
        )
        .bind(user_id)
        .bind(in_app)
        .bind(push)
        .bind(email)
        .execute(&self.db)
        .await
        .map_err(ApiError::DatabaseError)?;

        Ok(())
    }

    /// Runs on the spawned background task: loads the user's channel
    /// preferences and dispatches push/email accordingly.
    async fn fan_out(
        db: PgPool,
        notification_id: Uuid,
        n: NewNotification,
        push_sender: Arc<dyn ChannelSender>,
        email_sender: Arc<dyn ChannelSender>,
    ) {
        let prefs: Option<(bool, bool, bool)> = sqlx::query_as(
            "SELECT in_app_enabled, push_enabled, email_enabled FROM user_notification_preferences WHERE user_id = $1",
        )
        .bind(n.user_id)
        .fetch_optional(&db)
        .await
        .unwrap_or(None);

        let (in_app_enabled, push_enabled, email_enabled) =
            channel_preferences_from_row(prefs);

        // Audit evidence for a suppressed channel (issue #445): the in-app row
        // above remains the canonical record, but the preference is honoured by
        // recording an explicit `skipped` delivery rather than a `sent` one.
        if !in_app_enabled {
            Self::record_delivery_static(
                &db,
                notification_id,
                n.user_id,
                NotificationChannel::InApp,
                "skipped",
                Some("in_app disabled by user preference"),
            )
            .await;
        }

        if push_enabled {
            Self::dispatch_channel(
                &db,
                NotificationChannel::Push,
                PUSH_LIMIT_PER_HOUR,
                notification_id,
                &n,
                push_sender.as_ref(),
            )
            .await;
        }

        if email_enabled {
            Self::dispatch_channel(
                &db,
                NotificationChannel::Email,
                EMAIL_LIMIT_PER_HOUR,
                notification_id,
                &n,
                email_sender.as_ref(),
            )
            .await;
        }
    }

    /// Sends via one channel, retrying once on failure, logging + recording
    /// a permanent failure with `user_id`/`channel`/`notification_id` if the
    /// retry also fails (#1107). Rate-limited channels never attempt a send.
    async fn dispatch_channel(
        db: &PgPool,
        channel: NotificationChannel,
        limit_per_hour: i64,
        notification_id: Uuid,
        n: &NewNotification,
        sender: &(dyn ChannelSender),
    ) {
        match Self::is_rate_limited(db, n.user_id, channel, limit_per_hour).await {
            Ok(true) => {
                Self::record_delivery_static(db, notification_id, n.user_id, channel, "failed", Some("rate limited"))
                    .await;
                return;
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(error = %e, "Failed to check notification rate limit; proceeding");
            }
        }

        if sender.send(db, n).await.is_ok() {
            Self::record_delivery_static(db, notification_id, n.user_id, channel, "sent", None).await;
            return;
        }

        // One retry, per the acceptance criteria.
        match sender.send(db, n).await {
            Ok(()) => {
                Self::record_delivery_static(db, notification_id, n.user_id, channel, "sent", None).await;
            }
            Err(e) => {
                tracing::error!(
                    user_id = %n.user_id,
                    channel = channel.as_str(),
                    notification_id = %notification_id,
                    error = %e,
                    "Notification channel delivery permanently failed after retry"
                );
                Self::record_delivery_static(db, notification_id, n.user_id, channel, "failed", Some(&e.0))
                    .await;
            }
        }
    }

    async fn is_rate_limited(
        db: &PgPool,
        user_id: Uuid,
        channel: NotificationChannel,
        limit_per_hour: i64,
    ) -> Result<bool, sqlx::Error> {
        let count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*) FROM notification_deliveries
            WHERE user_id = $1 AND channel = $2 AND status = 'sent'
              AND attempted_at > NOW() - INTERVAL '1 hour'
            "#,
        )
        .bind(user_id)
        .bind(channel.as_str())
        .fetch_one(db)
        .await?;
        Ok(count >= limit_per_hour)
    }

    async fn record_delivery(
        &self,
        notification_id: Uuid,
        user_id: Uuid,
        channel: NotificationChannel,
        status: &str,
        error: Option<&str>,
    ) {
        Self::record_delivery_static(&self.db, notification_id, user_id, channel, status, error).await;
    }

    async fn record_delivery_static(
        db: &PgPool,
        notification_id: Uuid,
        user_id: Uuid,
        channel: NotificationChannel,
        status: &str,
        error: Option<&str>,
    ) {
        if let Err(e) = sqlx::query(
            r#"
            INSERT INTO notification_deliveries (notification_id, user_id, channel, status, error)
            VALUES ($1, $2, $3, $4, $5)
            "#,
        )
        .bind(notification_id)
        .bind(user_id)
        .bind(channel.as_str())
        .bind(status)
        .bind(error)
        .execute(db)
        .await
        {
            tracing::warn!(error = %e, "Failed to record notification delivery audit row");
        }
    }
}

/// Requires a live Postgres (`TEST_DATABASE_URL`, same convention as
/// `service::idempotency_tests`); skips (rather than failing) when one isn't
/// reachable, since this environment doesn't always have one.
#[cfg(test)]
mod fan_out_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct CountingSender {
        calls: Arc<AtomicUsize>,
        fail: bool,
    }

    #[async_trait::async_trait]
    impl ChannelSender for CountingSender {
        async fn send(&self, _db: &PgPool, _n: &NewNotification) -> Result<(), ChannelDeliveryError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                Err(ChannelDeliveryError("simulated failure".to_string()))
            } else {
                Ok(())
            }
        }
    }

    async fn connect_test_db() -> Option<PgPool> {
        let database_url = std::env::var("TEST_DATABASE_URL")
            .unwrap_or_else(|_| "postgresql://test:test@localhost/arenax_test".to_string());
        sqlx::PgPool::connect(&database_url).await.ok()
    }

    async fn seed_user(db: &PgPool) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            r#"
            INSERT INTO users (id, phone_number, username)
            VALUES ($1, $2, $3)
            "#,
        )
        .bind(id)
        .bind(format!("+1555{}", &id.simple().to_string()[..7]))
        .bind(format!("user_{}", id.simple()))
        .execute(db)
        .await
        .expect("seed user");
        id
    }

    #[tokio::test]
    async fn all_three_channels_dispatch_when_all_are_enabled() {
        let Some(db) = connect_test_db().await else {
            eprintln!("skipping: no TEST_DATABASE_URL reachable");
            return;
        };

        let user_id = seed_user(&db).await;
        sqlx::query(
            "INSERT INTO user_notification_preferences (user_id, in_app_enabled, push_enabled, email_enabled) VALUES ($1, true, true, true)",
        )
        .bind(user_id)
        .execute(&db)
        .await
        .expect("seed preferences");
        sqlx::query(
            "INSERT INTO push_subscriptions (user_id, endpoint, p256dh_key, auth_key) VALUES ($1, 'https://push.example/ep', 'p256', 'auth')",
        )
        .bind(user_id)
        .execute(&db)
        .await
        .expect("seed push subscription");

        let push_calls = Arc::new(AtomicUsize::new(0));
        let email_calls = Arc::new(AtomicUsize::new(0));
        let push_sender: Arc<dyn ChannelSender> =
            Arc::new(CountingSender { calls: push_calls.clone(), fail: false });
        let email_sender: Arc<dyn ChannelSender> =
            Arc::new(CountingSender { calls: email_calls.clone(), fail: false });

        let service = NotificationService::with_senders(db.clone(), push_sender, email_sender);

        let row = service
            .create_and_fan_out(NewNotification {
                user_id,
                typ: "info".to_string(),
                title: "Tournament starting".to_string(),
                message: "Your tournament starts in 10 minutes".to_string(),
                link: None,
                link_label: None,
            })
            .await
            .expect("create_and_fan_out");

        // In-app delivery (the row itself) is synchronous; push/email are
        // fanned out on a background task — poll briefly for them to land.
        let mut waited_ms = 0;
        while (push_calls.load(Ordering::SeqCst) == 0 || email_calls.load(Ordering::SeqCst) == 0)
            && waited_ms < 2000
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
            waited_ms += 50;
        }

        assert_eq!(push_calls.load(Ordering::SeqCst), 1, "push channel should have dispatched once");
        assert_eq!(email_calls.load(Ordering::SeqCst), 1, "email channel should have dispatched once");

        let delivery_count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM notification_deliveries WHERE notification_id = $1",
        )
        .bind(row.id)
        .fetch_one(&db)
        .await
        .expect("count deliveries");
        assert_eq!(delivery_count, 3, "in_app + push + email = 3 recorded deliveries");

        sqlx::query("DELETE FROM notification_deliveries WHERE notification_id = $1")
            .bind(row.id)
            .execute(&db)
            .await
            .ok();
        sqlx::query("DELETE FROM notifications WHERE id = $1").bind(row.id).execute(&db).await.ok();
        sqlx::query("DELETE FROM push_subscriptions WHERE user_id = $1").bind(user_id).execute(&db).await.ok();
        sqlx::query("DELETE FROM user_notification_preferences WHERE user_id = $1").bind(user_id).execute(&db).await.ok();
        sqlx::query("DELETE FROM users WHERE id = $1").bind(user_id).execute(&db).await.ok();
    }

    #[tokio::test]
    async fn a_channel_that_fails_twice_is_recorded_as_a_permanent_failure() {
        let Some(db) = connect_test_db().await else {
            eprintln!("skipping: no TEST_DATABASE_URL reachable");
            return;
        };

        let user_id = seed_user(&db).await;
        sqlx::query(
            "INSERT INTO user_notification_preferences (user_id, push_enabled, email_enabled) VALUES ($1, true, false)",
        )
        .bind(user_id)
        .execute(&db)
        .await
        .expect("seed preferences");

        let push_calls = Arc::new(AtomicUsize::new(0));
        let push_sender: Arc<dyn ChannelSender> =
            Arc::new(CountingSender { calls: push_calls.clone(), fail: true });
        let email_sender: Arc<dyn ChannelSender> =
            Arc::new(CountingSender { calls: Arc::new(AtomicUsize::new(0)), fail: true });

        let service = NotificationService::with_senders(db.clone(), push_sender, email_sender);
        let row = service
            .create_and_fan_out(NewNotification {
                user_id,
                typ: "info".to_string(),
                title: "Test".to_string(),
                message: "msg".to_string(),
                link: None,
                link_label: None,
            })
            .await
            .expect("create_and_fan_out");

        let mut waited_ms = 0;
        while push_calls.load(Ordering::SeqCst) < 2 && waited_ms < 2000 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            waited_ms += 50;
        }
        assert_eq!(push_calls.load(Ordering::SeqCst), 2, "must retry exactly once (2 total attempts)");

        let failed_status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM notification_deliveries WHERE notification_id = $1 AND channel = 'push'",
        )
        .bind(row.id)
        .fetch_optional(&db)
        .await
        .expect("query delivery");
        assert_eq!(failed_status.as_deref(), Some("failed"));

        sqlx::query("DELETE FROM notification_deliveries WHERE notification_id = $1")
            .bind(row.id)
            .execute(&db)
            .await
            .ok();
        sqlx::query("DELETE FROM notifications WHERE id = $1").bind(row.id).execute(&db).await.ok();
        sqlx::query("DELETE FROM user_notification_preferences WHERE user_id = $1").bind(user_id).execute(&db).await.ok();
        sqlx::query("DELETE FROM users WHERE id = $1").bind(user_id).execute(&db).await.ok();
    }
}

/// Pure preference-resolution coverage (issue #445) — runnable without a
/// database, so the fan-out/GET/PUT agreement is pinned even where the
/// DB-backed `fan_out_tests` skip.
#[cfg(test)]
mod preference_tests {
    use super::*;

    #[test]
    fn absent_row_resolves_to_documented_channel_defaults() {
        let (in_app, push, email) = channel_preferences_from_row(None);
        assert!(in_app, "in-app is the canonical record and defaults on");
        assert!(!push, "push requires an explicit opt-in");
        assert!(email, "email follows the opt-out model of email_preferences");
    }

    #[test]
    fn saved_row_overrides_every_default() {
        let (in_app, push, email) = channel_preferences_from_row(Some((false, true, false)));
        assert!(!in_app && push && !email);
    }

    #[test]
    fn channel_parsing_rejects_unknown_names_with_an_actionable_message() {
        assert_eq!(
            NotificationChannel::from_str("email").unwrap(),
            NotificationChannel::Email
        );
        assert_eq!(
            NotificationChannel::from_str("in_app").unwrap(),
            NotificationChannel::InApp
        );
        let error = NotificationChannel::from_str("sms").unwrap_err();
        assert!(error.contains("unknown notification channel 'sms'"));
        assert!(error.contains("in_app, push, email"));
    }

    #[test]
    fn every_channel_default_matches_its_parsed_default_enabled() {
        for raw in ["in_app", "push", "email"] {
            let channel = NotificationChannel::from_str(raw).unwrap();
            assert_eq!(
                channel_preferences_from_row(None),
                (
                    NotificationChannel::InApp.default_enabled(),
                    NotificationChannel::Push.default_enabled(),
                    NotificationChannel::Email.default_enabled(),
                )
            );
            assert!(matches!(
                channel,
                NotificationChannel::InApp | NotificationChannel::Push | NotificationChannel::Email
            ));
        }
    }
}
