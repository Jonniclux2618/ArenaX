//! Provisioning, rotation, revocation, verification, and auditing of
//! game-studio integration signing keys.
//!
//! Security model:
//! - Key material is generated with 256 bits of randomness and returned to the
//!   operator exactly once (new provisioning/rotation response). Registration is
//!   idempotent: replaying the same `Idempotency-Key` with the same request
//!   returns the original response and never issues a second secret.
//! - Stored key records keep only a domain-separated SHA-256 verifier and a
//!   public `key_prefix`; plaintext key material is never stored in the key
//!   registry, audit log, or debug output.
//! - Registration stores only a protected vault reference for idempotent
//!   replay; the plaintext lives inside the `SecretVault` implementation.
//! - Expired, overlapping, and revoked states are enforced at verification
//!   time and every rejected verification is audited without secrets.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use uuid::Uuid;

/// Prefix for studio integration signing keys.
pub const STUDIO_KEY_PREFIX: &str = "axs_";
/// Default overlap window during rotation (24 hours).
pub const DEFAULT_KEY_OVERLAP_SECONDS: i64 = 86_400;
/// Maximum overlap window during rotation (7 days).
pub const MAX_KEY_OVERLAP_SECONDS: i64 = 604_800;
/// Scopes that may be granted to studio integration keys.
pub const SUPPORTED_SCOPES: &[&str] = &[
    "adapter:events",
    "adapter:health",
    "adapter:read",
    "studio:read",
];
/// Scopes applied to the initial key when registration omits `scopes`.
pub const DEFAULT_REGISTRATION_SCOPES: &[&str] = &["adapter:events", "adapter:health"];

const SECRET_VERIFIER_DOMAIN: &[u8] = b"arena-x-studio-key:v1:";
const MAX_KEY_PREFIX_CHARS: usize = 12;

/// Secret key material. Debug output is always redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretMaterial(String);

impl SecretMaterial {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretMaterial([REDACTED])")
    }
}

/// Opaque reference to key material held by a `SecretVault`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultReference(String);

impl VaultReference {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Storage boundary for secret material that must be preserved for idempotent
/// registration replay. Implementations must never expose references as key
/// material and must not log plaintext secrets.
pub trait SecretVault: Send + Sync {
    fn protect(&self, secret: &SecretMaterial) -> Result<VaultReference, StudioKeyError>;
    fn reveal(&self, reference: &VaultReference) -> Result<SecretMaterial, StudioKeyError>;
}

/// In-memory vault used by the default service wiring and tests. In production
/// this boundary is backed by the platform secret manager.
#[derive(Default)]
pub struct InMemorySecretVault {
    entries: Mutex<HashMap<String, SecretMaterial>>,
}

impl InMemorySecretVault {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretVault for InMemorySecretVault {
    fn protect(&self, secret: &SecretMaterial) -> Result<VaultReference, StudioKeyError> {
        let reference = format!("vault://studio-keys/{}", Uuid::new_v4());
        self.entries
            .lock()
            .map_err(|_| StudioKeyError::SecretStorage {
                message: "secret vault lock poisoned".to_string(),
            })?
            .insert(reference.clone(), secret.clone());
        Ok(VaultReference(reference))
    }

    fn reveal(&self, reference: &VaultReference) -> Result<SecretMaterial, StudioKeyError> {
        self.entries
            .lock()
            .map_err(|_| StudioKeyError::SecretStorage {
                message: "secret vault lock poisoned".to_string(),
            })?
            .get(&reference.0)
            .cloned()
            .ok_or_else(|| StudioKeyError::SecretStorage {
                message: "protected secret reference not found".to_string(),
            })
    }
}

/// Injectable clock for deterministic expiry and overlap testing.
pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[derive(Debug)]
pub struct FixedClock {
    now: Mutex<DateTime<Utc>>,
}

impl FixedClock {
    pub fn new(now: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(now),
        }
    }

    pub fn set(&self, now: DateTime<Utc>) {
        *self.now.lock().expect("fixed clock poisoned") = now;
    }

    pub fn advance(&self, seconds: i64) {
        let mut guard = self.now.lock().expect("fixed clock poisoned");
        *guard = *guard + Duration::seconds(seconds);
    }
}

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        *self.now.lock().expect("fixed clock poisoned")
    }
}

/// Authenticated operator or caller identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub user_id: Uuid,
    pub is_operator: bool,
}

impl Actor {
    pub fn operator(user_id: Uuid) -> Self {
        Self {
            user_id,
            is_operator: true,
        }
    }

    pub fn non_operator(user_id: Uuid) -> Self {
        Self {
            user_id,
            is_operator: false,
        }
    }
}

/// Integration lifecycle state owned by the onboarding workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioStatus {
    Registered,
    Sandbox,
    Certified,
    Production,
    Suspended,
    Deprecated,
}

impl StudioStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Sandbox => "sandbox",
            Self::Certified => "certified",
            Self::Production => "production",
            Self::Suspended => "suspended",
            Self::Deprecated => "deprecated",
        }
    }

    fn allows_key_changes(self) -> bool {
        !matches!(self, Self::Suspended | Self::Deprecated)
    }
}

/// Key lifecycle state visible to operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioKeyState {
    Active,
    Overlapping,
    Expired,
    Revoked,
}

impl fmt::Display for StudioKeyState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Active => "active",
            Self::Overlapping => "overlapping",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
        })
    }
}

/// Public metadata for a studio key. Never contains key material or verifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioKeySummary {
    pub key_id: Uuid,
    pub studio_id: Uuid,
    pub key_prefix: String,
    pub scopes: Vec<String>,
    pub state: StudioKeyState,
    pub created_at: DateTime<Utc>,
    pub created_by: Uuid,
    pub expires_at: Option<DateTime<Utc>>,
    pub overlap_expires_at: Option<DateTime<Utc>>,
    pub expired_at: Option<DateTime<Utc>>,
    pub rotated_from: Option<Uuid>,
    pub replaced_by: Option<Uuid>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub revoked_by: Option<Uuid>,
    pub revocation_reason: Option<String>,
}

/// Registration request for a studio integration.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterStudioRequest {
    pub name: String,
    pub callback_url: String,
    pub adapter_version: String,
    pub game_build_version: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

/// Response returned once on registration (and replayed idempotently).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterStudioResponse {
    pub studio_id: Uuid,
    pub key_id: Uuid,
    pub adapter_secret: String,
    pub key_prefix: String,
    pub scopes: Vec<String>,
    pub created_at: DateTime<Utc>,
}

impl fmt::Debug for RegisterStudioResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegisterStudioResponse")
            .field("studio_id", &self.studio_id)
            .field("key_id", &self.key_id)
            .field("adapter_secret", &"[REDACTED]")
            .field("key_prefix", &self.key_prefix)
            .field("scopes", &self.scopes)
            .field("created_at", &self.created_at)
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionKeyRequest {
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

/// Response for a newly provisioned key. Returned once.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionKeyResponse {
    pub studio_id: Uuid,
    pub key_id: Uuid,
    pub adapter_secret: String,
    pub key_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl fmt::Debug for ProvisionKeyResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProvisionKeyResponse")
            .field("studio_id", &self.studio_id)
            .field("key_id", &self.key_id)
            .field("adapter_secret", &"[REDACTED]")
            .field("key_prefix", &self.key_prefix)
            .field("scopes", &self.scopes)
            .field("expires_at", &self.expires_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RotateKeyRequest {
    #[serde(default)]
    pub overlap_seconds: Option<i64>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

/// Response for a rotation. The previous key remains accepted only during the
/// overlap window and the new secret is returned once here.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RotateKeyResponse {
    pub studio_id: Uuid,
    pub key_id: Uuid,
    pub rotated_from_key_id: Uuid,
    pub old_key_expires_at: DateTime<Utc>,
    pub overlap_seconds: i64,
    pub adapter_secret: String,
    pub key_prefix: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

impl fmt::Debug for RotateKeyResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RotateKeyResponse")
            .field("studio_id", &self.studio_id)
            .field("key_id", &self.key_id)
            .field("rotated_from_key_id", &self.rotated_from_key_id)
            .field("old_key_expires_at", &self.old_key_expires_at)
            .field("overlap_seconds", &self.overlap_seconds)
            .field("adapter_secret", &"[REDACTED]")
            .field("key_prefix", &self.key_prefix)
            .field("scopes", &self.scopes)
            .field("expires_at", &self.expires_at)
            .field("created_at", &self.created_at)
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeKeyRequest {
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeKeyResponse {
    pub key: StudioKeySummary,
    pub already_revoked: bool,
}

/// Result of successful signing-key verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticatedStudioKey {
    pub studio_id: Uuid,
    pub key_id: Uuid,
    pub scopes: Vec<String>,
    pub verified_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioAuditAction {
    StudioRegistered,
    KeyProvisioned,
    KeyRotated,
    KeyRevoked,
    KeyExpired,
    KeyVerificationRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioAuditOutcome {
    Succeeded,
    Rejected,
}

/// Secret-free audit record for studio key lifecycle operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudioAuditEvent {
    pub event_id: Uuid,
    pub action: StudioAuditAction,
    pub outcome: StudioAuditOutcome,
    pub studio_id: Option<Uuid>,
    pub key_id: Option<Uuid>,
    pub related_key_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    pub occurred_at: DateTime<Utc>,
    pub reason: Option<String>,
    pub detail: Option<String>,
}

/// Typed, actionable studio key errors.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StudioKeyError {
    #[error("authentication required: {message}")]
    Unauthorized { message: String },

    #[error("forbidden: {message}")]
    Forbidden { message: String },

    #[error("malformed request: {message}")]
    MalformedRequest { message: String },

    #[error("invalid field `{field}`: {message}")]
    Validation {
        field: &'static str,
        message: String,
    },

    #[error("idempotency key was already used with a different registration request")]
    IdempotencyConflict,

    #[error("studio `{studio_id}` was not found")]
    StudioNotFound { studio_id: Uuid },

    #[error("studio key `{key_id}` was not found")]
    KeyNotFound { key_id: Uuid },

    #[error("studio is in state `{state}`; key provisioning is not allowed")]
    InvalidStudioState { state: String },

    #[error("studio key `{key_id}` is in state `{state}` and cannot be rotated")]
    InvalidKeyState { key_id: Uuid, state: StudioKeyState },

    #[error("studio signing key is required")]
    MissingCredential,

    #[error("studio signing key is invalid")]
    InvalidKey,

    #[error("studio key `{key_id}` has expired")]
    KeyExpired { key_id: Uuid },

    #[error("studio key `{key_id}` has been revoked")]
    KeyRevoked { key_id: Uuid },

    #[error("studio key does not grant required scope `{required}`")]
    InsufficientScope { required: String },

    #[error("protected secret storage failed: {message}")]
    SecretStorage { message: String },

    #[error("internal error: {message}")]
    Internal { message: String },
}

impl StudioKeyError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized { .. } => "unauthorized",
            Self::Forbidden { .. } => "operator_required",
            Self::MalformedRequest { .. } => "malformed_request",
            Self::Validation { .. } => "validation_error",
            Self::IdempotencyConflict => "idempotency_conflict",
            Self::StudioNotFound { .. } => "studio_not_found",
            Self::KeyNotFound { .. } => "key_not_found",
            Self::InvalidStudioState { .. } => "invalid_studio_state",
            Self::InvalidKeyState { .. } => "invalid_key_state",
            Self::MissingCredential => "missing_credential",
            Self::InvalidKey => "invalid_key",
            Self::KeyExpired { .. } => "key_expired",
            Self::KeyRevoked { .. } => "key_revoked",
            Self::InsufficientScope { .. } => "insufficient_scope",
            Self::SecretStorage { .. } => "secret_storage_error",
            Self::Internal { .. } => "internal_error",
        }
    }

    pub fn status_code(&self) -> u16 {
        match self {
            Self::Unauthorized { .. }
            | Self::MissingCredential
            | Self::InvalidKey
            | Self::KeyExpired { .. } => 401,
            Self::Forbidden { .. } | Self::KeyRevoked { .. } | Self::InsufficientScope { .. } => {
                403
            }
            Self::StudioNotFound { .. } | Self::KeyNotFound { .. } => 404,
            Self::IdempotencyConflict
            | Self::InvalidStudioState { .. }
            | Self::InvalidKeyState { .. } => 409,
            Self::MalformedRequest { .. } => 400,
            Self::Validation { .. } => 422,
            Self::SecretStorage { .. } | Self::Internal { .. } => 500,
        }
    }

    pub fn retryable(&self) -> bool {
        matches!(self, Self::SecretStorage { .. })
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "code": self.code(),
            "message": self.to_string(),
            "status": self.status_code(),
            "retryable": self.retryable(),
        })
    }
}

#[derive(Clone)]
struct StoredKey {
    key_id: Uuid,
    studio_id: Uuid,
    key_prefix: String,
    verifier: String,
    scopes: Vec<String>,
    state: StudioKeyState,
    created_at: DateTime<Utc>,
    created_by: Uuid,
    expires_at: Option<DateTime<Utc>>,
    overlap_expires_at: Option<DateTime<Utc>>,
    expired_at: Option<DateTime<Utc>>,
    rotated_from: Option<Uuid>,
    replaced_by: Option<Uuid>,
    last_used_at: Option<DateTime<Utc>>,
    revoked_at: Option<DateTime<Utc>>,
    revoked_by: Option<Uuid>,
    revocation_reason: Option<String>,
}

impl StoredKey {
    fn summary(&self) -> StudioKeySummary {
        StudioKeySummary {
            key_id: self.key_id,
            studio_id: self.studio_id,
            key_prefix: self.key_prefix.clone(),
            scopes: self.scopes.clone(),
            state: self.state,
            created_at: self.created_at,
            created_by: self.created_by,
            expires_at: self.expires_at,
            overlap_expires_at: self.overlap_expires_at,
            expired_at: self.expired_at,
            rotated_from: self.rotated_from,
            replaced_by: self.replaced_by,
            last_used_at: self.last_used_at,
            revoked_at: self.revoked_at,
            revoked_by: self.revoked_by,
            revocation_reason: self.revocation_reason.clone(),
        }
    }
}

impl fmt::Debug for StoredKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredKey")
            .field("key_id", &self.key_id)
            .field("studio_id", &self.studio_id)
            .field("key_prefix", &self.key_prefix)
            .field("verifier", &"[REDACTED]")
            .field("scopes", &self.scopes)
            .field("state", &self.state)
            .finish()
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // Persisted registration metadata for operator and audit lookups.
struct StudioRecord {
    name: String,
    callback_url: String,
    adapter_version: String,
    game_build_version: String,
    status: StudioStatus,
    created_at: DateTime<Utc>,
}

#[derive(Clone)]
struct IdempotencyRecord {
    fingerprint: String,
    vault_reference: VaultReference,
    studio_id: Uuid,
    key_id: Uuid,
    key_prefix: String,
    scopes: Vec<String>,
    created_at: DateTime<Utc>,
}

#[derive(Default)]
struct ServiceState {
    studios: HashMap<Uuid, StudioRecord>,
    keys_by_id: HashMap<Uuid, StoredKey>,
    keys_by_studio: HashMap<Uuid, Vec<Uuid>>,
    verifier_index: HashMap<String, Uuid>,
    idempotency: HashMap<String, IdempotencyRecord>,
    audit_events: Vec<StudioAuditEvent>,
}

impl ServiceState {
    fn refresh_key(&mut self, key_id: Uuid, now: DateTime<Utc>) -> Option<StudioAuditEvent> {
        let event = match self.keys_by_id.get_mut(&key_id) {
            Some(record) => refresh_record(record, now),
            None => None,
        };
        if let Some(ref audit) = event {
            self.audit_events.push(audit.clone());
        }
        event
    }
}

fn refresh_record(record: &mut StoredKey, now: DateTime<Utc>) -> Option<StudioAuditEvent> {
    if matches!(
        record.state,
        StudioKeyState::Expired | StudioKeyState::Revoked
    ) {
        return None;
    }

    let absolute_expired = record.expires_at.map(|t| t <= now).unwrap_or(false);
    let overlap_expired = record.state == StudioKeyState::Overlapping
        && record.overlap_expires_at.map(|t| t <= now).unwrap_or(false);
    if !absolute_expired && !overlap_expired {
        return None;
    }

    record.state = StudioKeyState::Expired;
    record.expired_at = Some(now);
    Some(StudioAuditEvent {
        event_id: Uuid::new_v4(),
        action: StudioAuditAction::KeyExpired,
        outcome: StudioAuditOutcome::Succeeded,
        studio_id: Some(record.studio_id),
        key_id: Some(record.key_id),
        related_key_id: None,
        actor_id: None,
        occurred_at: now,
        reason: None,
        detail: Some(if overlap_expired {
            "rotation overlap window elapsed".to_string()
        } else {
            "key expiry timestamp reached".to_string()
        }),
    })
}

fn rejected_verification_event(
    studio_id: Option<Uuid>,
    key_id: Option<Uuid>,
    now: DateTime<Utc>,
    detail: &str,
) -> StudioAuditEvent {
    StudioAuditEvent {
        event_id: Uuid::new_v4(),
        action: StudioAuditAction::KeyVerificationRejected,
        outcome: StudioAuditOutcome::Rejected,
        studio_id,
        key_id,
        related_key_id: None,
        actor_id: None,
        occurred_at: now,
        reason: None,
        detail: Some(detail.to_string()),
    }
}

/// Studio key lifecycle service. In-memory registry guarded by a mutex so the
/// idempotency, overlap-window, and audit invariants hold under concurrency.
pub struct StudioKeyService {
    state: Mutex<ServiceState>,
    clock: Arc<dyn Clock>,
    vault: Arc<dyn SecretVault>,
}

impl fmt::Debug for StudioKeyService {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StudioKeyService")
            .field("clock", &"dyn Clock")
            .field("vault", &"dyn SecretVault")
            .finish()
    }
}

impl Default for StudioKeyService {
    fn default() -> Self {
        Self::new()
    }
}

impl StudioKeyService {
    pub fn new() -> Self {
        Self::with_dependencies(Arc::new(SystemClock), Arc::new(InMemorySecretVault::new()))
    }

    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self::with_dependencies(clock, Arc::new(InMemorySecretVault::new()))
    }

    pub fn with_vault(vault: Arc<dyn SecretVault>) -> Self {
        Self::with_dependencies(Arc::new(SystemClock), vault)
    }

    pub fn with_dependencies(clock: Arc<dyn Clock>, vault: Arc<dyn SecretVault>) -> Self {
        Self {
            state: Mutex::new(ServiceState::default()),
            clock,
            vault,
        }
    }

    fn lock_state(&self) -> Result<std::sync::MutexGuard<'_, ServiceState>, StudioKeyError> {
        self.state.lock().map_err(|_| StudioKeyError::Internal {
            message: "studio key state lock poisoned".to_string(),
        })
    }

    /// Register a studio and issue its initial signing key. Idempotent on
    /// `Idempotency-Key`: replaying the same key with the same request returns
    /// the original response without issuing a second secret; replaying with a
    /// different request is rejected as `idempotency_conflict`.
    pub fn register_studio(
        &self,
        actor: Actor,
        request: RegisterStudioRequest,
        idempotency_key: &str,
    ) -> Result<RegisterStudioResponse, StudioKeyError> {
        require_operator(actor)?;

        let idempotency_key = validate_idempotency_key(idempotency_key)?;
        let name = validate_name(&request.name)?;
        let callback_url = validate_callback_url(&request.callback_url)?;
        let adapter_version = validate_semver("adapterVersion", &request.adapter_version)?;
        let game_build_version = validate_semver("gameBuildVersion", &request.game_build_version)?;
        let scopes =
            normalize_scopes("scopes", &request.scopes, Some(DEFAULT_REGISTRATION_SCOPES))?;
        let fingerprint = registration_fingerprint(
            actor.user_id,
            &idempotency_key,
            &name,
            &callback_url,
            &adapter_version,
            &game_build_version,
            &scopes,
        );

        let now = self.clock.now();
        let mut state = self.lock_state()?;

        if let Some(existing) = state.idempotency.get(&idempotency_key) {
            if existing.fingerprint != fingerprint {
                return Err(StudioKeyError::IdempotencyConflict);
            }
            let secret = self.vault.reveal(&existing.vault_reference)?;
            return Ok(RegisterStudioResponse {
                studio_id: existing.studio_id,
                key_id: existing.key_id,
                adapter_secret: secret.expose().to_string(),
                key_prefix: existing.key_prefix.clone(),
                scopes: existing.scopes.clone(),
                created_at: existing.created_at,
            });
        }

        let studio_id = Uuid::new_v4();
        let key_id = Uuid::new_v4();
        let secret = generate_secret();
        let verifier = secret_verifier(&secret);
        let key_prefix = key_prefix_for(&secret);
        let vault_reference = self.vault.protect(&secret)?;

        let studio = StudioRecord {
            name,
            callback_url,
            adapter_version,
            game_build_version,
            status: StudioStatus::Registered,
            created_at: now,
        };
        let key = StoredKey {
            key_id,
            studio_id,
            key_prefix: key_prefix.clone(),
            verifier: verifier.clone(),
            scopes: scopes.clone(),
            state: StudioKeyState::Active,
            created_at: now,
            created_by: actor.user_id,
            expires_at: None,
            overlap_expires_at: None,
            expired_at: None,
            rotated_from: None,
            replaced_by: None,
            last_used_at: None,
            revoked_at: None,
            revoked_by: None,
            revocation_reason: None,
        };

        state.studios.insert(studio_id, studio);
        state.keys_by_id.insert(key_id, key);
        state.keys_by_studio.insert(studio_id, vec![key_id]);
        state.verifier_index.insert(verifier, key_id);
        state.idempotency.insert(
            idempotency_key,
            IdempotencyRecord {
                fingerprint,
                vault_reference,
                studio_id,
                key_id,
                key_prefix: key_prefix.clone(),
                scopes: scopes.clone(),
                created_at: now,
            },
        );
        state.audit_events.push(StudioAuditEvent {
            event_id: Uuid::new_v4(),
            action: StudioAuditAction::StudioRegistered,
            outcome: StudioAuditOutcome::Succeeded,
            studio_id: Some(studio_id),
            key_id: Some(key_id),
            related_key_id: None,
            actor_id: Some(actor.user_id),
            occurred_at: now,
            reason: None,
            detail: Some("studio registered".to_string()),
        });
        state.audit_events.push(StudioAuditEvent {
            event_id: Uuid::new_v4(),
            action: StudioAuditAction::KeyProvisioned,
            outcome: StudioAuditOutcome::Succeeded,
            studio_id: Some(studio_id),
            key_id: Some(key_id),
            related_key_id: None,
            actor_id: Some(actor.user_id),
            occurred_at: now,
            reason: None,
            detail: Some("initial signing key issued".to_string()),
        });

        Ok(RegisterStudioResponse {
            studio_id,
            key_id,
            adapter_secret: secret.expose().to_string(),
            key_prefix,
            scopes,
            created_at: now,
        })
    }

    /// Provision an additional scoped signing key for a studio.
    pub fn provision_key(
        &self,
        actor: Actor,
        studio_id: Uuid,
        request: ProvisionKeyRequest,
    ) -> Result<ProvisionKeyResponse, StudioKeyError> {
        require_operator(actor)?;

        let now = self.clock.now();
        let scopes = normalize_scopes("scopes", &request.scopes, None)?;
        let expires_at = validate_future_expiry(request.expires_at, now)?;

        let mut state = self.lock_state()?;
        let studio = state
            .studios
            .get(&studio_id)
            .ok_or(StudioKeyError::StudioNotFound { studio_id })?;
        if !studio.status.allows_key_changes() {
            return Err(StudioKeyError::InvalidStudioState {
                state: studio.status.as_str().to_string(),
            });
        }

        let key_id = Uuid::new_v4();
        let secret = generate_secret();
        let verifier = secret_verifier(&secret);
        let key_prefix = key_prefix_for(&secret);
        let record = StoredKey {
            key_id,
            studio_id,
            key_prefix: key_prefix.clone(),
            verifier: verifier.clone(),
            scopes: scopes.clone(),
            state: StudioKeyState::Active,
            created_at: now,
            created_by: actor.user_id,
            expires_at,
            overlap_expires_at: None,
            expired_at: None,
            rotated_from: None,
            replaced_by: None,
            last_used_at: None,
            revoked_at: None,
            revoked_by: None,
            revocation_reason: None,
        };

        state.keys_by_id.insert(key_id, record);
        state
            .keys_by_studio
            .entry(studio_id)
            .or_default()
            .push(key_id);
        state.verifier_index.insert(verifier, key_id);
        state.audit_events.push(StudioAuditEvent {
            event_id: Uuid::new_v4(),
            action: StudioAuditAction::KeyProvisioned,
            outcome: StudioAuditOutcome::Succeeded,
            studio_id: Some(studio_id),
            key_id: Some(key_id),
            related_key_id: None,
            actor_id: Some(actor.user_id),
            occurred_at: now,
            reason: None,
            detail: Some("additional signing key provisioned".to_string()),
        });

        Ok(ProvisionKeyResponse {
            studio_id,
            key_id,
            adapter_secret: secret.expose().to_string(),
            key_prefix,
            scopes,
            expires_at,
            created_at: now,
        })
    }

    /// Rotate an active key. The old key remains accepted during the overlap
    /// window (default 24 hours, maximum 7 days) and is then rejected as
    /// expired. A zero-second overlap rejects the old key immediately.
    pub fn rotate_key(
        &self,
        actor: Actor,
        studio_id: Uuid,
        key_id: Uuid,
        request: RotateKeyRequest,
    ) -> Result<RotateKeyResponse, StudioKeyError> {
        require_operator(actor)?;

        let now = self.clock.now();
        let reason = validate_optional_reason("reason", request.reason.as_deref())?;
        let overlap_seconds = request
            .overlap_seconds
            .unwrap_or(DEFAULT_KEY_OVERLAP_SECONDS);
        if !(0..=MAX_KEY_OVERLAP_SECONDS).contains(&overlap_seconds) {
            return Err(StudioKeyError::Validation {
                field: "overlapSeconds",
                message: format!("must be between 0 and {MAX_KEY_OVERLAP_SECONDS} seconds"),
            });
        }
        let requested_scopes = match request.scopes.as_ref() {
            Some(scopes) => Some(normalize_scopes("scopes", scopes, None)?),
            None => None,
        };
        let requested_expiry = validate_future_expiry(request.expires_at, now)?;

        let mut state = self.lock_state()?;
        let studio = state
            .studios
            .get(&studio_id)
            .ok_or(StudioKeyError::StudioNotFound { studio_id })?;
        if !studio.status.allows_key_changes() {
            return Err(StudioKeyError::InvalidStudioState {
                state: studio.status.as_str().to_string(),
            });
        }

        let key_studio = state
            .keys_by_id
            .get(&key_id)
            .map(|key| key.studio_id)
            .ok_or(StudioKeyError::KeyNotFound { key_id })?;
        if key_studio != studio_id {
            return Err(StudioKeyError::KeyNotFound { key_id });
        }

        let _ = state.refresh_key(key_id, now);

        let old = state
            .keys_by_id
            .get(&key_id)
            .ok_or(StudioKeyError::KeyNotFound { key_id })?
            .clone();
        if old.state != StudioKeyState::Active {
            return Err(StudioKeyError::InvalidKeyState {
                key_id,
                state: old.state,
            });
        }

        let new_key_id = Uuid::new_v4();
        let secret = generate_secret();
        let verifier = secret_verifier(&secret);
        let key_prefix = key_prefix_for(&secret);
        let scopes = requested_scopes.unwrap_or_else(|| old.scopes.clone());
        let expires_at = requested_expiry.or(old.expires_at);

        let overlap_deadline = now + Duration::seconds(overlap_seconds);
        let old_key_expires_at = old
            .expires_at
            .map(|expires| expires.min(overlap_deadline))
            .unwrap_or(overlap_deadline);
        let old_expires_immediately = overlap_seconds == 0 || old_key_expires_at <= now;

        let new_key = StoredKey {
            key_id: new_key_id,
            studio_id,
            key_prefix: key_prefix.clone(),
            verifier: verifier.clone(),
            scopes: scopes.clone(),
            state: StudioKeyState::Active,
            created_at: now,
            created_by: actor.user_id,
            expires_at,
            overlap_expires_at: None,
            expired_at: None,
            rotated_from: Some(key_id),
            replaced_by: None,
            last_used_at: None,
            revoked_at: None,
            revoked_by: None,
            revocation_reason: None,
        };

        {
            let old_record = state
                .keys_by_id
                .get_mut(&key_id)
                .ok_or(StudioKeyError::KeyNotFound { key_id })?;
            old_record.replaced_by = Some(new_key_id);
            old_record.overlap_expires_at = Some(old_key_expires_at);
            if old_expires_immediately {
                old_record.state = StudioKeyState::Expired;
                old_record.expired_at = Some(now);
            } else {
                old_record.state = StudioKeyState::Overlapping;
            }
        }

        state.keys_by_id.insert(new_key_id, new_key);
        state
            .keys_by_studio
            .entry(studio_id)
            .or_default()
            .push(new_key_id);
        state.verifier_index.insert(verifier, new_key_id);
        state.audit_events.push(StudioAuditEvent {
            event_id: Uuid::new_v4(),
            action: StudioAuditAction::KeyRotated,
            outcome: StudioAuditOutcome::Succeeded,
            studio_id: Some(studio_id),
            key_id: Some(new_key_id),
            related_key_id: Some(key_id),
            actor_id: Some(actor.user_id),
            occurred_at: now,
            reason,
            detail: Some(format!("key rotated with {overlap_seconds} second overlap")),
        });

        Ok(RotateKeyResponse {
            studio_id,
            key_id: new_key_id,
            rotated_from_key_id: key_id,
            old_key_expires_at,
            overlap_seconds,
            adapter_secret: secret.expose().to_string(),
            key_prefix,
            scopes,
            expires_at,
            created_at: now,
        })
    }

    /// Revoke a key. Repeated revocation is idempotent and does not append a
    /// duplicate audit event.
    pub fn revoke_key(
        &self,
        actor: Actor,
        studio_id: Uuid,
        key_id: Uuid,
        request: RevokeKeyRequest,
    ) -> Result<RevokeKeyResponse, StudioKeyError> {
        require_operator(actor)?;

        let reason = validate_required_reason("reason", &request.reason)?;
        let now = self.clock.now();
        let mut state = self.lock_state()?;
        if !state.studios.contains_key(&studio_id) {
            return Err(StudioKeyError::StudioNotFound { studio_id });
        }
        let key_studio = state
            .keys_by_id
            .get(&key_id)
            .map(|key| key.studio_id)
            .ok_or(StudioKeyError::KeyNotFound { key_id })?;
        if key_studio != studio_id {
            return Err(StudioKeyError::KeyNotFound { key_id });
        }

        let _ = state.refresh_key(key_id, now);

        let already_revoked = match state.keys_by_id.get(&key_id) {
            Some(record) if record.state == StudioKeyState::Revoked => true,
            Some(_) => false,
            None => return Err(StudioKeyError::KeyNotFound { key_id }),
        };

        if !already_revoked {
            let record = state
                .keys_by_id
                .get_mut(&key_id)
                .ok_or(StudioKeyError::KeyNotFound { key_id })?;
            record.state = StudioKeyState::Revoked;
            record.revoked_at = Some(now);
            record.revoked_by = Some(actor.user_id);
            record.revocation_reason = Some(reason.clone());
            state.audit_events.push(StudioAuditEvent {
                event_id: Uuid::new_v4(),
                action: StudioAuditAction::KeyRevoked,
                outcome: StudioAuditOutcome::Succeeded,
                studio_id: Some(studio_id),
                key_id: Some(key_id),
                related_key_id: None,
                actor_id: Some(actor.user_id),
                occurred_at: now,
                reason: Some(reason),
                detail: Some("key revoked".to_string()),
            });
        }

        let summary = state
            .keys_by_id
            .get(&key_id)
            .ok_or(StudioKeyError::KeyNotFound { key_id })?
            .summary();
        Ok(RevokeKeyResponse {
            key: summary,
            already_revoked,
        })
    }

    /// Verify a presented studio signing key for a studio and required scope.
    /// Rejections are audited with a stable reason code and never include the
    /// presented key material.
    pub fn verify_key(
        &self,
        studio_id: Uuid,
        presented_secret: Option<&str>,
        required_scope: &str,
    ) -> Result<AuthenticatedStudioKey, StudioKeyError> {
        let now = self.clock.now();
        let mut state = self.lock_state()?;

        let presented = match presented_secret {
            Some(secret) if !secret.trim().is_empty() => secret.trim(),
            _ => {
                state.audit_events.push(rejected_verification_event(
                    Some(studio_id),
                    None,
                    now,
                    "missing_credential",
                ));
                return Err(StudioKeyError::MissingCredential);
            }
        };

        let verifier = secret_verifier_for_str(presented);
        let key_id = match state.verifier_index.get(&verifier).copied() {
            Some(key_id) => key_id,
            None => {
                state.audit_events.push(rejected_verification_event(
                    Some(studio_id),
                    None,
                    now,
                    "invalid_key",
                ));
                return Err(StudioKeyError::InvalidKey);
            }
        };

        let stored_verifier_matches = state
            .keys_by_id
            .get(&key_id)
            .map(|record| record.verifier == verifier)
            .unwrap_or(false);
        if !stored_verifier_matches {
            state.audit_events.push(rejected_verification_event(
                Some(studio_id),
                None,
                now,
                "invalid_key",
            ));
            return Err(StudioKeyError::InvalidKey);
        }

        let _ = state.refresh_key(key_id, now);

        let (record_studio_id, record_state, scopes) = {
            let record = state
                .keys_by_id
                .get(&key_id)
                .ok_or(StudioKeyError::InvalidKey)?;
            (record.studio_id, record.state, record.scopes.clone())
        };

        if record_studio_id != studio_id {
            state.audit_events.push(rejected_verification_event(
                Some(studio_id),
                Some(key_id),
                now,
                "invalid_key",
            ));
            return Err(StudioKeyError::InvalidKey);
        }

        match record_state {
            StudioKeyState::Expired => {
                state.audit_events.push(rejected_verification_event(
                    Some(studio_id),
                    Some(key_id),
                    now,
                    "key_expired",
                ));
                return Err(StudioKeyError::KeyExpired { key_id });
            }
            StudioKeyState::Revoked => {
                state.audit_events.push(rejected_verification_event(
                    Some(studio_id),
                    Some(key_id),
                    now,
                    "key_revoked",
                ));
                return Err(StudioKeyError::KeyRevoked { key_id });
            }
            StudioKeyState::Active | StudioKeyState::Overlapping => {}
        }

        if required_scope.trim().is_empty() || !scopes.iter().any(|scope| scope == required_scope) {
            state.audit_events.push(rejected_verification_event(
                Some(studio_id),
                Some(key_id),
                now,
                &format!("insufficient_scope:{required_scope}"),
            ));
            return Err(StudioKeyError::InsufficientScope {
                required: required_scope.to_string(),
            });
        }

        if let Some(record) = state.keys_by_id.get_mut(&key_id) {
            record.last_used_at = Some(now);
        }

        Ok(AuthenticatedStudioKey {
            studio_id,
            key_id,
            scopes,
            verified_at: now,
        })
    }

    /// Operator view of all key metadata for a studio. Never includes key
    /// material or verifiers.
    pub fn list_keys(
        &self,
        actor: Actor,
        studio_id: Uuid,
    ) -> Result<Vec<StudioKeySummary>, StudioKeyError> {
        require_operator(actor)?;
        let now = self.clock.now();
        let mut state = self.lock_state()?;
        if !state.studios.contains_key(&studio_id) {
            return Err(StudioKeyError::StudioNotFound { studio_id });
        }
        let key_ids = state
            .keys_by_studio
            .get(&studio_id)
            .cloned()
            .unwrap_or_default();
        for key_id in key_ids {
            let _ = state.refresh_key(key_id, now);
        }
        let summaries = state
            .keys_by_studio
            .get(&studio_id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| state.keys_by_id.get(id))
                    .map(StoredKey::summary)
                    .collect()
            })
            .unwrap_or_default();
        Ok(summaries)
    }

    /// Operator view of audited lifecycle and rejected-verification events for
    /// a studio, oldest first.
    pub fn list_audit_events(
        &self,
        actor: Actor,
        studio_id: Uuid,
    ) -> Result<Vec<StudioAuditEvent>, StudioKeyError> {
        require_operator(actor)?;
        let state = self.lock_state()?;
        if !state.studios.contains_key(&studio_id) {
            return Err(StudioKeyError::StudioNotFound { studio_id });
        }
        Ok(state
            .audit_events
            .iter()
            .filter(|event| event.studio_id == Some(studio_id))
            .cloned()
            .collect())
    }

    /// Maintenance sweep that expires any overdue keys and returns the newly
    /// expired key summaries. Verification and listing also apply expiry
    /// lazily, so this is not required for enforcement.
    pub fn expire_overdue_keys(
        &self,
        actor: Actor,
    ) -> Result<Vec<StudioKeySummary>, StudioKeyError> {
        require_operator(actor)?;
        let now = self.clock.now();
        let mut state = self.lock_state()?;
        let key_ids: Vec<Uuid> = state.keys_by_id.keys().copied().collect();
        let mut expired = Vec::new();
        for key_id in key_ids {
            if state.refresh_key(key_id, now).is_some() {
                if let Some(record) = state.keys_by_id.get(&key_id) {
                    if record.state == StudioKeyState::Expired {
                        expired.push(record.summary());
                    }
                }
            }
        }
        Ok(expired)
    }
}

fn require_operator(actor: Actor) -> Result<(), StudioKeyError> {
    if actor.is_operator {
        Ok(())
    } else {
        Err(StudioKeyError::Forbidden {
            message: "operator role required for studio key management".to_string(),
        })
    }
}

fn generate_secret() -> SecretMaterial {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    SecretMaterial(format!(
        "{}{}",
        STUDIO_KEY_PREFIX,
        URL_SAFE_NO_PAD.encode(bytes)
    ))
}

fn key_prefix_for(secret: &SecretMaterial) -> String {
    secret.expose().chars().take(MAX_KEY_PREFIX_CHARS).collect()
}

fn secret_verifier(secret: &SecretMaterial) -> String {
    secret_verifier_for_str(secret.expose())
}

fn secret_verifier_for_str(secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(SECRET_VERIFIER_DOMAIN);
    hasher.update(secret.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn validate_idempotency_key(raw: &str) -> Result<String, StudioKeyError> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(StudioKeyError::Validation {
            field: "Idempotency-Key",
            message: "header is required for registration".to_string(),
        });
    }
    if value.len() > 256 {
        return Err(StudioKeyError::Validation {
            field: "Idempotency-Key",
            message: "must be at most 256 characters".to_string(),
        });
    }
    if value.chars().any(char::is_control) {
        return Err(StudioKeyError::Validation {
            field: "Idempotency-Key",
            message: "must not contain control characters".to_string(),
        });
    }
    Ok(value.to_string())
}

fn validate_name(raw: &str) -> Result<String, StudioKeyError> {
    let value = raw.trim();
    if value.is_empty() {
        return Err(StudioKeyError::Validation {
            field: "name",
            message: "must not be empty".to_string(),
        });
    }
    if value.chars().count() > 128 {
        return Err(StudioKeyError::Validation {
            field: "name",
            message: "must be at most 128 characters".to_string(),
        });
    }
    if value.chars().any(char::is_control) {
        return Err(StudioKeyError::Validation {
            field: "name",
            message: "must not contain control characters".to_string(),
        });
    }
    Ok(value.to_string())
}

fn validate_callback_url(raw: &str) -> Result<String, StudioKeyError> {
    let value = raw.trim();
    if !value.starts_with("https://") {
        return Err(StudioKeyError::Validation {
            field: "callbackUrl",
            message: "adapter endpoints must use HTTPS (https://...)".to_string(),
        });
    }
    if value.len() > 2048 {
        return Err(StudioKeyError::Validation {
            field: "callbackUrl",
            message: "must be at most 2048 characters".to_string(),
        });
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(StudioKeyError::Validation {
            field: "callbackUrl",
            message: "must not contain whitespace or control characters".to_string(),
        });
    }
    let authority = value["https://".len()..]
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if authority.is_empty() || authority.starts_with(':') {
        return Err(StudioKeyError::Validation {
            field: "callbackUrl",
            message: "must include a host".to_string(),
        });
    }
    if authority.contains('@') {
        return Err(StudioKeyError::Validation {
            field: "callbackUrl",
            message: "must not embed credentials".to_string(),
        });
    }
    Ok(value.to_string())
}

fn validate_semver(field: &'static str, raw: &str) -> Result<String, StudioKeyError> {
    let value = raw.trim();
    let parts: Vec<&str> = value.split('.').collect();
    let valid = (2..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        return Err(StudioKeyError::Validation {
            field,
            message: "must be a semantic version (major.minor[.patch])".to_string(),
        });
    }
    Ok(value.to_string())
}

fn normalize_scopes(
    field: &'static str,
    raw: &[String],
    default_if_empty: Option<&[&str]>,
) -> Result<Vec<String>, StudioKeyError> {
    let mut normalized = BTreeSet::new();
    for candidate in raw {
        let scope = candidate.trim();
        if scope.is_empty() {
            return Err(StudioKeyError::Validation {
                field,
                message: "scope entries must not be empty".to_string(),
            });
        }
        if !SUPPORTED_SCOPES.contains(&scope) {
            return Err(StudioKeyError::Validation {
                field,
                message: format!(
                    "unsupported scope `{scope}`; supported scopes: {}",
                    SUPPORTED_SCOPES.join(", ")
                ),
            });
        }
        normalized.insert(scope.to_string());
    }
    if normalized.is_empty() {
        if let Some(defaults) = default_if_empty {
            return Ok(defaults.iter().map(|scope| (*scope).to_string()).collect());
        }
        return Err(StudioKeyError::Validation {
            field,
            message: "must contain at least one scope".to_string(),
        });
    }
    Ok(normalized.into_iter().collect())
}

fn validate_future_expiry(
    expires_at: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, StudioKeyError> {
    if let Some(expiry) = expires_at {
        if expiry <= now {
            return Err(StudioKeyError::Validation {
                field: "expiresAt",
                message: "must be in the future".to_string(),
            });
        }
    }
    Ok(expires_at)
}

fn validate_required_reason(field: &'static str, raw: &str) -> Result<String, StudioKeyError> {
    let reason = validate_optional_reason(field, Some(raw))?;
    reason.ok_or_else(|| StudioKeyError::Validation {
        field,
        message: "must not be empty".to_string(),
    })
}

fn validate_optional_reason(
    field: &'static str,
    raw: Option<&str>,
) -> Result<Option<String>, StudioKeyError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let value = raw.trim();
    if value.is_empty() {
        return Err(StudioKeyError::Validation {
            field,
            message: "must not be empty".to_string(),
        });
    }
    if value.chars().count() > 256 {
        return Err(StudioKeyError::Validation {
            field,
            message: "must be at most 256 characters".to_string(),
        });
    }
    if value.chars().any(char::is_control) {
        return Err(StudioKeyError::Validation {
            field,
            message: "must not contain control characters".to_string(),
        });
    }
    Ok(Some(value.to_string()))
}

fn registration_fingerprint(
    actor_id: Uuid,
    idempotency_key: &str,
    name: &str,
    callback_url: &str,
    adapter_version: &str,
    game_build_version: &str,
    scopes: &[String],
) -> String {
    let canonical = serde_json::json!({
        "actorId": actor_id,
        "idempotencyKey": idempotency_key,
        "name": name,
        "callbackUrl": callback_url,
        "adapterVersion": adapter_version,
        "gameBuildVersion": game_build_version,
        "scopes": scopes,
    });
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string().as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_verifier_only_and_redacted_from_debug() {
        let service = StudioKeyService::new();
        let actor = Actor::operator(Uuid::new_v4());
        let response = service
            .register_studio(
                actor,
                RegisterStudioRequest {
                    name: "Arena Studio".to_string(),
                    callback_url: "https://studio.example.com/adapter".to_string(),
                    adapter_version: "1.0.0".to_string(),
                    game_build_version: "2.1.0".to_string(),
                    scopes: vec![],
                },
                "idem-1",
            )
            .expect("registration succeeds");

        assert!(response.adapter_secret.starts_with(STUDIO_KEY_PREFIX));
        let debug = format!("{response:?}");
        assert!(!debug.contains(&response.adapter_secret));
        assert!(debug.contains("[REDACTED]"));

        let state = service.state.lock().expect("state lock");
        let stored = state
            .keys_by_id
            .get(&response.key_id)
            .expect("stored key exists");
        assert!(!stored.verifier.contains(&response.adapter_secret));
        assert_eq!(
            stored.verifier,
            secret_verifier_for_str(&response.adapter_secret)
        );
        assert!(!format!("{stored:?}").contains(&stored.verifier));
        for record in state.idempotency.values() {
            assert!(!record
                .vault_reference
                .as_str()
                .contains(&response.adapter_secret));
        }
        for event in &state.audit_events {
            let serialized = serde_json::to_string(event).unwrap();
            assert!(!serialized.contains(&response.adapter_secret));
            assert!(!serialized.contains(&stored.verifier));
        }
    }
}
