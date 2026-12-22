use arenax_backend::service::studio_key_service::{
    Actor, Clock, FixedClock, ProvisionKeyRequest, RegisterStudioRequest, RegisterStudioResponse,
    RevokeKeyRequest, RotateKeyRequest, SecretMaterial, SecretVault, StudioAuditAction,
    StudioKeyError, StudioKeyService, StudioKeyState, VaultReference, DEFAULT_KEY_OVERLAP_SECONDS,
    DEFAULT_REGISTRATION_SCOPES, MAX_KEY_OVERLAP_SECONDS,
};
use chrono::{Duration, TimeZone, Utc};
use std::sync::{Arc, Barrier};
use uuid::Uuid;

fn start_time() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 22, 10, 0, 0).unwrap()
}

fn actor() -> Actor {
    Actor::operator(Uuid::new_v4())
}

fn request(name: &str) -> RegisterStudioRequest {
    RegisterStudioRequest {
        name: name.to_string(),
        callback_url: "https://studio.example.com/adapter".to_string(),
        adapter_version: "1.0.0".to_string(),
        game_build_version: "2.3.1".to_string(),
        scopes: vec![],
    }
}

fn register(service: &StudioKeyService, actor: Actor, idem: &str) -> RegisterStudioResponse {
    service
        .register_studio(actor, request("Arena Studio"), idem)
        .expect("registration succeeds")
}

struct FailingVault;

impl SecretVault for FailingVault {
    fn protect(&self, _secret: &SecretMaterial) -> Result<VaultReference, StudioKeyError> {
        Err(StudioKeyError::SecretStorage {
            message: "vault unavailable".to_string(),
        })
    }

    fn reveal(&self, _reference: &VaultReference) -> Result<SecretMaterial, StudioKeyError> {
        Err(StudioKeyError::SecretStorage {
            message: "vault unavailable".to_string(),
        })
    }
}

#[test]
fn registration_issues_secret_once_and_replays_idempotently() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock.clone());
    let operator = actor();

    let registered = register(&service, operator, "idem-register-1");
    let expected_scopes: Vec<String> = DEFAULT_REGISTRATION_SCOPES
        .iter()
        .map(|scope| (*scope).to_string())
        .collect();
    assert_eq!(registered.scopes, expected_scopes);
    assert!(registered.adapter_secret.starts_with("axs_"));
    assert_eq!(registered.created_at, start_time());
    assert!(registered
        .adapter_secret
        .starts_with(&registered.key_prefix));
    assert_eq!(
        registered.key_prefix.chars().count(),
        12,
        "key prefix exposes only a short non-secret identifier"
    );

    let replay = register(&service, operator, "idem-register-1");
    assert_eq!(replay.studio_id, registered.studio_id);
    assert_eq!(replay.key_id, registered.key_id);
    assert_eq!(replay.adapter_secret, registered.adapter_secret);
    assert_eq!(replay.key_prefix, registered.key_prefix);
    assert_eq!(replay.scopes, registered.scopes);
    assert_eq!(replay.created_at, registered.created_at);

    let keys = service.list_keys(operator, registered.studio_id).unwrap();
    assert_eq!(keys.len(), 1, "replay must never issue a second key");
    assert_eq!(keys[0].key_id, registered.key_id);

    let events = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::StudioRegistered)
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::KeyProvisioned)
            .count(),
        1,
        "replay must not append a duplicate provisioning audit"
    );

    let authenticated = service
        .verify_key(
            registered.studio_id,
            Some(&registered.adapter_secret),
            "adapter:events",
        )
        .expect("registered key authenticates");
    assert_eq!(authenticated.studio_id, registered.studio_id);
    assert_eq!(authenticated.key_id, registered.key_id);
    assert_eq!(authenticated.verified_at, start_time());

    let conflict = service
        .register_studio(
            operator,
            request("Different Studio Name"),
            "idem-register-1",
        )
        .expect_err("reused idempotency key with a different request must fail");
    assert_eq!(conflict, StudioKeyError::IdempotencyConflict);
    assert_eq!(conflict.code(), "idempotency_conflict");
    assert_eq!(conflict.status_code(), 409);
    assert!(!conflict.retryable());
    assert_eq!(
        service
            .list_keys(operator, registered.studio_id)
            .unwrap()
            .len(),
        1
    );

    let other = register(&service, operator, "idem-register-2");
    assert_ne!(other.studio_id, registered.studio_id);
    assert_ne!(other.key_id, registered.key_id);
    assert_ne!(other.adapter_secret, registered.adapter_secret);
    assert_eq!(
        service
            .list_keys(operator, registered.studio_id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn registration_validates_operator_identity_endpoint_versions_and_scopes() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock);
    let operator = actor();
    let non_operator = Actor::non_operator(Uuid::new_v4());

    let unauthorized = service
        .register_studio(non_operator, request("Arena Studio"), "idem-1")
        .expect_err("non-operator registration is rejected");
    assert_eq!(unauthorized.code(), "operator_required");
    assert_eq!(unauthorized.status_code(), 403);

    let missing_idem = service
        .register_studio(operator, request("Arena Studio"), "   ")
        .expect_err("blank idempotency key is rejected");
    assert_eq!(missing_idem.code(), "validation_error");
    assert_eq!(missing_idem.status_code(), 422);
    assert!(missing_idem.to_string().contains("Idempotency-Key"));

    let mut plaintext = request("Arena Studio");
    plaintext.callback_url = "http://studio.example.com/adapter".to_string();
    let error = service
        .register_studio(operator, plaintext, "idem-plaintext")
        .expect_err("plaintext callback URL is rejected");
    assert_eq!(error.code(), "validation_error");
    assert_eq!(error.status_code(), 422);
    assert!(error.to_string().contains("HTTPS"));

    let mut credentials_in_url = request("Arena Studio");
    credentials_in_url.callback_url = "https://user:pass@studio.example.com/adapter".to_string();
    let error = service
        .register_studio(operator, credentials_in_url, "idem-creds")
        .expect_err("credentials embedded in callback URL are rejected");
    assert_eq!(error.code(), "validation_error");

    let mut bad_version = request("Arena Studio");
    bad_version.adapter_version = "v1".to_string();
    let error = service
        .register_studio(operator, bad_version, "idem-version")
        .expect_err("non-semver adapter version is rejected");
    assert_eq!(error.code(), "validation_error");
    assert!(error.to_string().contains("adapterVersion"));

    let mut bad_build = request("Arena Studio");
    bad_build.game_build_version = "1..2".to_string();
    let error = service
        .register_studio(operator, bad_build, "idem-build")
        .expect_err("malformed game build version is rejected");
    assert_eq!(error.code(), "validation_error");
    assert!(error.to_string().contains("gameBuildVersion"));

    let mut bad_scope = request("Arena Studio");
    bad_scope.scopes = vec!["admin:all".to_string()];
    let error = service
        .register_studio(operator, bad_scope, "idem-scope")
        .expect_err("unknown scope is rejected");
    assert_eq!(error.code(), "validation_error");
    assert_eq!(error.status_code(), 422);
    assert!(error.to_string().contains("admin:all"));
}

#[test]
fn provisioned_keys_are_scoped_validated_and_audited() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock.clone());
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");

    let provisioned = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec![
                    "adapter:read".to_string(),
                    "adapter:health".to_string(),
                    "adapter:health".to_string(),
                ],
                expires_at: Some(start_time() + Duration::days(1)),
            },
        )
        .expect("provision succeeds");
    assert_eq!(provisioned.studio_id, registered.studio_id);
    assert_ne!(provisioned.key_id, registered.key_id);
    assert_ne!(provisioned.adapter_secret, registered.adapter_secret);
    assert_eq!(
        provisioned.scopes,
        vec!["adapter:health".to_string(), "adapter:read".to_string()]
    );
    assert_eq!(
        provisioned.expires_at,
        Some(start_time() + Duration::days(1))
    );

    let authenticated = service
        .verify_key(
            registered.studio_id,
            Some(&provisioned.adapter_secret),
            "adapter:health",
        )
        .expect("provisioned key authenticates its scope");
    assert_eq!(authenticated.key_id, provisioned.key_id);
    assert_eq!(authenticated.scopes, provisioned.scopes);

    let insufficient = service
        .verify_key(
            registered.studio_id,
            Some(&provisioned.adapter_secret),
            "adapter:events",
        )
        .expect_err("missing scope is rejected");
    assert_eq!(insufficient.code(), "insufficient_scope");
    assert_eq!(insufficient.status_code(), 403);
    assert!(!insufficient
        .to_string()
        .contains(&provisioned.adapter_secret));

    let wrong_studio = service
        .verify_key(
            Uuid::new_v4(),
            Some(&provisioned.adapter_secret),
            "adapter:health",
        )
        .expect_err("key cannot authenticate a different studio");
    assert_eq!(wrong_studio.code(), "invalid_key");
    assert_eq!(wrong_studio.status_code(), 401);

    let keys = service.list_keys(operator, registered.studio_id).unwrap();
    assert_eq!(keys.len(), 2);
    let provisioned_summary = keys
        .iter()
        .find(|key| key.key_id == provisioned.key_id)
        .expect("provisioned key listed");
    assert_eq!(provisioned_summary.state, StudioKeyState::Active);
    assert_eq!(provisioned_summary.created_by, operator.user_id);
    assert_eq!(provisioned_summary.scopes, provisioned.scopes);

    let empty_scopes = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec![],
                expires_at: None,
            },
        )
        .expect_err("provision requires explicit scopes");
    assert_eq!(empty_scopes.code(), "validation_error");

    let unsupported_scope = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec!["studio:delete".to_string()],
                expires_at: None,
            },
        )
        .expect_err("unsupported scope is rejected");
    assert_eq!(unsupported_scope.code(), "validation_error");

    let past_expiry = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec!["adapter:events".to_string()],
                expires_at: Some(start_time()),
            },
        )
        .expect_err("expiry must be in the future");
    assert_eq!(past_expiry.code(), "validation_error");
    assert!(past_expiry.to_string().contains("expiresAt"));

    let missing_studio = service
        .provision_key(
            operator,
            Uuid::new_v4(),
            ProvisionKeyRequest {
                scopes: vec!["adapter:events".to_string()],
                expires_at: None,
            },
        )
        .expect_err("unknown studio is rejected");
    assert_eq!(missing_studio.code(), "studio_not_found");
    assert_eq!(missing_studio.status_code(), 404);

    let events = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::KeyProvisioned)
            .count(),
        2,
        "initial key plus explicit provision"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::KeyVerificationRejected)
            .count(),
        1,
        "insufficient-scope rejection is audited under the studio"
    );
}

#[test]
fn rotation_overlaps_old_and_new_keys_then_expires_old() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock.clone());
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");

    let rotated = service
        .rotate_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RotateKeyRequest {
                overlap_seconds: Some(3_600),
                reason: Some("scheduled rotation".to_string()),
                scopes: None,
                expires_at: None,
            },
        )
        .expect("rotation succeeds");
    assert_eq!(rotated.studio_id, registered.studio_id);
    assert_eq!(rotated.rotated_from_key_id, registered.key_id);
    assert_ne!(rotated.key_id, registered.key_id);
    assert_ne!(rotated.adapter_secret, registered.adapter_secret);
    assert_eq!(rotated.overlap_seconds, 3_600);
    assert_eq!(
        rotated.old_key_expires_at,
        start_time() + Duration::seconds(3_600)
    );
    assert_eq!(rotated.scopes, registered.scopes);

    // Both keys authenticate during the overlap window.
    let old_auth = service
        .verify_key(
            registered.studio_id,
            Some(&registered.adapter_secret),
            "adapter:events",
        )
        .expect("old key still valid during overlap");
    assert_eq!(old_auth.key_id, registered.key_id);
    let new_auth = service
        .verify_key(
            registered.studio_id,
            Some(&rotated.adapter_secret),
            "adapter:events",
        )
        .expect("new key valid immediately");
    assert_eq!(new_auth.key_id, rotated.key_id);

    let keys = service.list_keys(operator, registered.studio_id).unwrap();
    let old_summary = keys
        .iter()
        .find(|key| key.key_id == registered.key_id)
        .unwrap();
    assert_eq!(old_summary.state, StudioKeyState::Overlapping);
    assert_eq!(
        old_summary.overlap_expires_at,
        Some(start_time() + Duration::seconds(3_600))
    );
    assert_eq!(old_summary.replaced_by, Some(rotated.key_id));
    let new_summary = keys
        .iter()
        .find(|key| key.key_id == rotated.key_id)
        .unwrap();
    assert_eq!(new_summary.state, StudioKeyState::Active);
    assert_eq!(new_summary.rotated_from, Some(registered.key_id));

    let overlapping_rotation = service
        .rotate_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RotateKeyRequest::default(),
        )
        .expect_err("overlapping key cannot be rotated again");
    assert_eq!(overlapping_rotation.code(), "invalid_key_state");
    assert_eq!(overlapping_rotation.status_code(), 409);

    clock.advance(3_600);
    assert_eq!(clock.now(), start_time() + Duration::seconds(3_600));
    let expired = service
        .verify_key(
            registered.studio_id,
            Some(&registered.adapter_secret),
            "adapter:events",
        )
        .expect_err("old key is rejected once overlap elapsed");
    assert_eq!(expired.code(), "key_expired");
    assert_eq!(expired.status_code(), 401);
    assert!(!expired.to_string().contains(&registered.adapter_secret));

    service
        .verify_key(
            registered.studio_id,
            Some(&rotated.adapter_secret),
            "adapter:events",
        )
        .expect("new key remains valid after old key expires");

    let keys = service.list_keys(operator, registered.studio_id).unwrap();
    let old_summary = keys
        .iter()
        .find(|key| key.key_id == registered.key_id)
        .unwrap();
    assert_eq!(old_summary.state, StudioKeyState::Expired);
    assert_eq!(
        old_summary.expired_at,
        Some(start_time() + Duration::seconds(3_600))
    );

    let expanded_rotation = service
        .rotate_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RotateKeyRequest::default(),
        )
        .expect_err("expired key cannot be rotated");
    assert_eq!(expanded_rotation.code(), "invalid_key_state");

    let events = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    let rotation_event = events
        .iter()
        .find(|event| event.action == StudioAuditAction::KeyRotated)
        .expect("rotation audited");
    assert_eq!(rotation_event.actor_id, Some(operator.user_id));
    assert_eq!(rotation_event.key_id, Some(rotated.key_id));
    assert_eq!(rotation_event.related_key_id, Some(registered.key_id));
    assert_eq!(rotation_event.reason.as_deref(), Some("scheduled rotation"));
    assert!(events
        .iter()
        .any(|event| event.action == StudioAuditAction::KeyExpired
            && event.key_id == Some(registered.key_id)));
    assert!(events.iter().any(|event| {
        event.action == StudioAuditAction::KeyVerificationRejected
            && event.key_id == Some(registered.key_id)
            && event.detail.as_deref() == Some("key_expired")
    }));

    // Zero overlap makes the old key unusable immediately.
    let immediate = service
        .rotate_key(
            operator,
            registered.studio_id,
            rotated.key_id,
            RotateKeyRequest {
                overlap_seconds: Some(0),
                reason: Some("emergency cutover".to_string()),
                scopes: None,
                expires_at: None,
            },
        )
        .expect("zero-overlap rotation succeeds");
    assert_eq!(immediate.overlap_seconds, 0);
    assert_eq!(immediate.old_key_expires_at, clock.now());
    let rejected_new = service
        .verify_key(
            registered.studio_id,
            Some(&rotated.adapter_secret),
            "adapter:events",
        )
        .expect_err("old key rejected immediately with zero overlap");
    assert_eq!(rejected_new.code(), "key_expired");
}

#[test]
fn rotation_uses_default_overlap_and_validates_overrides() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock.clone());
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");

    let default_rotation = service
        .rotate_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RotateKeyRequest::default(),
        )
        .expect("default rotation succeeds");
    assert_eq!(
        default_rotation.overlap_seconds,
        DEFAULT_KEY_OVERLAP_SECONDS
    );
    assert_eq!(
        default_rotation.old_key_expires_at,
        start_time() + Duration::seconds(DEFAULT_KEY_OVERLAP_SECONDS)
    );

    let scoped_rotation = service
        .rotate_key(
            operator,
            registered.studio_id,
            default_rotation.key_id,
            RotateKeyRequest {
                overlap_seconds: Some(60),
                reason: Some("narrow scopes".to_string()),
                scopes: Some(vec!["studio:read".to_string()]),
                expires_at: Some(start_time() + Duration::seconds(100)),
            },
        )
        .expect("scoped rotation succeeds");
    assert_eq!(scoped_rotation.scopes, vec!["studio:read".to_string()]);
    assert_eq!(
        scoped_rotation.expires_at,
        Some(start_time() + Duration::seconds(100))
    );
    assert_eq!(
        scoped_rotation.old_key_expires_at,
        start_time() + Duration::seconds(60)
    );
    let missing_scope = service
        .verify_key(
            registered.studio_id,
            Some(&scoped_rotation.adapter_secret),
            "adapter:events",
        )
        .expect_err("new scoped key does not inherit removed scope");
    assert_eq!(missing_scope.code(), "insufficient_scope");
    service
        .verify_key(
            registered.studio_id,
            Some(&scoped_rotation.adapter_secret),
            "studio:read",
        )
        .expect("new scope works");

    clock.advance(100);
    let expired = service
        .verify_key(
            registered.studio_id,
            Some(&scoped_rotation.adapter_secret),
            "studio:read",
        )
        .expect_err("absolute expiry is enforced");
    assert_eq!(expired.code(), "key_expired");

    let fresh = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec!["adapter:events".to_string()],
                expires_at: None,
            },
        )
        .unwrap();
    for invalid_overlap in [-1, MAX_KEY_OVERLAP_SECONDS + 1] {
        let error = service
            .rotate_key(
                operator,
                registered.studio_id,
                fresh.key_id,
                RotateKeyRequest {
                    overlap_seconds: Some(invalid_overlap),
                    reason: None,
                    scopes: None,
                    expires_at: None,
                },
            )
            .expect_err("overlap outside supported range is rejected");
        assert_eq!(error.code(), "validation_error");
        assert_eq!(error.status_code(), 422);
        assert!(error.to_string().contains("overlapSeconds"));
    }

    let blank_reason = service
        .rotate_key(
            operator,
            registered.studio_id,
            fresh.key_id,
            RotateKeyRequest {
                overlap_seconds: None,
                reason: Some("   ".to_string()),
                scopes: None,
                expires_at: None,
            },
        )
        .expect_err("blank rotation reason is rejected");
    assert_eq!(blank_reason.code(), "validation_error");

    let bad_scopes = service
        .rotate_key(
            operator,
            registered.studio_id,
            fresh.key_id,
            RotateKeyRequest {
                overlap_seconds: None,
                reason: None,
                scopes: Some(vec!["unknown:scope".to_string()]),
                expires_at: None,
            },
        )
        .expect_err("unknown rotation scope is rejected");
    assert_eq!(bad_scopes.code(), "validation_error");

    let past_expiry = service
        .rotate_key(
            operator,
            registered.studio_id,
            fresh.key_id,
            RotateKeyRequest {
                overlap_seconds: None,
                reason: None,
                scopes: None,
                expires_at: Some(clock.now()),
            },
        )
        .expect_err("past rotation expiry is rejected");
    assert_eq!(past_expiry.code(), "validation_error");
    assert!(past_expiry.to_string().contains("expiresAt"));
}

#[test]
fn concurrent_rotations_have_a_single_winner() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = Arc::new(StudioKeyService::with_clock(clock));
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");

    let workers = 8;
    let barrier = Arc::new(Barrier::new(workers));
    let mut handles = Vec::new();
    for index in 0..workers {
        let service = Arc::clone(&service);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            service.rotate_key(
                operator,
                registered.studio_id,
                registered.key_id,
                RotateKeyRequest {
                    overlap_seconds: Some(3_600),
                    reason: Some(format!("worker {index}")),
                    scopes: None,
                    expires_at: None,
                },
            )
        }));
    }

    let mut successes = 0;
    let mut state_conflicts = 0;
    let mut winning_secret = None;
    for handle in handles {
        match handle.join().expect("rotation worker panicked") {
            Ok(response) => {
                successes += 1;
                winning_secret = Some(response.adapter_secret);
            }
            Err(error) => {
                assert_eq!(error.code(), "invalid_key_state");
                assert_eq!(error.status_code(), 409);
                state_conflicts += 1;
            }
        }
    }
    assert_eq!(successes, 1);
    assert_eq!(state_conflicts, workers - 1);
    assert!(winning_secret.is_some());

    let keys = service.list_keys(operator, registered.studio_id).unwrap();
    assert_eq!(keys.len(), 2, "only the winning rotation creates a key");
    let events = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::KeyRotated)
            .count(),
        1
    );
}

#[test]
fn concurrent_registration_idempotency_returns_one_secret() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = Arc::new(StudioKeyService::with_clock(clock));
    let operator = actor();

    let workers = 8;
    let barrier = Arc::new(Barrier::new(workers));
    let mut handles = Vec::new();
    for _ in 0..workers {
        let service = Arc::clone(&service);
        let barrier = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            service.register_studio(operator, request("Arena Studio"), "idem-concurrent")
        }));
    }

    let mut responses = Vec::new();
    for handle in handles {
        responses.push(
            handle
                .join()
                .expect("registration worker panicked")
                .expect("idempotent registration succeeds"),
        );
    }
    let first = &responses[0];
    for response in &responses {
        assert_eq!(response.studio_id, first.studio_id);
        assert_eq!(response.key_id, first.key_id);
        assert_eq!(response.adapter_secret, first.adapter_secret);
    }
    assert_eq!(
        service.list_keys(operator, first.studio_id).unwrap().len(),
        1
    );
    let events = service
        .list_audit_events(operator, first.studio_id)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::StudioRegistered)
            .count(),
        1
    );
}

#[test]
fn revocation_is_immediate_idempotent_and_audited() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock);
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");

    let revoked = service
        .revoke_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RevokeKeyRequest {
                reason: "credential exposed".to_string(),
            },
        )
        .expect("revocation succeeds");
    assert!(!revoked.already_revoked);
    assert_eq!(revoked.key.state, StudioKeyState::Revoked);
    assert_eq!(revoked.key.revoked_by, Some(operator.user_id));
    assert_eq!(revoked.key.revoked_at, Some(start_time()));
    assert_eq!(
        revoked.key.revocation_reason.as_deref(),
        Some("credential exposed")
    );

    let verification = service
        .verify_key(
            registered.studio_id,
            Some(&registered.adapter_secret),
            "adapter:events",
        )
        .expect_err("revoked key is rejected");
    assert_eq!(verification.code(), "key_revoked");
    assert_eq!(verification.status_code(), 403);
    assert!(!verification
        .to_string()
        .contains(&registered.adapter_secret));

    let second = service
        .revoke_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RevokeKeyRequest {
                reason: "second removal attempt".to_string(),
            },
        )
        .expect("repeated revocation is idempotent");
    assert!(second.already_revoked);
    assert_eq!(
        second.key.revocation_reason.as_deref(),
        Some("credential exposed")
    );
    assert_eq!(second.key.revoked_at, Some(start_time()));

    let events = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.action == StudioAuditAction::KeyRevoked)
            .count(),
        1,
        "repeated revoke must not duplicate audit"
    );
    let revoke_event = events
        .iter()
        .find(|event| event.action == StudioAuditAction::KeyRevoked)
        .unwrap();
    assert_eq!(revoke_event.actor_id, Some(operator.user_id));
    assert_eq!(revoke_event.reason.as_deref(), Some("credential exposed"));
    assert_eq!(revoke_event.key_id, Some(registered.key_id));

    let blank_reason = service
        .revoke_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RevokeKeyRequest {
                reason: "  ".to_string(),
            },
        )
        .expect_err("blank revocation reason is rejected");
    assert_eq!(blank_reason.code(), "validation_error");

    let unknown_key = service
        .revoke_key(
            operator,
            registered.studio_id,
            Uuid::new_v4(),
            RevokeKeyRequest {
                reason: "x".to_string(),
            },
        )
        .expect_err("unknown key is rejected");
    assert_eq!(unknown_key.code(), "key_not_found");
    assert_eq!(unknown_key.status_code(), 404);

    let unknown_studio = service
        .revoke_key(
            operator,
            Uuid::new_v4(),
            registered.key_id,
            RevokeKeyRequest {
                reason: "x".to_string(),
            },
        )
        .expect_err("unknown studio is rejected");
    assert_eq!(unknown_studio.code(), "studio_not_found");

    let revoked_rotation = service
        .rotate_key(
            operator,
            registered.studio_id,
            registered.key_id,
            RotateKeyRequest::default(),
        )
        .expect_err("revoked key cannot be rotated");
    assert_eq!(revoked_rotation.code(), "invalid_key_state");
}

#[test]
fn verification_rejects_missing_unknown_and_cross_studio_keys() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock);
    let operator = actor();
    let first = register(&service, operator, "idem-register-1");
    let second = register(&service, operator, "idem-register-2");

    let missing_none = service
        .verify_key(first.studio_id, None, "adapter:events")
        .expect_err("missing credential rejected");
    assert_eq!(missing_none.code(), "missing_credential");
    assert_eq!(missing_none.status_code(), 401);

    let missing_blank = service
        .verify_key(first.studio_id, Some("   "), "adapter:events")
        .expect_err("blank credential rejected");
    assert_eq!(missing_blank.code(), "missing_credential");

    let unknown_secret = "axs_this-is-not-a-real-secret";
    let unknown = service
        .verify_key(first.studio_id, Some(unknown_secret), "adapter:events")
        .expect_err("unknown credential rejected");
    assert_eq!(unknown.code(), "invalid_key");
    assert_eq!(unknown.status_code(), 401);
    assert!(!unknown.to_string().contains(unknown_secret));

    let cross_studio = service
        .verify_key(
            second.studio_id,
            Some(&first.adapter_secret),
            "adapter:events",
        )
        .expect_err("key is bound to its studio");
    assert_eq!(cross_studio.code(), "invalid_key");

    let missing_scope = service
        .verify_key(first.studio_id, Some(&first.adapter_secret), " ")
        .expect_err("empty required scope rejected");
    assert_eq!(missing_scope.code(), "insufficient_scope");

    let events = service
        .list_audit_events(operator, first.studio_id)
        .unwrap();
    let rejected: Vec<_> = events
        .iter()
        .filter(|event| event.action == StudioAuditAction::KeyVerificationRejected)
        .collect();
    assert_eq!(rejected.len(), 4);
    assert!(rejected.iter().all(|event| event.outcome
        == arenax_backend::service::studio_key_service::StudioAuditOutcome::Rejected));
    for event in rejected {
        let serialized = serde_json::to_string(event).unwrap();
        assert!(!serialized.contains(&first.adapter_secret));
        assert!(!serialized.contains(unknown_secret));
    }
    let second_events = service
        .list_audit_events(operator, second.studio_id)
        .unwrap();
    assert!(second_events.iter().any(|event| {
        event.action == StudioAuditAction::KeyVerificationRejected
            && event.detail.as_deref() == Some("invalid_key")
    }));
}

#[test]
fn absolute_expiry_and_overdue_sweep_are_enforced_and_audited() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock.clone());
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");

    let expiring_soon = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec!["adapter:events".to_string()],
                expires_at: Some(start_time() + Duration::seconds(10)),
            },
        )
        .unwrap();
    service
        .verify_key(
            registered.studio_id,
            Some(&expiring_soon.adapter_secret),
            "adapter:events",
        )
        .expect("valid before absolute expiry");

    let swept_later = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec!["adapter:events".to_string()],
                expires_at: Some(start_time() + Duration::seconds(20)),
            },
        )
        .unwrap();

    clock.advance(10);
    let expired = service
        .verify_key(
            registered.studio_id,
            Some(&expiring_soon.adapter_secret),
            "adapter:events",
        )
        .expect_err("absolute expiry enforced lazily");
    assert_eq!(expired.code(), "key_expired");
    assert_eq!(expired.status_code(), 401);

    clock.advance(15);
    let newly_expired = service
        .expire_overdue_keys(operator)
        .expect("maintenance sweep succeeds");
    assert_eq!(newly_expired.len(), 1);
    assert_eq!(newly_expired[0].key_id, swept_later.key_id);
    assert_eq!(newly_expired[0].state, StudioKeyState::Expired);

    let second_sweep = service
        .expire_overdue_keys(operator)
        .expect("second sweep succeeds");
    assert!(second_sweep.is_empty());

    let keys = service.list_keys(operator, registered.studio_id).unwrap();
    assert_eq!(
        keys.iter()
            .find(|key| key.key_id == expiring_soon.key_id)
            .unwrap()
            .state,
        StudioKeyState::Expired
    );
    assert_eq!(
        keys.iter()
            .find(|key| key.key_id == swept_later.key_id)
            .unwrap()
            .state,
        StudioKeyState::Expired
    );
    let events = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    assert!(events
        .iter()
        .any(|event| event.action == StudioAuditAction::KeyExpired
            && event.key_id == Some(swept_later.key_id)));
}

#[test]
fn secret_storage_failures_are_actionable() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_dependencies(clock, Arc::new(FailingVault));
    let operator = actor();

    let error = service
        .register_studio(operator, request("Arena Studio"), "idem-fail")
        .expect_err("vault protect failure fails registration");
    assert_eq!(error.code(), "secret_storage_error");
    assert_eq!(error.status_code(), 500);
    assert!(error.retryable());

    let keys = service.list_keys(operator, Uuid::new_v4()).unwrap_err();
    assert_eq!(keys.code(), "studio_not_found");
}

#[test]
fn non_operators_cannot_manage_studio_keys_or_audit() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock);
    let operator = actor();
    let registered = register(&service, operator, "idem-register-1");
    let non_operator = Actor::non_operator(Uuid::new_v4());

    let calls: Vec<Result<(), StudioKeyError>> = vec![
        service
            .register_studio(non_operator, request("Arena Studio"), "idem-nope")
            .map(|_| ()),
        service
            .provision_key(
                non_operator,
                registered.studio_id,
                ProvisionKeyRequest {
                    scopes: vec!["adapter:events".to_string()],
                    expires_at: None,
                },
            )
            .map(|_| ()),
        service
            .list_keys(non_operator, registered.studio_id)
            .map(|_| ()),
        service
            .rotate_key(
                non_operator,
                registered.studio_id,
                registered.key_id,
                RotateKeyRequest::default(),
            )
            .map(|_| ()),
        service
            .revoke_key(
                non_operator,
                registered.studio_id,
                registered.key_id,
                RevokeKeyRequest {
                    reason: "nope".to_string(),
                },
            )
            .map(|_| ()),
        service
            .list_audit_events(non_operator, registered.studio_id)
            .map(|_| ()),
        service.expire_overdue_keys(non_operator).map(|_| ()),
    ];

    for result in calls {
        let error = result.expect_err("non-operator must be rejected");
        assert_eq!(error.code(), "operator_required");
        assert_eq!(error.status_code(), 403);
    }

    // Operator access still works and the key was never modified.
    assert_eq!(
        service
            .list_keys(operator, registered.studio_id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn responses_summaries_audit_and_errors_never_expose_secret_material() {
    let clock = Arc::new(FixedClock::new(start_time()));
    let service = StudioKeyService::with_clock(clock.clone());
    let operator = actor();

    let registered = register(&service, operator, "idem-register-1");
    let provisioned = service
        .provision_key(
            operator,
            registered.studio_id,
            ProvisionKeyRequest {
                scopes: vec!["adapter:events".to_string()],
                expires_at: None,
            },
        )
        .unwrap();
    let rotated = service
        .rotate_key(
            operator,
            registered.studio_id,
            provisioned.key_id,
            RotateKeyRequest {
                overlap_seconds: Some(3_600),
                reason: Some("secret hygiene test".to_string()),
                scopes: None,
                expires_at: None,
            },
        )
        .unwrap();
    let revoked = service
        .revoke_key(
            operator,
            registered.studio_id,
            rotated.key_id,
            RevokeKeyRequest {
                reason: "cleanup".to_string(),
            },
        )
        .unwrap();

    let secrets = [
        registered.adapter_secret.clone(),
        provisioned.adapter_secret.clone(),
        rotated.adapter_secret.clone(),
    ];

    let debug_outputs = [
        format!("{registered:?}"),
        format!("{provisioned:?}"),
        format!("{rotated:?}"),
    ];
    for output in &debug_outputs {
        assert!(output.contains("[REDACTED]"));
        for secret in &secrets {
            assert!(!output.contains(secret));
        }
    }

    let summaries = service.list_keys(operator, registered.studio_id).unwrap();
    let summaries_json = serde_json::to_string(&summaries).unwrap();
    let audit = service
        .list_audit_events(operator, registered.studio_id)
        .unwrap();
    let audit_json = serde_json::to_string(&audit).unwrap();
    let revoke_json = serde_json::to_string(&revoked).unwrap();
    for output in [&summaries_json, &audit_json, &revoke_json] {
        for secret in &secrets {
            assert!(
                !output.contains(secret),
                "serialized metadata exposed secret material: {output}"
            );
        }
        assert!(!output.contains("\"verifier\""));
        assert!(!output.contains("\"adapterSecret\""));
    }

    // Serialized summaries still expose the safe prefix for operator
    // identification and never the full key material.
    assert!(summaries_json.contains(&registered.key_prefix));
    assert!(summaries
        .iter()
        .all(|summary| summary.key_prefix.chars().count() == 12));

    let rejected = service
        .verify_key(
            registered.studio_id,
            Some(&rotated.adapter_secret),
            "adapter:events",
        )
        .expect_err("revoked key rejected");
    let error_json = rejected.to_json().to_string();
    for secret in &secrets {
        assert!(!error_json.contains(secret));
        assert!(!rejected.to_string().contains(secret));
    }
}

#[test]
fn clock_advance_helpers_work() {
    let clock = FixedClock::new(start_time());
    assert_eq!(clock.now(), start_time());
    clock.advance(30);
    assert_eq!(clock.now(), start_time() + Duration::seconds(30));
    clock.set(start_time() + Duration::seconds(90));
    assert_eq!(clock.now(), start_time() + Duration::seconds(90));
}
