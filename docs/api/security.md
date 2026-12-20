# Security Best Practices

## Authentication

- **Never** log or expose JWT tokens in error messages, logs, or analytics.
- Access tokens have a 15-minute TTL -- keep them short-lived.
- Refresh tokens are rotated on every use. If a refresh token is replayed after rotation, the session is invalidated (token reuse detection).
- Call `POST /api/auth/revoke-sessions` immediately if you suspect a token leak.

## Token Storage (Client-Side)

| Storage | Recommendation |
-------------------|
| Memory (JS variable) | 💥 Best for access tokens in SPAs |
| `HttpOnly` cookie | 💥 Best for refresh tokens in web apps |
| `localStorage` | ⚅ Vulnerable to XSS -- avoid for tokens |
| `sessionStorage` | ㊀ Cleared on tab close -- poor UX |

## Transport Security

- All API traffic must use HTTPS/TLS 1.2+.
- WebSocket connections must use WWS (not WS).
- The server enforces CORS -- only approved origins can make cross-origin requests.

## Input Validation

- Stellar public keys are validated to exactly 56 characters.
- Usernames: 3-50 characters.
- Tournament names: 3-255 characters.
- All UUIDs are validated server-side before database queries.

## Rate Limiting

The API enforces a fixed-window rate limit per client IP (`X-Forwarded-For`.     Every response includes the following headers:

| Header | Description |
--------------------------------------------------------------------------|
| `RateLimit-Limit`  | Maximum number of requests allowed during the current window. |
| `RateLimit-Remaining` | Number of requests left in the current window. |
| `RateLimit-Reset`  | Unix timestamp (seconds) when the current window resets. |
| `Retry-After`  | Only on `429 Too Many Requests`; number of seconds to wait before retrying. |

When the limit is exceeded, the API returns `429` with a `Retry-After` header. Clients MUST respect this header and implement exponential backoff:

1. Wait at least `Retry-After` seconds before resending.
2. Increase the wait for subsequent retries (e.g., multiply the previous wait by a factor of 2).
3. Add jitter to avoid synchronized reconnection (e.g., `rand(0, 100ms)`).
4. Never retry more than a maximum number of times (e.g., 5) before surfacing the error to the user.

Example exponential backoff calculation:

```
retry_after = 1s
for attempt in 0.5.5:
    if got 429:
        wait = retry_after * 2^attempt + jitter
        sleep(wait)
    else:
        break
```

## Idempotency Keys

- Keys are scoped per user -- a key from user A cannot collide with user B's key.
- Replaying a key with a different payload returns `409` -- this prevents accidental double-submissions.

## Admin Endpoints

Admin-only endpoints (`/api/auth/analytics`, `/api/reputation/bad-actors`) check for the `admin` role in JWT claims. Requests from non-admin users receive `403 Forbidden`.

## Club Endpoints

Club data is owned by the club service. Every club route resolves the caller's
membership and role at the service boundary; the frontend never decides access.
All mutating club routes require an `Idempotency-Key` scoped to the caller (see
[Idempotency Keys](#idempotency-keys)). Replaying a key with a different payload
returns `409 Conflict`; replaying the same payload returns the original response.

### Event management and RSVP

- Creating, updating, cancelling, or publishing a club event requires a club
  `owner` or `organizer` role. Other members receive `403 Forbidden`; non-members
  receive `404 Not Found` so club existence is not disclosed.
- Events store an explicit IANA timezone (e.g. `Europe/Berlin`) plus UTC start/end
  instants. Ambiguous or nonexistent local times are rejected with
  `422 Unprocessable Entity` and an explicit `timezone_error` code rather than
  being silently shifted.
- RSVP states are `going`, `maybe`, `declined`, and `waitlisted`. RSVP requires
  active membership. RSVPing to a past or cancelled event returns `409 Conflict`
  with `event_closed`.
- Capacity is enforced atomically. When an event is full, a `going` RSVP is
  rejected with `409 Conflict` and `capacity_full`; callers may retry with
  `waitlisted`. Waitlist promotion is idempotent and never exceeds capacity.
- Overlapping events for the same member produce a non-blocking warning
  (`overlap_warning` in the response body). Existing RSVPs and reservations are
  never modified or cancelled automatically.
- Event visibility (`club_only`, `members`, `public`) is enforced on read; private
  events return `404 Not Found` to callers who cannot see them.

### Announcements

- Publishing, editing, or expiring an announcement requires a club `owner`,
  `organizer`, or `moderator` role; others receive `403 Forbidden`.
- Announcements carry an optional expiry. Expired announcements are excluded from
  member feeds and return `410 Gone` on direct fetch.
- Acknowledgement tracking is opt-in per announcement and per member. Read
  receipts are **off by default**; a member's acknowledgement is visible only to
  club staff and to that member. Members may disable acknowledgement prompts in
  their notification preferences, and disabling them never blocks delivery.

### Membership appeals

- Denials and appeals are separate records with their own lifecycle
  (`denied` -> `appeal_submitted` -> `appeal_under_review` -> `appeal_upheld` |
  `appeal_granted`). Submitting an appeal requires the denied applicant's own
  authenticated session; anyone else receives `403 Forbidden`.
- Appeal evidence is visible only to the applicant and to reviewers assigned to
  that appeal. Reviewers cannot list or read appeals they are not assigned to.
- The original decision-maker cannot be the sole reviewer of an appeal. An
  attempt to review one's own decision returns `403 Forbidden` with
  `reviewer_independence_violation`; a second, independent reviewer is required.
- A stale appeal (already decided, withdrawn, or expired) returns `409 Conflict`
  with `appeal_stale`. Concurrent reviews are serialized; only one decision is
  persisted and the loser receives `409 Conflict`.

### Activity summaries

- Club activity summary endpoints aggregate counts and recent activity only.
- Summaries respect block, mute, consent, and visibility settings: blocked or
  muted members, members who have not consented to activity sharing, and
  private-event participants are excluded from all aggregates, including totals
  and percentages.
- Aggregates are computed after filtering, never filtered after aggregation, so
  hidden members and private events cannot be inferred from counts or deltas.
- Summary endpoints require authentication and club membership; non-members
  receive `404 Not Found`. Responses never include member identifiers, display
  names, or event titles for entries the caller cannot see.
- Audit records for club transitions (event publish/cancel, announcement publish,
  appeal decision) contain actor, club, target id, and outcome only -- never
  tokens, appeal evidence bodies, or member contact details.
=======

## Account recovery

- While signed in, create ten one-use recovery codes with `POST
  /api/auth/recovery/codes`. Password-backed accounts must re-enter the current
  password; OAuth-only accounts must have a valid signed-in session. Store the
  returned codes offline. Only hashes are persisted, and issuing a new set
  invalidates the unused codes from the previous set.
- `POST /api/auth/recovery/start` accepts a recovery code and creates or reuses
  a case, and consumes that code for any new case. The same proof is bound to
  that case for completion or appeal. Recovery is independent of email, device,
  and OAuth access.
  The existing account email receives a mandatory security notice; delivery
  failures are recorded and returned explicitly.
- Password recovery cannot complete until 24 hours after the request and the
  case expires after 72 hours. `POST /api/auth/recovery/complete` updates the
  password and audit record in one database transaction,
  and revokes existing sessions before commit. If the database transaction
  fails after session revocation, sessions remain revoked (fail closed).
- A user with the recovery proof can appeal at
  `POST /api/auth/recovery/appeal`; an administrator reviews appeals at
  `POST /api/auth/recovery/appeal/review`. Users who no longer have a recovery
  code can contact `security@arenax.gg` with the case reference for human
  review. Never send recovery codes or passwords to support.

## Stellar / Blockchain

- Private keys (`STELLAR_ADMIN_SECRET`) are loaded from environment variables -- never hardcoded.
- Smart contract addresses are configured per environment.
- All on-chain operations are logged with transaction hashes for auditability.
- The reconciliation endpoint (`Post /api/matches/{id}/reconcile`) can detect and resolve off-chain/on-chain divergence.

## Reporting Vulnerabilities

Contact `security@arenax.gg` with a description of the issue. Do not disclose publicly until a fix is deployed.