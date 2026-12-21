# Clubs

The TypeScript server owns community clubs, membership applications, and per-club
permissions. The additive Prisma migration creates these tables without changing
tournament team rosters or existing API responses.

## Lifecycle and access

Clubs are created in `PENDING_REVIEW`. Platform administrators and moderators
may approve them to `ACTIVE`, archive a rejected submission, suspend active
clubs, restore suspended clubs, or archive active/suspended clubs. The owner may
archive their own club. Archived clubs cannot be reopened; create a new club if
one is needed.

| Club role | Read applications | Decide applications | Manage member roles |
|---|---:|---:|---:|
| Owner | Yes | Yes | Yes; may appoint admins |
| Admin | Yes | Yes | Yes; cannot manage other admins or appoint admins |
| Moderator | Yes | Yes | No |
| Member | No | No | No |

Ownership transfer is limited to the current owner and an active member. It
updates the club owner and both membership roles in one transaction. Membership
roles do not grant platform-wide permissions.

## API

- `GET /api/v1/clubs` lists active public clubs. Supports `search`, `gameId`,
  `recruitingOnly=true`, `rating`, and `limit` (1–50). Rating filters use the
  optional club rating range; they are discovery filters, not an authoritative
  rating verification for applications.
- `GET /api/v1/clubs/review-queue` returns pending submissions to platform
  administrators and moderators, ordered by submission time.
- `GET /api/v1/clubs/:slug` returns a privacy-safe public preview. It includes
  an owner username and active member count, but never returns an email or a
  member directory.
- `GET /api/v1/clubs/:clubId/membership/me` returns the caller's membership
  state, or `NONE`; it is safe for anonymous discovery requests.
- `POST /api/v1/clubs` creates a club. An optional `Idempotency-Key` of 8–128
  characters is scoped to the owner; only a hash of the key and request body
  are stored, and a retry with a different body returns `409`.
- `POST /api/v1/clubs/:clubId/applications` applies to a recruiting public club.
  The unique club/user membership and pending-state replay make duplicate
  submissions safe.
- `DELETE /api/v1/clubs/:clubId/applications/me` withdraws the caller's pending
  application.
- `DELETE /api/v1/clubs/:clubId/members/me` lets an active member leave.
  Owners must transfer ownership first.
- `GET /api/v1/clubs/:clubId/applications` is limited to club owners, admins,
  and moderators; only basic applicant profile fields are returned.
- `PATCH /api/v1/clubs/:clubId/applications/:applicationId` accepts
  `{ "decision": "approve" | "reject" }` from those same club roles. Competing
  decisions and capacity conflicts return `409`.
- `PATCH /api/v1/clubs/:clubId/members/:memberId/role` assigns an allowed
  non-owner role with least-privilege checks.
- `PATCH /api/v1/clubs/:clubId/lifecycle` accepts a permitted lifecycle
  transition. Platform moderators may review/moderate; owners may archive.
- `POST /api/v1/clubs/:clubId/transfer` accepts `{ "newOwnerId": "..." }`.

Privileged changes and application state transitions write `ClubAuditEvent`
records in the same transaction as the state change, with actor/target IDs,
request correlation ID, and minimal action metadata. Structured logs contain
the action and identifiers only, never application content, email addresses, or
credentials. Audit records are retained for the club's lifetime and cascade
when the club is deleted; user deletion removes memberships and sets audit
actor and target-user references to null. Deleting a club owner cascades the club and its
associated records, consistent with account deletion.

## Rollout and recovery

Deploy the additive migration before the server version that uses it. Existing
clients are unaffected; clients that do not send an idempotency key retain
normal create behavior. On rollback, first deploy the prior server version,
then drop the club tables and enum types only if no club data needs to be
retained. Do not remove the migration from an environment with live club data.
