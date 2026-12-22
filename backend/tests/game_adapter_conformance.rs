mod support;

use arenax_backend::adapters::{
    AdapterContract, AdapterContractError, AdapterInvocation, ContractVersion, HealthStatus,
    CURRENT_CONTRACT_VERSION, PREVIOUS_MINOR_CONTRACT_VERSION,
};
use std::sync::{Arc, Barrier};
use support::game_adapter_harness::{
    event_fixtures, health_request_fixtures, health_response_fixtures, parse_health_fixture,
    parse_health_request_fixture, run_event_fixture, run_health_fixture, version_fixtures,
    EventFixture, FakeGameProvider, FixtureExpectation,
};

fn assert_rejected(
    result: Result<AdapterInvocation, AdapterContractError>,
    expected_code: &str,
    expected_status: u16,
) -> AdapterContractError {
    let error = result.expect_err("fixture should have been rejected");
    assert_eq!(error.code(), expected_code);
    assert_eq!(error.status_code(), expected_status);
    let body = error.to_json();
    assert_eq!(body["code"], expected_code);
    assert_eq!(body["status"], expected_status);
    error
}

#[test]
fn event_contract_fixtures_pass_and_invalid_payloads_never_persist() {
    let provider = FakeGameProvider::new();
    let fixtures = event_fixtures();
    assert!(fixtures.len() >= 8);

    let mut accepted_ids = Vec::new();

    for fixture in &fixtures {
        let attempts_before = provider.delivery_attempts();
        let persisted_before = provider.persisted_event_count();
        let result = run_event_fixture(&provider, fixture);

        match fixture.expectation {
            FixtureExpectation::Accepted => {
                let invocation = result
                    .unwrap_or_else(|error| panic!("fixture {} failed: {error}", fixture.name));
                let (negotiated, ack) = match invocation {
                    AdapterInvocation::Event { negotiated, ack } => (negotiated, ack),
                    other => panic!(
                        "fixture {} returned wrong operation: {other:?}",
                        fixture.name
                    ),
                };
                assert_eq!(negotiated.version, ContractVersion::new(1, 1, 0));
                assert!(!negotiated.deprecated);
                assert!(negotiated.warning_header().is_none());
                assert!(
                    !ack.duplicate,
                    "first delivery must not be flagged duplicate"
                );

                assert_eq!(provider.delivery_attempts(), attempts_before + 1);
                assert_eq!(provider.persisted_event_count(), persisted_before + 1);
                assert!(
                    provider.persisted_fingerprint(&ack.event_id).is_some(),
                    "ack must follow durable persistence"
                );
                accepted_ids.push(ack.event_id);
            }
            FixtureExpectation::Rejected { code, status } => {
                assert_rejected(result, code, status);
                assert_eq!(
                    provider.delivery_attempts(),
                    attempts_before,
                    "invalid fixture {} must not reach the adapter",
                    fixture.name
                );
                assert_eq!(
                    provider.persisted_event_count(),
                    persisted_before,
                    "invalid fixture {} must not persist anything",
                    fixture.name
                );
            }
        }
    }

    assert_eq!(
        accepted_ids,
        vec![
            "evt_ranked_result_0001".to_string(),
            "evt_ranked_result_0002".to_string()
        ]
    );
    assert_eq!(provider.delivery_attempts(), 2);
    assert_eq!(provider.persisted_event_count(), 2);
    assert_eq!(
        provider.acks_after_persistence(),
        2,
        "every acknowledgement must be issued after persistence"
    );
    assert_eq!(
        provider.persisted_event_ids(),
        vec![
            "evt_ranked_result_0001".to_string(),
            "evt_ranked_result_0002".to_string()
        ]
    );
}

#[test]
fn health_contract_fixtures_cover_validation_and_negotiation() {
    for fixture in health_response_fixtures() {
        let result = parse_health_fixture(&fixture);
        match fixture.expectation {
            FixtureExpectation::Accepted => {
                let health = result
                    .unwrap_or_else(|error| panic!("fixture {} failed: {error}", fixture.name));
                match fixture.name {
                    "valid-healthy" => {
                        assert_eq!(health.status, HealthStatus::Healthy);
                        assert_eq!(health.contract_version, ContractVersion::new(1, 1, 0));
                    }
                    "valid-degraded" => {
                        assert_eq!(health.status, HealthStatus::Degraded);
                        assert_eq!(health.contract_version, ContractVersion::new(1, 0, 0));
                    }
                    other => panic!("unexpected accepted health fixture {other}"),
                }
            }
            FixtureExpectation::Rejected { code, status } => {
                let error = result.expect_err("health fixture should be rejected");
                assert_eq!(error.code(), code);
                assert_eq!(error.status_code(), status);
            }
        }
    }

    for fixture in health_request_fixtures() {
        let result = parse_health_request_fixture(&fixture);
        match fixture.expectation {
            FixtureExpectation::Accepted => {
                assert_eq!(fixture.name, "valid-request");
                assert_eq!(result.unwrap(), "studio-arena-1");
            }
            FixtureExpectation::Rejected { code, status } => {
                let error = result.expect_err("health request fixture should be rejected");
                assert_eq!(error.code(), code);
                assert_eq!(error.status_code(), status);
            }
        }
    }

    let provider = FakeGameProvider::new();
    let request_fixture = health_request_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-request")
        .expect("valid health request fixture");
    let invocation = run_health_fixture(&provider, &request_fixture).unwrap();
    let (negotiated, health) = match invocation {
        AdapterInvocation::Health {
            negotiated, health, ..
        } => (negotiated, health),
        other => panic!("expected health invocation, got {other:?}"),
    };
    assert_eq!(negotiated.version, ContractVersion::new(1, 1, 0));
    assert!(!negotiated.deprecated);
    assert_eq!(health.status, HealthStatus::Healthy);
    assert_eq!(health.contract_version, ContractVersion::new(1, 1, 0));
    assert_eq!(provider.health_attempts(), 1);
    let last_request = provider.last_health_request().unwrap();
    assert_eq!(last_request.studio_id, "studio-arena-1");
    assert_eq!(last_request.contract.version, ContractVersion::new(1, 1, 0));

    provider.set_health_status(HealthStatus::Degraded);
    provider.set_health_contract_version(ContractVersion::new(1, 1, 0));
    provider.set_health_checked_at("2026-12-22T10:21:00Z");

    let contract = AdapterContract::default();
    let invocation = contract
        .invoke_health(
            &provider,
            Some(PREVIOUS_MINOR_CONTRACT_VERSION),
            request_fixture.payload.as_bytes(),
        )
        .unwrap();
    let (negotiated, health) = match invocation {
        AdapterInvocation::Health {
            negotiated, health, ..
        } => (negotiated, health),
        other => panic!("expected health invocation, got {other:?}"),
    };
    assert_eq!(negotiated.version, ContractVersion::new(1, 0, 0));
    assert!(negotiated.deprecated);
    let warning = negotiated.warning_header().expect("deprecation warning");
    assert!(warning.starts_with("299 - "));
    assert_eq!(health.status, HealthStatus::Degraded);
    assert_eq!(health.contract_version, ContractVersion::new(1, 1, 0));
    assert_eq!(provider.health_attempts(), 2);

    let attempts = provider.health_attempts();
    assert_rejected(
        contract.invoke_health(&provider, None, request_fixture.payload.as_bytes()),
        "missing_contract_version",
        400,
    );
    assert_rejected(
        contract.invoke_health(&provider, Some("2.0.0"), request_fixture.payload.as_bytes()),
        "unsupported_contract_version",
        426,
    );
    assert_eq!(
        provider.health_attempts(),
        attempts,
        "version rejection must happen before invoking the adapter"
    );
}

#[test]
fn duplicate_callbacks_are_idempotent_and_conflicts_are_rejected() {
    let provider = FakeGameProvider::new();
    let contract = AdapterContract::default();
    let fixture: EventFixture = event_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-ranked-result")
        .expect("valid event fixture");

    let first = contract
        .invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            fixture.payload.as_bytes(),
        )
        .unwrap();
    let first_ack = match first {
        AdapterInvocation::Event { ack, .. } => ack,
        other => panic!("expected event invocation, got {other:?}"),
    };
    assert!(!first_ack.duplicate);
    assert_eq!(first_ack.event_id, "evt_ranked_result_0001");
    let original_fingerprint = provider
        .persisted_fingerprint(&first_ack.event_id)
        .expect("event persisted");

    let second = contract
        .invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            fixture.payload.as_bytes(),
        )
        .unwrap();
    let second_ack = match second {
        AdapterInvocation::Event { ack, .. } => ack,
        other => panic!("expected event invocation, got {other:?}"),
    };
    assert!(second_ack.duplicate);
    assert_eq!(second_ack.event_id, first_ack.event_id);
    assert_eq!(provider.persisted_event_count(), 1);
    assert_eq!(provider.delivery_attempts(), 2);
    assert_eq!(provider.acks_after_persistence(), 2);
    assert_eq!(
        provider.persisted_fingerprint(&first_ack.event_id),
        Some(original_fingerprint.clone())
    );

    let conflicting_payload = fixture.payload.replace("\"score\": 3", "\"score\": 4");
    assert_ne!(conflicting_payload, fixture.payload);
    let error = assert_rejected(
        contract.invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            conflicting_payload.as_bytes(),
        ),
        "duplicate_conflict",
        409,
    );
    assert!(!error.retryable());
    assert_eq!(provider.persisted_event_count(), 1);
    assert_eq!(provider.delivery_attempts(), 3);
    assert_eq!(provider.acks_after_persistence(), 2);
    assert_eq!(
        provider.persisted_fingerprint(&first_ack.event_id),
        Some(original_fingerprint),
        "conflicting duplicate must not overwrite persisted state"
    );

    let other_event = fixture
        .payload
        .replace("evt_ranked_result_0001", "evt_ranked_result_9999");
    let invocation = contract
        .invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            other_event.as_bytes(),
        )
        .unwrap();
    match invocation {
        AdapterInvocation::Event { ack, .. } => {
            assert_eq!(ack.event_id, "evt_ranked_result_9999");
            assert!(!ack.duplicate);
        }
        other => panic!("expected event invocation, got {other:?}"),
    }
    assert_eq!(provider.persisted_event_count(), 2);
}

#[test]
fn concurrent_duplicate_callbacks_persist_exactly_once() {
    let provider = FakeGameProvider::shared();
    let contract = AdapterContract::default();
    let fixture = event_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-ranked-result")
        .expect("valid event fixture");

    let workers = 8;
    let barrier = Arc::new(Barrier::new(workers));
    let mut handles = Vec::new();
    for _ in 0..workers {
        let provider = Arc::clone(&provider);
        let barrier = Arc::clone(&barrier);
        let contract = contract.clone();
        let payload = fixture.payload.as_bytes().to_vec();
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            contract
                .invoke_event(provider.as_ref(), Some(CURRENT_CONTRACT_VERSION), &payload)
                .expect("concurrent delivery should be acknowledged")
        }));
    }

    let mut duplicates = 0;
    let mut first_deliveries = 0;
    for handle in handles {
        match handle.join().expect("worker thread panicked") {
            AdapterInvocation::Event { ack, .. } => {
                assert_eq!(ack.event_id, "evt_ranked_result_0001");
                if ack.duplicate {
                    duplicates += 1;
                } else {
                    first_deliveries += 1;
                }
            }
            other => panic!("expected event invocation, got {other:?}"),
        }
    }

    assert_eq!(first_deliveries, 1);
    assert_eq!(duplicates, workers - 1);
    assert_eq!(provider.persisted_event_count(), 1);
    assert_eq!(provider.delivery_attempts(), workers);
    assert_eq!(provider.acks_after_persistence(), workers);
}

#[test]
fn timeouts_and_transient_failures_are_retryable_without_duplicates() {
    let provider = FakeGameProvider::new();
    let contract = AdapterContract::default();
    let fixture = event_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-ranked-result")
        .expect("valid event fixture");

    provider.fail_next_event(AdapterContractError::Timeout {
        operation: "deliver_event",
    });
    let error = assert_rejected(
        contract.invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            fixture.payload.as_bytes(),
        ),
        "adapter_timeout",
        504,
    );
    assert!(error.retryable());
    assert_eq!(provider.delivery_attempts(), 1);
    assert_eq!(provider.persisted_event_count(), 0);
    assert_eq!(provider.acks_after_persistence(), 0);

    let invocation = contract
        .invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            fixture.payload.as_bytes(),
        )
        .unwrap();
    match invocation {
        AdapterInvocation::Event { ack, .. } => {
            assert_eq!(ack.event_id, "evt_ranked_result_0001");
            assert!(!ack.duplicate, "retry after timeout persists once");
        }
        other => panic!("expected event invocation, got {other:?}"),
    }
    assert_eq!(provider.delivery_attempts(), 2);
    assert_eq!(provider.persisted_event_count(), 1);
    assert_eq!(provider.acks_after_persistence(), 1);

    let second_fixture = event_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-with-unknown-fields")
        .expect("second valid event fixture");
    provider.fail_next_event(AdapterContractError::Unavailable {
        message: "adapter restarting".to_string(),
    });
    let error = assert_rejected(
        contract.invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            second_fixture.payload.as_bytes(),
        ),
        "adapter_unavailable",
        503,
    );
    assert!(error.retryable());

    provider.fail_next_event(AdapterContractError::Timeout {
        operation: "deliver_event",
    });
    assert_rejected(
        contract.invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            fixture.payload.as_bytes(),
        ),
        "adapter_timeout",
        504,
    );

    let retry = contract
        .invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            fixture.payload.as_bytes(),
        )
        .unwrap();
    match retry {
        AdapterInvocation::Event { ack, .. } => {
            assert!(
                ack.duplicate,
                "a retry of an already persisted event is acknowledged as a duplicate"
            );
        }
        other => panic!("expected event invocation, got {other:?}"),
    }

    let second_retry = contract
        .invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            second_fixture.payload.as_bytes(),
        )
        .unwrap();
    match second_retry {
        AdapterInvocation::Event { ack, .. } => {
            assert_eq!(ack.event_id, "evt_ranked_result_0002");
            assert!(!ack.duplicate);
        }
        other => panic!("expected event invocation, got {other:?}"),
    }
    assert_eq!(provider.persisted_event_count(), 2);
    assert_eq!(
        provider.acks_after_persistence(),
        3,
        "two initial acknowledgements plus the duplicate replay acknowledgement"
    );
    assert_eq!(provider.delivery_attempts(), 6);

    let health_fixture = health_request_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-request")
        .expect("valid health request");
    provider.fail_next_health(AdapterContractError::Timeout {
        operation: "health",
    });
    assert_rejected(
        contract.invoke_health(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            health_fixture.payload.as_bytes(),
        ),
        "adapter_timeout",
        504,
    );
    assert_eq!(provider.health_attempts(), 1);
    let retry = contract
        .invoke_health(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            health_fixture.payload.as_bytes(),
        )
        .unwrap();
    match retry {
        AdapterInvocation::Health { health, .. } => {
            assert_eq!(health.status, HealthStatus::Healthy)
        }
        other => panic!("expected health invocation, got {other:?}"),
    }
    assert_eq!(provider.health_attempts(), 2);
}

#[test]
fn version_negotiation_matrix_matches_checked_in_cases() {
    let fixture = event_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == "valid-ranked-result")
        .expect("valid event fixture");
    let contract = AdapterContract::default();
    let cases = version_fixtures();
    assert_eq!(cases.len(), 8);

    for case in &cases {
        let provider = FakeGameProvider::new();
        let result = contract.invoke_event(
            &provider,
            case.header.as_deref(),
            fixture.payload.as_bytes(),
        );

        match case.outcome.as_str() {
            "accepted" => {
                let invocation = result.unwrap_or_else(|error| {
                    panic!("version case {} should be accepted: {error}", case.name)
                });
                let negotiated = invocation.negotiated();
                assert_eq!(
                    negotiated.version.to_string(),
                    case.header.clone().expect("accepted case header")
                );
                let expected_deprecated = case.deprecated.unwrap_or(false);
                assert_eq!(
                    negotiated.deprecated, expected_deprecated,
                    "version case {} deprecation flag",
                    case.name
                );
                if expected_deprecated {
                    let warning = negotiated
                        .warning_header()
                        .unwrap_or_else(|| panic!("case {} needs warning", case.name));
                    assert!(warning.starts_with("299 - "));
                    assert!(warning.contains("upgrade"));
                } else {
                    assert!(negotiated.warning_header().is_none());
                }
                assert_eq!(provider.persisted_event_count(), 1);
            }
            "rejected" => {
                let expected_code = case.error_code.as_deref().expect("rejected case errorCode");
                let expected_status = case.status.expect("rejected case status");
                let error = assert_rejected(result, expected_code, expected_status);
                assert!(!error.retryable());
                assert_eq!(
                    provider.delivery_attempts(),
                    0,
                    "version case {} must not invoke adapter",
                    case.name
                );
                assert_eq!(provider.persisted_event_count(), 0);
                if expected_status == 426 {
                    let message = error.to_string();
                    assert!(
                        message.contains("1.1.0"),
                        "supported version missing: {message}"
                    );
                    assert!(
                        message.contains("1.0.0"),
                        "supported version missing: {message}"
                    );
                }
            }
            other => panic!("unknown expected outcome `{other}` in version fixture"),
        }
    }
}

#[test]
fn empty_and_other_malformed_payloads_are_rejected_without_persistence() {
    let provider = FakeGameProvider::new();
    let contract = AdapterContract::default();

    assert_rejected(
        contract.invoke_event(&provider, Some(CURRENT_CONTRACT_VERSION), b""),
        "malformed_payload",
        400,
    );
    assert_rejected(
        contract.invoke_event(&provider, Some(CURRENT_CONTRACT_VERSION), b"[]"),
        "malformed_payload",
        400,
    );
    assert_rejected(
        contract.invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            br#"{"eventId":"","type":"match.result.finalized","occurredAt":"2026-12-22T10:15:30Z","data":{}}"#,
        ),
        "invalid_field",
        422,
    );
    assert_rejected(
        contract.invoke_event(
            &provider,
            Some(CURRENT_CONTRACT_VERSION),
            br#"{"eventId":"evt-no-data","type":"match.result.finalized","occurredAt":"2026-12-22T10:15:30Z"}"#,
        ),
        "missing_field",
        422,
    );
    assert_eq!(provider.delivery_attempts(), 0);
    assert_eq!(provider.persisted_event_count(), 0);
}
