# Capacity-Aware Maintenance Mode by Product Capability (Issue #431)

## Owner

- **Authoritative owner:** backend control-plane (`backend/src/service/operational_controls.rs`).
- **API surface:** `backend/src/http/emergency_control_handler.rs` under `/api/admin/controls`.
- **Persistence/audit:** `operational_controls` and `operational_control_audit` tables.

## Purpose

Operators can selectively disable **new** high-risk writes during incidents or capacity saturation while preserving safe reads and recovery operations:

- `match_creation` — blocks `POST /api/matches` and matchmaking queue joins.
- `payments` — blocks deposit/withdrawal initiation and deposit verification.
- `tournament_registration` — blocks new tournament registration.

Read endpoints (status/history/leaderboards/etc.) remain available. Existing in-flight recovery flows (for example account recovery endpoints) are not blocked by these controls.

## Data/API Contract

### Control keys

`match_creation | payments | tournament_registration`

### States and capacity awareness

- `blocked=false` — manual block inactive.
- `blocked=true` — manual block active until explicitly cleared or `expires_at` passes.
- `capacity_percent` — observed capacity utilization for the capability (`0..=100`, nullable). At `100`, the capability automatically enters **capacity-aware maintenance mode** (`maintenance_mode=true`), blocking new writes even when `blocked=false`. Reducing `capacity_percent` below `100` clears the capacity block.

Expiry is enforced at read/check time (auto-expiry) to avoid silent stale blocks after outages.

### Endpoints (admin only)

- `GET /api/admin/controls` — list controls (defaults shown for missing rows).
- `GET /api/admin/controls/{key}` — get one control status (includes `maintenance_mode` and `capacity_percent`).
- `PUT /api/admin/controls/{key}` — set/clear control or update capacity utilization.
- `GET /api/admin/controls/{key}/audit?limit=50` — recent audit records (including capacity transitions).

`PUT` body:

```json
{
  "blocked": true,
  "reason": "payment provider incident",
  "expires_at": "2026-12-22T12:00:00Z",
  "capacity_percent": 95,
  "request_id": "incident-123"
}
```

Validation:
- `reason` required when `blocked=true`.
- `expires_at` must be in the future when provided.
- `capacity_percent` must be between `0` and `100` when provided.
- invalid keys, invalid capacity, or expired timestamps return `400`.
- unauthorized/forbidden callers return `401/403`.

## Authorization & Privacy

- Admin/super-admin role required (`security/authorization-policy.json`, `backend/src/auth/middleware.rs`).
- Actor ID, action (`blocked`, `unblocked`, `capacity_maintenance`), capacity before/after, and request correlation ID are recorded in audit rows.
- No secrets or personal data are stored in control records; reason text must be operator incident/capacity context only.

## Idempotency / Retries

- `PUT` is safe to retry: it records an audit entry per applied change request and updates the row transactionally (`FOR UPDATE` + version increment).
- Read paths are safe and side-effect free; capacity blocks are evaluated without mutating stored state.
- Block checks are deterministic and return `503 Service Unavailable` with an explicit control-key, reason, capacity, and expiry message.

## Compatibility Strategy

- `capacity_percent` is nullable; existing/unset values behave as unblocked for capacity.
- `maintenance_mode` is a derived response field and does not change existing `blocked`, `reason`, or `expires_at` semantics.
- Audit columns are additive; rollback of application code leaves the tables backward-compatible.

## Rollout

1. Deploy migration `20261222000001_operational_controls`.
2. Deploy backend with control service/routes.
3. Verify admin can list controls and toggle a non-production control in staging.
4. During incident or capacity saturation: set control with reason + expiry and/or update `capacity_percent`.
5. After recovery: clear control (`blocked=false`) and lower `capacity_percent` below `100`, then confirm blocked endpoints accept new requests.

## Recovery / Rollback

- Preferred rollback is clearing the control (audited) and reducing capacity utilization below `100`.
- If code rollback required, controls table remains backward-compatible; unavailable keys default to unblocked reads.
- Never bypass by deleting audit rows.

## Diagnostics / Telemetry

- Structured log on change: `Operational control updated` with key, blocked, capacity_percent, action, actor, request_id.
- Audit table provides operator-visible transition history.
- API responses include active state, derived maintenance mode, reason, expiry, capacity, version, and timestamps.
