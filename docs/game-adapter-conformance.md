# Game Adapter Conformance Harness

Owner: ArenaX Integrations team. Studios own their adapter implementation;
ArenaX owns the adapter contract, fixtures, and the harness that verifies it.

The conformance harness gives a studio adapter a deterministic fake game
provider and a checked-in fixture suite. It exercises the same production
contract boundary (`arenax_backend::adapters::AdapterContract`) that validates
live adapter traffic, so passing locally is meaningful evidence for
certification.

## Contract operations covered

| Operation | Contract entry point | Success outcome |
| --- | --- | --- |
| `POST /v1/adapter/events` | `AdapterContract::invoke_event` / `GameAdapter::deliver_event` | `AdapterAck { event_id, duplicate }` after durable persistence |
| `POST /v1/adapter/health` | `AdapterContract::invoke_health` / `GameAdapter::health` | `ValidatedAdapterHealth { status, contract_version, checked_at }` |

Every request must carry `X-ArenaX-Contract-Version`. The current and previous
minor versions of the active major version are accepted; the previous minor is
accepted with a `Warning: 299 - "..."` response header. Missing, malformed, and
out-of-window versions are rejected before the adapter is called.

Event payload requirements:

- `eventId`: non-empty string, unique per event (deduplication key)
- `type`: non-empty string
- `occurredAt`: RFC 3339 timestamp using UTC (`Z` or `+00:00`)
- `data`: JSON object
- unknown additive fields are tolerated

Adapters must persist an event before acknowledging it, deduplicate on
`eventId`, acknowledge an identical replay with `duplicate: true`, and reject
reuse of an `eventId` with different content as `duplicate_conflict` (409).

## Using the harness

The reusable harness lives in
`backend/tests/support/game_adapter_harness.rs`. A typical adapter conformance
test looks like:

```rust
mod support;

use arenax_backend::adapters::AdapterContract;
use support::game_adapter_harness::{event_fixtures, FakeGameProvider};

#[test]
fn my_adapter_passes_the_event_contract() {
    let contract = AdapterContract::default();
    let provider = FakeGameProvider::new();
    for fixture in event_fixtures() {
        // Drive the fixture through your adapter/contract boundary.
        let _ = contract.invoke_event(
            &provider,
            Some("1.1.0"),
            fixture.payload.as_bytes(),
        );
    }
}
```

`FakeGameProvider` is `Send + Sync` and supports:

- durable persistence before acknowledgement
- duplicate detection with `duplicate: true` and conflict detection
- one-shot event/health failures such as
  `AdapterContractError::Timeout { operation: "deliver_event" }` and
  `Unavailable`
- configurable health status, contract version, and timestamp

Inspect `persisted_event_count()`, `persisted_event_ids()`,
`persisted_fingerprint()`, `delivery_attempts()`, `acks_after_persistence()`,
`health_attempts()`, and `last_health_request()` to assert persisted state and
observable outcomes.

## Checked-in fixtures

Fixtures live under `backend/tests/fixtures/game_adapter/`:

- `events/`: valid event payloads (including additive unknown fields) and
  malformed/invalid payloads (`missing_event_id`, `missing_type`,
  `bad_timestamp`, `non_utc_timestamp`, `data_not_object`, `truncated`)
- `health/`: healthy/degraded health responses, health requests, and malformed
  or invalid payloads
- `versions/version_cases.json`: version negotiation matrix (current minor,
  previous minor with deprecation, unsupported major/minor-gap, malformed, and
  missing header)

Conformance tests live in `backend/tests/game_adapter_conformance.rs` and cover
all fixtures, duplicate delivery (including concurrent delivery), timeout and
transient-failure retries without duplicate persistence, health validation, and
version negotiation. They also assert that rejected payloads never reach or
persist in the adapter.

## Running conformance tests in CI

```bash
cd backend
SQLX_OFFLINE=true cargo test --test game_adapter_conformance
SQLX_OFFLINE=true cargo test --lib adapters::
```

## Error codes

| HTTP status | Code | Retryable | Meaning |
| --- | --- | --- | --- |
| 400 | `missing_contract_version` | no | Required contract version header absent or empty |
| 400 | `malformed_contract_version` | no | Header is not `major.minor[.patch]` |
| 400 | `malformed_payload` | no | Body is empty, truncated, or not a JSON object |
| 409 | `duplicate_conflict` | no | Same `eventId` delivered with different content |
| 422 | `missing_field` | no | Required payload field missing |
| 422 | `invalid_field` | no | Field has wrong type/format (e.g. non-UTC timestamp) |
| 426 | `unsupported_contract_version` | no | Version outside the current/previous minor window |
| 503 | `adapter_unavailable` | yes | Transient adapter failure; retry with the same `eventId` |
| 504 | `adapter_timeout` | yes | Adapter timed out; retry with the same `eventId` |

Error responses serialize with `code`, `message`, `status`, and `retryable`
fields. Do not include secrets or unnecessary personal data in event payloads,
error messages, or adapter logs.
