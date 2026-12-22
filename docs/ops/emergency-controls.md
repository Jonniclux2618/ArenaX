# Emergency Operational Controls (Issues #430, #431)

## Owner

- **Authoritative owner:** backend control-plane (`backend/src/service/operational_controls.rs`).
- **API surface:** `backend/src/http/emergency_control_handler.rs` under `/api/admin/controls`.
- **Persistence/audit:** `operational_controls` and `operational_control_audit` tables.

## Purpose

Operators can selectively disable **new** high-risk writes during incidents while preserving safe reads and recovery operations:

- `match_creation` — blocks `POST /api/matches` and matchmaking queue joins.
- `payments` — blocks deposit/withdrawal initiation and deposit verification.
- `tournament_registration` — blocks new tournament registration.

Read endpoints (status/history/leaderboards/etc.) remain available. Existing in-flight recovery flows (for example account recovery endpoints) are not blocked by these controls.

## Data/API Contract

### Control keys

`match_creation | payments | tournament_registration`

### States

- `blocked=false` — control inactive.
- `blocked=true` — control active until explicitly cleared or `expires_at` passes.

Expiry is enforced at read/check time (auto-expiry) to avoid silent stale blocks after outages.

### Endpoints (admin only)

- `GET /api/admin/controls` — list controls (defaults shown for missing rows).
- `GET /api/admin/controls/{key}` — get one control status.
- `PUT /api/admin/controls/{key}` — set/clear control.
- `GET /api/admin/controls/{key}/audit?limit=50` — recent audit records.

`PUT` body:

```json
{
  "blocked": true,
  "reason": "payment provider incident",
  "expires_at": "2026-12-22T12:00:00Z",
  "request_id": "incident-123"
}
```

Validation:
- `reason` required when `blocked=true`.
- `expires_at` must be in the future when provided.
- invalid keys return `400`.
- unauthorized/forbidden callers return `401/403`.

## Authorization & Privacy

- Admin/super-admin role required.
- Actor ID and request correlation ID are recorded in audit rows.
- No secrets or personal data are stored in control records; reason text must be operator incident context only.

## Idempotency / Retries

- `PUT` is safe to retry: it records an audit entry per applied change request and updates the row transactionally.
- Read paths are safe and side-effect free.
- Block checks are deterministic and return `503 Service Unavailable` with an explicit control-key message.

## Rollout

1. Deploy migration `20261222000001_operational_controls`.
2. Deploy backend with control service/routes.
3. Verify admin can list controls and toggle a non-production control in staging.
4. During incident: set control with reason + expiry.
5. After recovery: clear control (`blocked=false`) and confirm blocked endpoints accept new requests.

## Recovery / Rollback

- Preferred rollback is clearing the control (audited).
- If code rollback required, controls table remains backward-compatible; unavailable keys default to unblocked reads.
- Never bypass by deleting audit rows.

## Diagnostics / Telemetry

- Structured log on change: `Operational control updated` with key, blocked, actor, request_id.
- Audit table provides operator-visible transition history.
- API responses include active state, reason, expiry, version, and timestamps.
