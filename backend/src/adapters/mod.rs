//! Game adapter contract and version negotiation.
//!
//! Authoritative owner: ArenaX Integrations team. Studios own their adapter
//! implementation; ArenaX owns the contract, version negotiation, and the
//! callback path. This module is dependency-free of the HTTP layer so both the
//! production integration service and the reusable conformance harness exercise
//! the exact same validation rules.
//!
//! Contract operations:
//! - `POST /v1/adapter/events` — ArenaX delivers an event; the adapter
//!   deduplicates on `eventId` and acknowledges only after durable persistence.
//! - `POST /v1/adapter/health` — health check contract.
//!
//! Compatibility: requests carry `X-ArenaX-Contract-Version`. The current and
//! previous minor versions of the active major version are accepted; the
//! previous minor is accepted with a deprecation warning. Everything else is
//! rejected with an explicit typed error.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;
use std::str::FromStr;
use thiserror::Error;

/// Header carrying the negotiated adapter contract version.
pub const CONTRACT_VERSION_HEADER: &str = "X-ArenaX-Contract-Version";
/// Contract versions currently accepted and the previous minor still supported.
pub const CURRENT_CONTRACT_VERSION: &str = "1.1.0";
pub const PREVIOUS_MINOR_CONTRACT_VERSION: &str = "1.0.0";

pub const ADAPTER_EVENTS_PATH: &str = "/v1/adapter/events";
pub const ADAPTER_HEALTH_PATH: &str = "/v1/adapter/health";

/// A semantic contract version (`major.minor[.patch]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContractVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl ContractVersion {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parse `major.minor` or `major.minor.patch`. Anything else is rejected
    /// rather than guessed, so a typo cannot silently select the wrong contract.
    pub fn parse(input: &str) -> Result<Self, AdapterContractError> {
        let raw = input.trim();
        let parts: Vec<&str> = raw.split('.').collect();
        if parts.len() < 2 || parts.len() > 3 || parts.iter().any(|part| part.is_empty()) {
            return Err(AdapterContractError::MalformedContractVersion {
                value: input.to_string(),
            });
        }
        let parse_part = |part: &str| -> Result<u32, AdapterContractError> {
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(AdapterContractError::MalformedContractVersion {
                    value: input.to_string(),
                });
            }
            part.parse::<u32>()
                .map_err(|_| AdapterContractError::MalformedContractVersion {
                    value: input.to_string(),
                })
        };
        let major = parse_part(parts[0])?;
        let minor = parse_part(parts[1])?;
        let patch = if parts.len() == 3 {
            parse_part(parts[2])?
        } else {
            0
        };
        Ok(Self {
            major,
            minor,
            patch,
        })
    }

    pub fn major_minor(self) -> (u32, u32) {
        (self.major, self.minor)
    }
}

impl fmt::Display for ContractVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for ContractVersion {
    type Err = AdapterContractError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// Supported compatibility window for a contract major version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractCompatibilityPolicy {
    pub current: ContractVersion,
    pub previous_minor: ContractVersion,
}

impl Default for ContractCompatibilityPolicy {
    fn default() -> Self {
        Self {
            current: ContractVersion::parse(CURRENT_CONTRACT_VERSION)
                .expect("built-in current contract version is valid"),
            previous_minor: ContractVersion::parse(PREVIOUS_MINOR_CONTRACT_VERSION)
                .expect("built-in previous minor contract version is valid"),
        }
    }
}

impl ContractCompatibilityPolicy {
    pub fn new(current: ContractVersion, previous_minor: ContractVersion) -> Self {
        Self {
            current,
            previous_minor,
        }
    }

    pub fn supported_versions(&self) -> Vec<String> {
        vec![self.current.to_string(), self.previous_minor.to_string()]
    }

    /// Negotiate `X-ArenaX-Contract-Version`.
    ///
    /// - current minor -> accepted
    /// - previous minor -> accepted with deprecation warning
    /// - missing / malformed / any other version -> explicit typed rejection
    pub fn negotiate(
        &self,
        header_value: Option<&str>,
    ) -> Result<NegotiatedContract, AdapterContractError> {
        let raw = header_value.ok_or(AdapterContractError::MissingContractVersion)?;
        if raw.trim().is_empty() {
            return Err(AdapterContractError::MissingContractVersion);
        }
        let version = ContractVersion::parse(raw)?;

        if version.major == self.current.major && version.minor == self.current.minor {
            return Ok(NegotiatedContract {
                version,
                deprecated: false,
                warning: None,
            });
        }

        if version.major == self.previous_minor.major && version.minor == self.previous_minor.minor
        {
            return Ok(NegotiatedContract {
                version,
                deprecated: true,
                warning: Some(format!(
                    "contract version {} is within the previous minor support window; upgrade to {}",
                    version, self.current
                )),
            });
        }

        Err(AdapterContractError::UnsupportedContractVersion {
            requested: version.to_string(),
            supported: self.supported_versions(),
        })
    }
}

/// Outcome of a successful version negotiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegotiatedContract {
    pub version: ContractVersion,
    pub deprecated: bool,
    pub warning: Option<String>,
}

impl NegotiatedContract {
    /// Value for the HTTP `Warning` response header when a previous minor
    /// version is still being served.
    pub fn warning_header(&self) -> Option<String> {
        self.warning
            .as_ref()
            .map(|warning| format!("299 - \"{}\"", warning.replace('"', "'")))
    }
}

/// Wire event payload as sent by ArenaX to a studio adapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterEvent {
    #[serde(rename = "eventId")]
    pub event_id: String,
    #[serde(rename = "type")]
    pub event_type: String,
    #[serde(rename = "occurredAt")]
    pub occurred_at: String,
    pub data: Value,
}

/// Event after contract validation, with the timestamp normalized to UTC.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedAdapterEvent {
    pub event_id: String,
    pub event_type: String,
    pub occurred_at: DateTime<Utc>,
    pub data: Value,
}

impl ValidatedAdapterEvent {
    /// Serialize back to the wire shape, always emitting `occurredAt` as a UTC
    /// RFC 3339 instant with a `Z` offset.
    pub fn to_event(&self) -> AdapterEvent {
        AdapterEvent {
            event_id: self.event_id.clone(),
            event_type: self.event_type.clone(),
            occurred_at: format_utc(self.occurred_at),
            data: self.data.clone(),
        }
    }

    /// Deterministic representation used for duplicate-delivery conflict
    /// detection. Two deliveries with the same `eventId` and identical content
    /// are safe replays; identical ids with different content are a conflict.
    pub fn fingerprint(&self) -> String {
        serde_json::to_string(&self.to_event()).unwrap_or_default()
    }
}

/// Health status reported by a studio adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Healthy,
    Degraded,
}

impl FromStr for HealthStatus {
    type Err = AdapterContractError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "healthy" => Ok(Self::Healthy),
            "degraded" => Ok(Self::Degraded),
            other => Err(AdapterContractError::InvalidField {
                field: "status",
                message: format!("unsupported health status `{other}`"),
            }),
        }
    }
}

/// Validated health response returned by an adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatedAdapterHealth {
    pub status: HealthStatus,
    pub contract_version: ContractVersion,
    pub checked_at: DateTime<Utc>,
}

/// Input handed to an adapter for a health check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthCheckRequest {
    pub studio_id: String,
    pub contract: NegotiatedContract,
}

/// Acknowledge a delivered event. `duplicate` is true when the adapter
/// recognized the `eventId` from an earlier successful delivery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdapterAck {
    pub event_id: String,
    pub duplicate: bool,
}

/// Contract operations a studio adapter must implement.
pub trait GameAdapter: Send + Sync {
    /// Deliver an event to the adapter. Implementations must:
    /// - treat `event.event_id` as the idempotency key,
    /// - return success only after durable persistence,
    /// - return `DuplicateConflict` when the same id is reused with different
    ///   content.
    fn deliver_event(
        &self,
        event: ValidatedAdapterEvent,
    ) -> Result<AdapterAck, AdapterContractError>;

    /// Answer a health check.
    fn health(
        &self,
        request: HealthCheckRequest,
    ) -> Result<ValidatedAdapterHealth, AdapterContractError>;
}

/// Result of an adapter contract invocation, carrying the negotiated version
/// so callers can emit deprecation warnings on the response.
#[derive(Debug, Clone, PartialEq)]
pub enum AdapterInvocation {
    Event {
        negotiated: NegotiatedContract,
        ack: AdapterAck,
    },
    Health {
        negotiated: NegotiatedContract,
        health: ValidatedAdapterHealth,
    },
}

impl AdapterInvocation {
    pub fn negotiated(&self) -> &NegotiatedContract {
        match self {
            AdapterInvocation::Event { negotiated, .. } => negotiated,
            AdapterInvocation::Health { negotiated, .. } => negotiated,
        }
    }
}

/// Typed, actionable errors returned at the adapter contract boundary.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AdapterContractError {
    #[error("missing required header `{CONTRACT_VERSION_HEADER}`")]
    MissingContractVersion,

    #[error("malformed contract version `{value}`; expected major.minor[.patch]")]
    MalformedContractVersion { value: String },

    #[error(
        "unsupported contract version `{requested}`; supported versions: {}",
        supported.join(", ")
    )]
    UnsupportedContractVersion {
        requested: String,
        supported: Vec<String>,
    },

    #[error("malformed payload: {message}")]
    MalformedPayload { message: String },

    #[error("missing required field `{field}`")]
    MissingField { field: &'static str },

    #[error("invalid field `{field}`: {message}")]
    InvalidField {
        field: &'static str,
        message: String,
    },

    #[error("event `{event_id}` was already delivered with a different payload")]
    DuplicateConflict { event_id: String },

    #[error("adapter timed out during `{operation}`")]
    Timeout { operation: &'static str },

    #[error("adapter unavailable: {message}")]
    Unavailable { message: String },
}

impl AdapterContractError {
    /// Stable machine-readable error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingContractVersion => "missing_contract_version",
            Self::MalformedContractVersion { .. } => "malformed_contract_version",
            Self::UnsupportedContractVersion { .. } => "unsupported_contract_version",
            Self::MalformedPayload { .. } => "malformed_payload",
            Self::MissingField { .. } => "missing_field",
            Self::InvalidField { .. } => "invalid_field",
            Self::DuplicateConflict { .. } => "duplicate_conflict",
            Self::Timeout { .. } => "adapter_timeout",
            Self::Unavailable { .. } => "adapter_unavailable",
        }
    }

    /// HTTP status the contract boundary maps this error to.
    pub fn status_code(&self) -> u16 {
        match self {
            Self::MissingContractVersion
            | Self::MalformedContractVersion { .. }
            | Self::MalformedPayload { .. } => 400,
            Self::MissingField { .. } | Self::InvalidField { .. } => 422,
            Self::UnsupportedContractVersion { .. } => 426,
            Self::DuplicateConflict { .. } => 409,
            Self::Timeout { .. } => 504,
            Self::Unavailable { .. } => 503,
        }
    }

    /// Whether the caller may safely retry the same request (with the same
    /// `eventId`) after a backoff.
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Timeout { .. } | Self::Unavailable { .. })
    }

    /// Secret-free JSON body suitable for an HTTP error response.
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "code": self.code(),
            "message": self.to_string(),
            "status": self.status_code(),
            "retryable": self.retryable(),
        })
    }
}

/// Contract boundary shared by production callers and the conformance harness.
#[derive(Debug, Clone, Default)]
pub struct AdapterContract {
    policy: ContractCompatibilityPolicy,
}

impl AdapterContract {
    pub fn new(policy: ContractCompatibilityPolicy) -> Self {
        Self { policy }
    }

    pub fn policy(&self) -> &ContractCompatibilityPolicy {
        &self.policy
    }

    /// Negotiate the version, parse/validate the event, and deliver it.
    pub fn invoke_event(
        &self,
        adapter: &dyn GameAdapter,
        contract_version_header: Option<&str>,
        raw_payload: &[u8],
    ) -> Result<AdapterInvocation, AdapterContractError> {
        let negotiated = self.policy.negotiate(contract_version_header)?;
        let event = parse_adapter_event(raw_payload)?;
        let ack = adapter.deliver_event(event)?;
        Ok(AdapterInvocation::Event { negotiated, ack })
    }

    /// Negotiate the version, validate the health request, and query the adapter.
    pub fn invoke_health(
        &self,
        adapter: &dyn GameAdapter,
        contract_version_header: Option<&str>,
        raw_payload: &[u8],
    ) -> Result<AdapterInvocation, AdapterContractError> {
        let negotiated = self.policy.negotiate(contract_version_header)?;
        let studio_id = parse_health_request(raw_payload)?;
        let health = adapter.health(HealthCheckRequest {
            studio_id,
            contract: negotiated.clone(),
        })?;
        Ok(AdapterInvocation::Health { negotiated, health })
    }
}

/// Parse and validate a raw event payload.
pub fn parse_adapter_event(raw: &[u8]) -> Result<ValidatedAdapterEvent, AdapterContractError> {
    let object = parse_object(raw)?;

    let event_id = required_non_empty_string(&object, "eventId")?;
    let event_type = required_non_empty_string(&object, "type")?;
    let occurred_raw = required_non_empty_string(&object, "occurredAt")?;
    let occurred_at = parse_utc_timestamp("occurredAt", &occurred_raw)?;

    let data = match object.get("data") {
        None => return Err(AdapterContractError::MissingField { field: "data" }),
        Some(Value::Object(_)) => object.get("data").cloned().expect("checked presence above"),
        Some(_) => {
            return Err(AdapterContractError::InvalidField {
                field: "data",
                message: "must be a JSON object".to_string(),
            })
        }
    };

    Ok(ValidatedAdapterEvent {
        event_id,
        event_type,
        occurred_at,
        data,
    })
}

/// Parse a health response payload as documented for adapters.
pub fn parse_adapter_health(raw: &[u8]) -> Result<ValidatedAdapterHealth, AdapterContractError> {
    let object = parse_object(raw)?;
    let status_raw = required_non_empty_string(&object, "status")?;
    let status = HealthStatus::from_str(&status_raw)?;
    let version_raw = required_non_empty_string(&object, "contractVersion")?;
    let contract_version = ContractVersion::parse(&version_raw)?;
    let checked_raw = required_non_empty_string(&object, "checkedAt")?;
    let checked_at = parse_utc_timestamp("checkedAt", &checked_raw)?;
    Ok(ValidatedAdapterHealth {
        status,
        contract_version,
        checked_at,
    })
}

/// Parse the body of a health check request.
pub fn parse_health_request(raw: &[u8]) -> Result<String, AdapterContractError> {
    let object = parse_object(raw)?;
    required_non_empty_string(&object, "studioId")
}

fn parse_object(raw: &[u8]) -> Result<Map<String, Value>, AdapterContractError> {
    if raw.is_empty() {
        return Err(AdapterContractError::MalformedPayload {
            message: "payload is empty".to_string(),
        });
    }
    let value: Value =
        serde_json::from_slice(raw).map_err(|error| AdapterContractError::MalformedPayload {
            message: error.to_string(),
        })?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(AdapterContractError::MalformedPayload {
            message: "payload must be a JSON object".to_string(),
        }),
    }
}

fn required_non_empty_string(
    object: &Map<String, Value>,
    field: &'static str,
) -> Result<String, AdapterContractError> {
    match object.get(field) {
        None => Err(AdapterContractError::MissingField { field }),
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(value.clone()),
        Some(Value::String(_)) => Err(AdapterContractError::InvalidField {
            field,
            message: "must not be empty".to_string(),
        }),
        Some(_) => Err(AdapterContractError::InvalidField {
            field,
            message: "must be a non-empty string".to_string(),
        }),
    }
}

fn parse_utc_timestamp(
    field: &'static str,
    raw: &str,
) -> Result<DateTime<Utc>, AdapterContractError> {
    let parsed = DateTime::parse_from_rfc3339(raw.trim()).map_err(|_| {
        AdapterContractError::InvalidField {
            field,
            message: "must be an RFC 3339 UTC timestamp".to_string(),
        }
    })?;
    if parsed.offset().local_minus_utc() != 0 {
        return Err(AdapterContractError::InvalidField {
            field,
            message: "must use the UTC (`Z` / `+00:00`) offset".to_string(),
        });
    }
    Ok(parsed.with_timezone(&Utc))
}

fn format_utc(value: DateTime<Utc>) -> String {
    value.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_contract_versions_strictly() {
        assert_eq!(
            ContractVersion::parse("1.1.0").unwrap(),
            ContractVersion::new(1, 1, 0)
        );
        assert_eq!(
            ContractVersion::parse("1.0").unwrap(),
            ContractVersion::new(1, 0, 0)
        );
        assert!(ContractVersion::parse("1").is_err());
        assert!(ContractVersion::parse("1.x.0").is_err());
        assert!(ContractVersion::parse("").is_err());
    }

    #[test]
    fn negotiates_current_previous_and_unsupported_versions() {
        let policy = ContractCompatibilityPolicy::default();

        assert_eq!(
            policy.negotiate(None).unwrap_err(),
            AdapterContractError::MissingContractVersion
        );

        let current = policy.negotiate(Some("1.1.4")).unwrap();
        assert!(!current.deprecated);
        assert!(current.warning_header().is_none());

        let previous = policy.negotiate(Some("1.0.9")).unwrap();
        assert!(previous.deprecated);
        assert!(previous.warning_header().is_some());

        let unsupported = policy.negotiate(Some("2.0.0")).unwrap_err();
        assert_eq!(unsupported.code(), "unsupported_contract_version");
        assert_eq!(unsupported.status_code(), 426);
    }

    #[test]
    fn rejects_non_utc_and_malformed_timestamps() {
        let payload = br#"{"eventId":"evt-1","type":"match.result.finalized","occurredAt":"2026-12-22T10:15:30+02:00","data":{}}"#;
        let error = parse_adapter_event(payload).unwrap_err();
        assert_eq!(error.code(), "invalid_field");
        assert_eq!(error.status_code(), 422);

        let payload = br#"{"eventId":"evt-1","type":"match.result.finalized","occurredAt":"2026-12-22 10:15:30","data":{}}"#;
        let error = parse_adapter_event(payload).unwrap_err();
        assert_eq!(error.code(), "invalid_field");
    }
}
