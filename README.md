# Handsoff

Handsoff is a production GitHub issue runner that proposes surgical, scope-faithful changes to real repositories.

## API contract tests

The published API operations are gated on OpenAPI response conformance. Contract tests live alongside the service boundary and validate, for each operation in scope:

- status codes
- required fields
- nullability
- error response shapes

A deliberate schema mismatch fails the test with the operation name and the offending field, so regressions are easy to locate. Generated fixtures are never used as a substitute for implementation-level checks — the tests exercise the real handlers.

### Adding an operation to the contract suite

1. Add the operation to the versioned OpenAPI specification.
2. Add a contract test for the operation next to the existing ones, asserting status codes, required fields, nullability, and error response shapes against the real handler.
3. Run the focused contract suite locally and confirm it passes in CI.

## API deprecation and sunset policy

Deprecated aliases are never removed without measurable usage and a documented warning window. The versioning flow at the canonical service boundary emits the following response headers on deprecated routes only:

- `Deprecation` — the date the alias was marked deprecated (RFC 7231 / IMF-fixdate).
- `Sunset` — the date the alias is scheduled for removal (RFC 7231 / IMF-fixdate).
- `Link` — a stable migration link, e.g. `<https://docs.example.com/migrations/v1-to-v2>; rel="deprecation"`.

Canonical (non-deprecated) routes must not emit any of these headers. Contract tests assert the headers are present on aliases and absent on canonical routes.

### Usage telemetry

Each deprecated operation records per-operation usage telemetry so removal is driven by data rather than guesswork. Each record captures:

- route version (e.g. `v1`)
- client class (e.g. `browser`, `server`, `unknown`)
- usage count

## API Boundary Conventions

All canonical service responses use explicit boundary representations so clients never have to infer formatting.

### Money

- Monetary amounts are returned as an **exact decimal string** (e.g. `"1234.50"`) paired with an explicit ISO 4217 `currency` code (e.g. `"USD"`).
- Amounts are never returned as floats or as bare minor units; clients must not assume a scale.

### Timestamps

- All timestamps are emitted as **unambiguous UTC instants** in RFC 3339 form with a `Z` offset (e.g. `"2024-03-10T07:30:00Z"`).
- Local times and offset-less values are never returned; daylight-saving transitions therefore cannot change the meaning of a stored instant.

### Locale

- `locale` is an explicit client **preference** (BCP 47, e.g. `"en-US"`), not a server-inferred formatting decision.
- When a requested locale is unsupported, the service falls back to the documented default locale and reports the resolved locale in the response.

### Validation

- Invalid or unsupported `locale`, `currency`, or `timezone` input is rejected with a **typed validation error** (a stable error code plus the offending field) rather than being silently coerced or formatted server-dependently.

## Typed Soroban Client Bindings

Client bindings are generated from the checked-in contract interface artifact (`contracts/interfaces/soroban-interface.json`). The artifact is the single source of truth for Soroban function signatures, return values, emitted events, and contract error codes.

### Versioning and Pinning

- Every generated binding set is stamped with the artifact's `network` and `contractVersion`.
- Bindings refuse to construct a client when the requested network or contract version does not match the artifact they were generated from, so a consumer cannot accidentally mix network or contract versions.
- Regenerate bindings whenever the interface artifact changes; never hand-edit generated output.

### Generation and CI Verification

- Regenerate Rust and TypeScript bindings from the artifact with the project's binding generator.
- CI runs the generator in check mode and fails the build when the committed bindings are stale relative to the interface artifact, so generated output stays current.

### Consumer Validation

- A small Rust consumer and a small TypeScript consumer compile against the generated bindings.
- Focused automated tests exercise a deliberate interface change plus retry, failure, and duplicate-delivery cases to confirm typed arguments, return values, events, and contract errors stay in sync with the artifact.

## Economic Simulation

The token and marketplace economics are exercised by a deterministic simulation that models multiple user archetypes, adversarial behavior, emission schedules, and liquidity shocks. It is a decision aid, not proof of safety.

### Scenario Inputs

Scenarios are checked in under `simulation/scenarios/` as versioned JSON. Each scenario pins the seed, archetype mix, adversarial actors, emission schedule, and liquidity-shock timeline so a run is reproducible from the checked-in inputs alone. Changing a scenario is a reviewed change to that file.

### Report Thresholds

The simulation report surfaces three classes of thresholds:

- **Solvency** — treasury/emission runway must stay positive across the full horizon under every scenario.
- **Concentration** — no single actor or archetype may exceed the reviewed share of supply or marketplace volume.
- **Sensitivity** — the report flags parameters whose small perturbation flips a solvency or concentration outcome.

### CI Smoke Scenarios

CI runs a small set of smoke scenarios with reviewed bounds. A smoke run fails when a scenario breaches its reviewed solvency, concentration, or sensitivity bounds. Focused tests cover retry, failure, and duplicate-delivery cases so the simulation harness itself is trusted.

### Updating Assumptions

Maintainers update assumptions by editing the checked-in scenario inputs and the reviewed bounds, then re-running the simulation and attaching the report to the change. Simulation results inform review; they do not replace audits, monitoring, or on-chain invariants.

## Game-Studio Integration Onboarding Kit

This kit is the authoritative contract for studios integrating a game with ArenaX. The **ArenaX Integrations team** owns the integration API, adapter contract, and callback signing keys; studios own their adapter implementation and game-side state.

### Ownership and Data/API Contract

- **Owner:** ArenaX Integrations team owns the registration API, adapter contract, and signing key lifecycle. Studios own their adapter and game backend.
- **Registration API:** `POST /v1/studios/register` creates a studio record and returns a `studioId` plus a one-time `adapterSecret`. Registration is idempotent on the client-supplied `Idempotency-Key`; replaying the same key returns the original response and never issues a second secret.
- **Adapter contract:** a studio adapter exposes `POST /v1/adapter/events` (ArenaX → studio) and `POST /v1/adapter/health` (studio → ArenaX). Event payloads carry `eventId`, `type`, `occurredAt` (RFC 3339 UTC), and `data`. Adapters must treat `eventId` as the idempotency key and acknowledge with `2xx` only after durable persistence.
- **Compatibility:** the adapter contract is versioned via the `X-ArenaX-Contract-Version` header. ArenaX supports the current and previous minor versions; breaking changes ship as a new major version with a documented sunset window (see the deprecation policy above).

### Lifecycle Transitions

A studio integration moves through explicit states: `registered` → `sandbox` → `certified` → `production`, with `suspended` reachable from any state and `deprecated` reachable from `production`. Transitions are recorded with an actor, timestamp, and reason so operators can audit how an integration reached its current state. Invalid transitions (e.g. `registered` → `production`) are rejected with a typed error naming the current and requested states.

### Authorization and Privacy Boundaries

- Every adapter request is authenticated with the studio's signing key; requests with a missing, unknown, or revoked key are rejected with `401`/`403` and a typed error code.
- Callback payloads carry only the minimum fields required to process the event; secrets, tokens, and unnecessary personal data are never included in events or logs.
- Adapter endpoints must be HTTPS; plaintext endpoints are rejected at registration time.

### Game Integration Compatibility and Deprecation Policy

Game integrations (adapters and game builds) are governed by an explicit compatibility contract so obsolete integrations fail predictably instead of silently misbehaving.

#### Supported Ranges and Minimum Versions

- Each integration declares its `adapterVersion` and `gameBuildVersion` (semantic versions) at registration and on every adapter request via `X-ArenaX-Adapter-Version` and `X-ArenaX-Game-Build`.
- ArenaX publishes a supported range per contract major version: a **minimum compatible version** and a **maximum tested version**. Requests below the minimum compatible version are rejected with `426 Upgrade Required` and a typed error naming the minimum required version.
- Requests above the maximum tested version are accepted but flagged as `untested` in diagnostics so operators can see drift before it becomes breakage.

#### Warning Windows

- When a version falls inside a **warning window** (within one minor release of the minimum compatible version, or within one minor release of a scheduled sunset), ArenaX emits a `Warning` response header and records a deprecation telemetry event.
- Warning windows are announced at least 90 days before the minimum compatible version advances, and the announcement is recorded in the integration changelog.

#### Safe Disable Path for Obsolete Integrations

- Operators can disable an obsolete integration without deleting its record: `POST /v1/studios/{studioId}/disable` transitions the integration to `deprecated` (or `suspended` for immediate stop) with an actor, timestamp, and reason.
- While disabled, adapter callbacks are rejected with `410 Gone` and a typed error naming the replacement version, and outbound events are queued rather than dropped so recovery is possible.
- Re-enabling is an explicit transition back to `sandbox` or `production`; it is never implicit on the next request.

#### Diagnostics and Audit

- Compatibility decisions (accepted, warned, rejected, disabled) are recorded as audit events with the studio ID, versions, and outcome — never with secrets or personal data.
- Operators can query the current compatibility status of an integration to see its declared versions, supported range, and any active warning window.

#### Rollout and Recovery

- New minimum compatible versions roll out in stages: announce, warn, then enforce. Enforcement is reversible by lowering the minimum compatible version while the warning window is still open.
- Focused automated tests cover the normal path plus boundary (exactly at minimum/maximum), stale-version, disabled-integration, and repeated-request cases, asserting both persisted state and externally observable responses.

## Handsoff notes

<!-- handsoff-issue-371 -->
- #371: Create a player progression ledger for earned unlocks

<!-- handsoff-issue-341 -->
- #341: Establish an authoritative game catalog lifecycle

<!-- handsoff-issue-331 -->
- #331: Snapshot game rules and version at match creation

<!-- handsoff-issue-332 -->
- #332: Expose per-game integration health and degradation states
