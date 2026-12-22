# Backend Authorization Matrix

All routes are protected by `AuthMiddleware` unless listed as public below. Protected routes require a valid access token; refresh tokens are not accepted as bearer credentials. Authorization failures are denied by default.

| Resource / operation | Player | Moderator | Admin / super-admin | Public |
| --- | --- | --- | --- | --- |
| Health and CSRF token retrieval | No | No | No | Read |
| Authentication registration, login, refresh | No | No | No | Write |
| API documentation | No | No | No | Read |
| Tournament and leaderboard reads | No | No | No | Read |
| Tournament participation, wallet, profile, notifications, matchmaking, staking | Own account/resources only | Own account/resources only | All where the handler permits | No |
| Notification preference center (`/api/notifications/preferences`) | Own preferences only | Own preferences only | Own preferences only | No |
| Disputes and player suspensions | Own dispute/appeal only | Moderate / review | Moderate / review | No |
| IP lists, feature flags, cache controls, idempotency administration, bad-actor management, auth analytics | No | No | Read/write | No |
| Studio integration key lifecycle (`/api/v1/studios/*`) | No | No | Read/write | No |
| Payment provider callbacks | No | No | No | Write with provider signature verification |
| Metrics scrape | No | No | No | Read |
| WebSocket user and match channels | Own user channel; participant match channels | As participant or moderator | All authorized channels | No |

## Enforcement

- `AuthMiddleware` is mounted at the application layer, so it covers both `/api`-scoped handlers and modules mounted at the app level.
- The middleware's public-route allowlist is method-and-path based. Any route not explicitly listed requires authentication.
- Admin-only and staff-only route families are checked centrally in `required_roles`; handler-level ownership checks remain required for user-owned records and resource-specific decisions.
- Session listing and revocation are user-scoped. API-key authentication must use `authenticate_key_for_scope`, which rejects missing scopes and atomically enforces expiration and usage limits.
- Public webhook handlers must validate their provider signature before changing state.

When adding a route, update the matrix and public allowlist together. Do not infer ownership from request-supplied user IDs; derive the caller from claims and scope database queries to that identity.

## Route notes added with issues #444–#447

- `PUT /api/tournaments/{id}/seeding` (#444) — authenticated route, role check
  enforced in the handler (`require_organizer_or_admin`: admin, super_admin or
  organizer), the same principal set that may create tournaments. The shared
  policy file cannot express this rule because its path prefixes cannot carry a
  parameterized `{id}` segment, so the check lives beside the handler exactly
  like `create_tournament`'s. Writes are audited (`actor`, `tournament_id`,
  entry count) and refused with `409` once a bracket has started.
- `GET`/`PUT /api/notifications/preferences` (#445) — authenticated,
  user-scoped routes resolved from claims only. No role requirement: every
  authenticated caller manages their own channel and category toggles.
- `GET /api/wallet/transactions`, `GET /api/reputation/history/{user_id}` and
  `GET /api/notifications` (#447) — existing authenticated routes; they gain an
  additive opaque `cursor` query parameter. No route ownership, role or public
  allowlist change accompanies that, so the matrix above is unchanged for them.

## Route notes added with issue #334

- `POST /api/v1/studios/register`,
  `POST|GET /api/v1/studios/{studio_id}/keys`,
  `POST /api/v1/studios/{studio_id}/keys/{key_id}/rotate`,
  `POST /api/v1/studios/{studio_id}/keys/{key_id}/revoke`, and
  `GET /api/v1/studios/{studio_id}/audit` — operator-only (`admin` /
  `super_admin`), enforced both by the shared authorization policy and the
  handler's claims check. Registration requires `Idempotency-Key`; key
  material is returned only in registration, provisioning, and rotation
  responses and is never included in list, audit, or error payloads. Adapter
  request authentication is verified by `StudioKeyService::verify_key`, which
  enforces scope, revocation, absolute expiry, and rotation overlap windows.
