# Development

## Getting started

Install dependencies and run the local toolchain as described in the project README. Soroban contract tests run against the repository's Soroban test environment (`soroban-sdk` testutils).

## Cross-contract settlement conformance tests

- `src/` — application source.
- `src/auth/` — authentication service boundary (password, OTP, and passkey flows).
- `tests/` — automated coverage.
- `tests/contract/` — OpenAPI response-conformance contract tests.

### Shared fixture

A single fixture (in the settlement integration test module) sets up the token, escrow, match, and tournament contracts once and exposes helpers that replay the canonical settlement sequence:

1. token `approve` / `transfer` for the escrowed amount
2. escrow `deposit` (or `fund`) for the match
3. match `settle` / `finalize` referencing the escrow
4. tournament `record_result` / `payout` consuming the settled match

Every conformance test reuses this fixture so the call graph under test matches the one settlement actually performs.

### What the tests assert

- **Authorization** — each cross-contract boundary is called with the expected auth context; unauthorized callers are rejected at the token, escrow, match, and tournament boundaries.
- **Amount units** — the same amount is expressed consistently (stroops / base units) across token, escrow, match, and tournament calls; no silent scaling between boundaries.
- **Event emission** — each contract emits its expected event on the settlement path, and the events carry the amounts and identifiers the next contract consumes.
- **Failure rollback** — a failure injected at any boundary rolls back the whole call graph, leaving no partial state and preserving immutable financial history and explicit transaction finality.

### Failure injection and edge cases

Focused automated tests inject failures at each cross-contract boundary and cover:

- **Retry** — a failed settlement can be retried and succeeds once the injected failure is removed, without double-spending.
- **Failure** — a mid-sequence failure reverts all prior writes across contracts.
- **Duplicate delivery** — replaying the same settlement (or the same event) is idempotent and does not create duplicate payouts or records.

## Soroban resource budgets

CI tracks per-entrypoint Soroban resource use so a hot contract entrypoint cannot silently
exceed its expected CPU, memory, or ledger read/write budgets even when the overall build
succeeds.

### Recording usage

For each representative entrypoint, CI runs the deterministic fixtures on the pinned
toolchain and records the measured resources:

- CPU instructions,
- memory bytes,
- ledger reads,
- ledger writes.

Measurements are captured per entrypoint (not just per contract) so a regression in one
entrypoint is attributable. Fixtures must be deterministic and produce stable results across
repeated CI runs on the pinned toolchain; flaky or non-deterministic fixtures are not
accepted as budget evidence.

### Versioned budgets

Reviewed budgets live in version control alongside the fixtures. Each budget entry names the
entrypoint and the expected ceiling for every tracked resource. Budgets are versioned: any
change to a budget is a reviewed change, not an incidental side effect of a code edit.

### Regression handling

CI compares recorded usage against the reviewed, versioned budgets and fails when an
entrypoint exceeds its budget. A failure MUST report:

- the entrypoint that regressed, and
- the per-resource delta (measured vs. budgeted) for each exceeded resource.

Intentional increases require a documented review: update the versioned budget in the same
change and record the rationale in the review so the increase is explicit and auditable.

### Validation

Use deterministic fixtures and verify stable results across repeated CI runs on the pinned
toolchain. Include focused automated tests for retry, failure, and duplicate-delivery cases
so budget enforcement itself is covered, not only the happy path.

## Testing

Add focused automated coverage for passkey authorization, failure handling, and recovery
boundaries. At minimum cover:

- origin substitution attempts,
- challenge replay,
- cloned credential metadata (sign-counter regression),
- multi-device registration,
- fallback behavior for unsupported clients.

## API contract tests

The versioned OpenAPI specification is the source of truth for published operations. Contract
tests in `tests/contract/` exercise the real service boundary (not generated fixtures) and
assert, for each operation in scope:

- the response **status code**,
- **required fields** are present,
- **nullability** matches the schema (nullable fields may be `null`; non-nullable fields may not),
- **error response shapes** for the documented failure statuses.

A deliberate schema mismatch must fail the test and report the offending **operation** and
**field** so the failure is actionable. Generated fixtures are never a substitute for these
implementation-level checks.

### Adding an operation to the contract suite

1. Add or update the operation in the versioned OpenAPI specification.
2. Add a case under `tests/contract/` that calls the real handler/service for that operation and
   asserts status code, required fields, nullability, and error shapes against the spec.
3. Include at least one failure-path case (e.g. authorization or validation error) so error
   response shapes are covered.
4. Run the focused contract suite locally and confirm CI runs it on every change.

## Game-studio integration onboarding kit

This kit is the authoritative reference for studios integrating with ArenaX. It defines the
ownership boundary, the data/API contract, lifecycle transitions, and the operational
runbook so implementations do not diverge across services.

### Ownership and contract

- **Authoritative owner:** the ArenaX platform team owns the integration contract (registration,
  adapter interface, callback signing, and lifecycle state machine). Studios own their adapter
  implementation and the credentials issued to them.
- **Data/API contract:** studios register once to receive a `studio_id` and scoped credentials,
  then implement the adapter endpoints described below. All requests are scoped to the
  authenticated `studio_id`; cross-studio access is rejected at the service boundary.
- **Lifecycle transitions:** `pending -> active -> suspended -> revoked`. Only `active` studios
  may receive callbacks or submit results. Transitions are audited with actor, timestamp, and
  reason; `revoked` is terminal.
- **Compatibility:** the contract is versioned. Additive fields are backward compatible;
  breaking changes ship behind a new version with a documented deprecation window. Studios
  must tolerate unknown fields and must not depend on field ordering.

### Registration flow

1. Studio submits a registration request with legal entity, contact, and callback base URL.
2. ArenaX validates the request and issues a `studio_id` plus scoped credentials in `pending`.
3. Studio completes sandbox verification (below); on success the studio moves to `active`.
4. Repeated registration requests with the same idempotency key return the original result
   rather than creating duplicate studios.

### Adapter contracts

Studios implement a small adapter surface. Each endpoint must be idempotent on its request key
and return explicit, actionable errors for invalid, unauthorized, stale, and failure cases:

- `POST /adapter/verify` — handshake used during sandbox certification.
- `POST /adapter/events` — receives signed ArenaX callbacks; must acknowledge with `2xx`
  only after durable persistence.
- `GET /adapter/health` — liveness/readiness probe used by the platform.

Invalid payloads return `400` with a machine-readable error code; unauthorized or stale
requests return `401`/`409` respectively; transient failures return `5xx` so ArenaX can retry.

### Callback signing

Every callback is signed with the studio's shared secret using HMAC-SHA256 over the raw
request body and a timestamp header. Studios must:

- verify the signature in constant time before processing,
- reject requests whose timestamp is outside the allowed skew window (stale), and
- deduplicate by event id so repeated delivery is safe.

Secrets are never logged. Signature verification failures return `401` without echoing the
secret or expected signature.

### Local test harness

A local harness replays signed callbacks against a studio adapter so integration can be
tested without the sandbox. It covers the normal path plus retry, duplicate-delivery, and
stale-timestamp cases, and asserts the adapter's persisted state and responses.

### Sandbox setup

Studios receive sandbox credentials and a sandbox callback URL. The sandbox mirrors the
production contract, enforces the same authorization and privacy boundaries, and is reset
on request. Sandbox traffic is isolated from production data.

### Certification checklist

Before production cutover a studio must demonstrate:

- successful registration and sandbox verification,
- correct callback signature verification and stale-timestamp rejection,
- idempotent handling of duplicate event delivery,
- explicit error responses for invalid, unauthorized, and failure cases,
- no secrets or unnecessary personal data in logs or telemetry.

### Support escalation

Integration issues escalate from the studio's technical contact to the ArenaX platform team.
Include the `studio_id`, correlation id, timestamp, and the failing endpoint in the escalation;
never include secrets or raw personal data. Operationally significant transitions (registration,
lifecycle changes, certification, cutover) emit audit events.

### Production cutover

1. Complete the certification checklist in the sandbox.
2. ArenaX promotes the studio to `active` with production credentials.
3. Route a small canary of callbacks to production and verify acknowledgements.
4. Expand traffic; keep the sandbox available for regression testing.

Rollback: suspend the studio (`active -> suspended`) to stop callbacks without deleting
history, then resume or revoke as needed. Suspension and revocation are audited.

## Contributing

Keep changes scoped, follow existing patterns, and include tests for security-relevant
behavior. Do not weaken existing authentication flows when adding new ones.
