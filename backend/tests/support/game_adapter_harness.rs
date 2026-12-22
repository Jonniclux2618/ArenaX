//! Reusable conformance harness for game adapters.
//!
//! The harness provides:
//! - a deterministic fake game provider (`FakeGameProvider`) that implements
//!   `GameAdapter`, persists events before acknowledging them, deduplicates on
//!   `eventId`, and can inject timeouts/failures;
//! - checked-in fixtures covering the adapter contract operations (events and
//!   health), malformed payloads, and contract version negotiation;
//! - small runners that drive a fixture through the production
//!   `AdapterContract` boundary.
//!
//! Studio conformance tests can reuse these pieces directly, and the ArenaX
//! integration service can consume the same fixtures in CI without a live
//! game provider.

use arenax_backend::adapters::{
    parse_adapter_health, parse_health_request, AdapterAck, AdapterContract, AdapterContractError,
    AdapterInvocation, ContractVersion, GameAdapter, HealthCheckRequest, HealthStatus,
    ValidatedAdapterEvent, ValidatedAdapterHealth, CURRENT_CONTRACT_VERSION,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
struct FakeHealth {
    status: HealthStatus,
    contract_version: ContractVersion,
    checked_at: String,
}

#[derive(Debug)]
struct ProviderState {
    persisted: HashMap<String, String>,
    persisted_order: Vec<String>,
    delivery_attempts: usize,
    acks_after_persistence: usize,
    health_attempts: usize,
    next_event_failures: VecDeque<AdapterContractError>,
    next_health_failures: VecDeque<AdapterContractError>,
    last_health_request: Option<HealthCheckRequest>,
    health: FakeHealth,
}

/// Deterministic fake game provider implementing the adapter contract.
///
/// It is `Send + Sync`, so tests can also drive it concurrently to simulate
/// duplicate callbacks arriving at the same time.
#[derive(Debug)]
pub struct FakeGameProvider {
    state: Mutex<ProviderState>,
}

impl Default for FakeGameProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeGameProvider {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ProviderState {
                persisted: HashMap::new(),
                persisted_order: Vec::new(),
                delivery_attempts: 0,
                acks_after_persistence: 0,
                health_attempts: 0,
                next_event_failures: VecDeque::new(),
                next_health_failures: VecDeque::new(),
                last_health_request: None,
                health: FakeHealth {
                    status: HealthStatus::Healthy,
                    contract_version: ContractVersion::new(1, 1, 0),
                    checked_at: "2026-12-22T10:20:00Z".to_string(),
                },
            }),
        }
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    /// Queue a one-shot failure for the next event delivery.
    pub fn fail_next_event(&self, error: AdapterContractError) {
        self.state
            .lock()
            .expect("provider state poisoned")
            .next_event_failures
            .push_back(error);
    }

    /// Queue a one-shot failure for the next health check.
    pub fn fail_next_health(&self, error: AdapterContractError) {
        self.state
            .lock()
            .expect("provider state poisoned")
            .next_health_failures
            .push_back(error);
    }

    pub fn set_health_status(&self, status: HealthStatus) {
        self.state
            .lock()
            .expect("provider state poisoned")
            .health
            .status = status;
    }

    pub fn set_health_contract_version(&self, version: ContractVersion) {
        self.state
            .lock()
            .expect("provider state poisoned")
            .health
            .contract_version = version;
    }

    pub fn set_health_checked_at(&self, checked_at: impl Into<String>) {
        self.state
            .lock()
            .expect("provider state poisoned")
            .health
            .checked_at = checked_at.into();
    }

    /// Number of distinct events durably persisted by the fake adapter.
    pub fn persisted_event_count(&self) -> usize {
        self.state
            .lock()
            .expect("provider state poisoned")
            .persisted
            .len()
    }

    pub fn persisted_event_ids(&self) -> Vec<String> {
        self.state
            .lock()
            .expect("provider state poisoned")
            .persisted_order
            .clone()
    }

    pub fn persisted_fingerprint(&self, event_id: &str) -> Option<String> {
        self.state
            .lock()
            .expect("provider state poisoned")
            .persisted
            .get(event_id)
            .cloned()
    }

    /// Total delivery attempts, including failed/timed-out ones.
    pub fn delivery_attempts(&self) -> usize {
        self.state
            .lock()
            .expect("provider state poisoned")
            .delivery_attempts
    }

    /// Number of successful acknowledgements returned after the event was
    /// present in durable storage. Equals successful callbacks and is used to
    /// prove persistence happens before ack.
    pub fn acks_after_persistence(&self) -> usize {
        self.state
            .lock()
            .expect("provider state poisoned")
            .acks_after_persistence
    }

    pub fn health_attempts(&self) -> usize {
        self.state
            .lock()
            .expect("provider state poisoned")
            .health_attempts
    }

    pub fn last_health_request(&self) -> Option<HealthCheckRequest> {
        self.state
            .lock()
            .expect("provider state poisoned")
            .last_health_request
            .clone()
    }
}

impl GameAdapter for FakeGameProvider {
    fn deliver_event(
        &self,
        event: ValidatedAdapterEvent,
    ) -> Result<AdapterAck, AdapterContractError> {
        let mut state = self.state.lock().expect("provider state poisoned");
        state.delivery_attempts += 1;

        if let Some(error) = state.next_event_failures.pop_front() {
            return Err(error);
        }

        let event_id = event.event_id.clone();
        let fingerprint = event.fingerprint();

        if let Some(existing) = state.persisted.get(&event_id) {
            if existing == &fingerprint {
                state.acks_after_persistence += 1;
                return Ok(AdapterAck {
                    event_id,
                    duplicate: true,
                });
            }
            return Err(AdapterContractError::DuplicateConflict { event_id });
        }

        // Durable persistence happens before the acknowledgement is returned.
        state.persisted.insert(event_id.clone(), fingerprint);
        state.persisted_order.push(event_id.clone());
        state.acks_after_persistence += 1;
        Ok(AdapterAck {
            event_id,
            duplicate: false,
        })
    }

    fn health(
        &self,
        request: HealthCheckRequest,
    ) -> Result<ValidatedAdapterHealth, AdapterContractError> {
        let mut state = self.state.lock().expect("provider state poisoned");
        state.health_attempts += 1;
        state.last_health_request = Some(request);

        if let Some(error) = state.next_health_failures.pop_front() {
            return Err(error);
        }

        let checked_at = DateTime::parse_from_rfc3339(&state.health.checked_at)
            .map_err(|error| AdapterContractError::InvalidField {
                field: "checkedAt",
                message: error.to_string(),
            })?
            .with_timezone(&Utc);

        Ok(ValidatedAdapterHealth {
            status: state.health.status,
            contract_version: state.health.contract_version,
            checked_at,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureExpectation {
    Accepted,
    Rejected { code: &'static str, status: u16 },
}

#[derive(Debug, Clone)]
pub struct EventFixture {
    pub name: &'static str,
    pub payload: &'static str,
    pub expectation: FixtureExpectation,
}

#[derive(Debug, Clone)]
pub struct HealthFixture {
    pub name: &'static str,
    pub payload: &'static str,
    pub expectation: FixtureExpectation,
}

/// All checked-in event fixtures: valid payloads (including additive unknown
/// fields) and malformed/invalid payloads with the error each must produce.
pub fn event_fixtures() -> Vec<EventFixture> {
    vec![
        EventFixture {
            name: "valid-ranked-result",
            payload: include_str!("../fixtures/game_adapter/events/valid_ranked_result.json"),
            expectation: FixtureExpectation::Accepted,
        },
        EventFixture {
            name: "valid-with-unknown-fields",
            payload: include_str!("../fixtures/game_adapter/events/valid_with_unknown_fields.json"),
            expectation: FixtureExpectation::Accepted,
        },
        EventFixture {
            name: "missing-event-id",
            payload: include_str!("../fixtures/game_adapter/events/missing_event_id.json"),
            expectation: FixtureExpectation::Rejected {
                code: "missing_field",
                status: 422,
            },
        },
        EventFixture {
            name: "missing-type",
            payload: include_str!("../fixtures/game_adapter/events/missing_type.json"),
            expectation: FixtureExpectation::Rejected {
                code: "missing_field",
                status: 422,
            },
        },
        EventFixture {
            name: "bad-timestamp",
            payload: include_str!("../fixtures/game_adapter/events/bad_timestamp.json"),
            expectation: FixtureExpectation::Rejected {
                code: "invalid_field",
                status: 422,
            },
        },
        EventFixture {
            name: "non-utc-timestamp",
            payload: include_str!("../fixtures/game_adapter/events/non_utc_timestamp.json"),
            expectation: FixtureExpectation::Rejected {
                code: "invalid_field",
                status: 422,
            },
        },
        EventFixture {
            name: "data-not-object",
            payload: include_str!("../fixtures/game_adapter/events/data_not_object.json"),
            expectation: FixtureExpectation::Rejected {
                code: "invalid_field",
                status: 422,
            },
        },
        EventFixture {
            name: "truncated",
            payload: include_str!("../fixtures/game_adapter/events/truncated.json"),
            expectation: FixtureExpectation::Rejected {
                code: "malformed_payload",
                status: 400,
            },
        },
    ]
}

/// Health response fixtures validated by the contract parser.
pub fn health_response_fixtures() -> Vec<HealthFixture> {
    vec![
        HealthFixture {
            name: "valid-healthy",
            payload: include_str!("../fixtures/game_adapter/health/valid_health.json"),
            expectation: FixtureExpectation::Accepted,
        },
        HealthFixture {
            name: "valid-degraded",
            payload: include_str!("../fixtures/game_adapter/health/degraded_health.json"),
            expectation: FixtureExpectation::Accepted,
        },
        HealthFixture {
            name: "malformed",
            payload: include_str!("../fixtures/game_adapter/health/malformed_response.json"),
            expectation: FixtureExpectation::Rejected {
                code: "malformed_payload",
                status: 400,
            },
        },
        HealthFixture {
            name: "invalid-status",
            payload: include_str!("../fixtures/game_adapter/health/invalid_status.json"),
            expectation: FixtureExpectation::Rejected {
                code: "invalid_field",
                status: 422,
            },
        },
    ]
}

/// Health request fixtures validated by the contract boundary.
pub fn health_request_fixtures() -> Vec<HealthFixture> {
    vec![
        HealthFixture {
            name: "valid-request",
            payload: include_str!("../fixtures/game_adapter/health/valid_health_request.json"),
            expectation: FixtureExpectation::Accepted,
        },
        HealthFixture {
            name: "missing-studio-id",
            payload: include_str!("../fixtures/game_adapter/health/missing_studio_id.json"),
            expectation: FixtureExpectation::Rejected {
                code: "missing_field",
                status: 422,
            },
        },
        HealthFixture {
            name: "malformed-truncated",
            payload: include_str!("../fixtures/game_adapter/health/malformed_truncated.json"),
            expectation: FixtureExpectation::Rejected {
                code: "malformed_payload",
                status: 400,
            },
        },
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionCase {
    pub name: String,
    pub header: Option<String>,
    pub outcome: String,
    pub deprecated: Option<bool>,
    pub error_code: Option<String>,
    pub status: Option<u16>,
}

#[derive(Debug, Deserialize)]
struct VersionCaseFile {
    cases: Vec<VersionCase>,
}

/// Version negotiation matrix loaded from checked-in fixtures.
pub fn version_fixtures() -> Vec<VersionCase> {
    let file: VersionCaseFile = serde_json::from_str(include_str!(
        "../fixtures/game_adapter/versions/version_cases.json"
    ))
    .expect("version fixture file must be valid JSON");
    file.cases
}

/// Run one event fixture through the contract at the current contract version.
pub fn run_event_fixture(
    provider: &FakeGameProvider,
    fixture: &EventFixture,
) -> Result<AdapterInvocation, AdapterContractError> {
    let contract = AdapterContract::default();
    contract.invoke_event(
        provider,
        Some(CURRENT_CONTRACT_VERSION),
        fixture.payload.as_bytes(),
    )
}

/// Run one health request fixture through the contract at the current version.
pub fn run_health_fixture(
    provider: &FakeGameProvider,
    fixture: &HealthFixture,
) -> Result<AdapterInvocation, AdapterContractError> {
    let contract = AdapterContract::default();
    contract.invoke_health(
        provider,
        Some(CURRENT_CONTRACT_VERSION),
        fixture.payload.as_bytes(),
    )
}

/// Parse a health response fixture with the same validation production uses.
pub fn parse_health_fixture(
    fixture: &HealthFixture,
) -> Result<ValidatedAdapterHealth, AdapterContractError> {
    parse_adapter_health(fixture.payload.as_bytes())
}

/// Parse a health request fixture with the same validation production uses.
pub fn parse_health_request_fixture(
    fixture: &HealthFixture,
) -> Result<String, AdapterContractError> {
    parse_health_request(fixture.payload.as_bytes())
}
