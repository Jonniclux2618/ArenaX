# Club operations

## Onboarding and publishing

Club creation assigns the creator the owner role and starts the club as a draft.
The profile and rules checklist items are recommendations; reviewing safety
settings is required to publish. New clubs default to invite-only membership
with approval required. Redeemed club invitations remain pending until an
owner or admin approves the membership. Owners and admins can update onboarding until
publication; members see the checklist but cannot change it.

The TypeScript server owns the club API. Authenticated endpoints are rooted
under `/api/v1/clubs`: `POST /` creates a draft, `GET /mine` lists the caller's
clubs, `GET` and `PATCH /:clubId/onboarding` read and update onboarding, and
`POST /:clubId/publish` publishes an eligible club. Managers can review
`GET /:clubId/memberships/pending` with
`POST /:clubId/memberships/:userId/review`.

## Invitation links

Club and tournament invitation links are random, 256-bit bearer tokens.
Only a SHA-256 token hash is stored. The raw token is returned only when the
link is created. Links default to 7 days and 10 new uses; creators may choose
an expiry from 1 to 720 hours and a limit from 1 to 1,000 uses. Revocation,
expiry, and use-limit checks are atomic with redemption. A user can redeem a
given link only once; retries return the same destination without consuming
another use. Invitation previews include only the public club or event name
and identifier, never membership, email, or private profile data.

Invitation endpoints are rooted under `/api/v1/invitations`. Authenticated
managers or event organizers use `POST /` to create a link and
`DELETE /:id` to revoke it. `POST /preview` accepts `{ "token": "..." }`
without authentication and returns only the target's public name and
identifier. Authenticated `POST /accept` redeems the token. The raw token must
be kept out of query strings, logs, analytics, and support tickets; the web
flow carries it in the URL fragment and submits it in the JSON body.

## Competitive participation reports

Reports are available to active club owners and admins and include only
finalized matches with an end timestamp. Results are club-level counts, not
player-level rows. The report is suppressed unless at least five distinct
active club members participated in the selected period. Supported periods
are 7, 30, and 90 days. The authenticated endpoint is
`GET /api/v1/clubs/:clubId/reports/participation?days=30`.

## Ownership succession

A recovery request is accepted only when the owner has not performed a club
management action for 90 days, or the owner account is deleted. Every request
has a seven-day cooling period and sends in-app notifications to the owner
and active members. A single uncontested request needs one independent active
member approval; when more than one request is pending, each request is
marked contested and needs two distinct active member approvals. Requesters
and the current owner cannot review. Activity by the owner after a request
cancels the transfer. Transfers, reviews, invitations, and onboarding changes
append audit events; audit rows are not updated or deleted by the feature.
Recovery endpoints are rooted under `/api/v1/clubs/:clubId/recovery-requests`:
members can create requests and view the club's recovery history; active
members other than the requester and current owner can review a pending
request, and eligible reviewers can complete a transfer after the cooling
period.

## Data lifecycle

Invitation hashes and redemption records are retained while their invitation
record exists; invitation records include their expiry and revocation time for
auditability, and deleting an invitation cascades to its redemption records.
User deletion cascades that user's memberships, created invitations,
redemptions, recovery requests, and reviews. Deleting a club owner sets the
owner reference to null so active members can use the recovery process. Club
content and recovery reasons remain while the club and their records exist;
recovery reasons should not include sensitive personal information. Deleting a
club cascades its memberships, recovery evidence, invitations, and audit events.
While a club exists, audit events are append-only and their actor reference is
cleared if that account is deleted. Audit details contain transition metadata
only; invitation tokens, email addresses, and member match identities are
never added to audit details or report responses.
