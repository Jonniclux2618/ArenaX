# Security

## Reporting a vulnerability

If you believe you have found a security vulnerability, please report it privately to the maintainers rather than opening a public issue. Include a description of the issue, steps to reproduce, and any relevant context. We will acknowledge receipt and keep you informed of remediation progress.

Do not disclose the vulnerability publicly until a fix has been released and coordinated disclosure has been agreed.

## Security notifications

Security-relevant account events — new device sign-in, credential changes, and payout destination changes — trigger a notification to the account owner. These notifications are designed to be tamper-resistant and actionable:

- **Minimal content.** Notifications contain only what is needed to recognize the event. They never include full email addresses, wallet addresses, IP addresses, or transaction data. Sensitive identifiers are masked (for example, `a***@example.com` or a truncated wallet address) so that a leaked or forwarded notification preview does not expose account details.
- **Safe account activity link.** Each notification links to the account activity page using a relative, first-party path. Links are never built from user-supplied or event-supplied URLs, so a crafted event cannot redirect the recipient to an attacker-controlled destination.
- **Explicit recovery actions.** Every security notification offers a supported report/lock action so the recipient can immediately report the activity or lock the account if they do not recognize it.
- **Idempotent delivery.** Delivery is keyed by the security event so retries and duplicate events do not produce duplicate notifications or duplicate side effects. A retried delivery is a no-op once the event has been delivered.
- **Preferences.** Disabling marketing notifications does not suppress required security notifications. Security notifications are not subject to marketing opt-outs, and marketing preferences are never used to bypass security delivery rules.

## Handling a suspected compromise

If you receive a security notification you do not recognize:

1. Use the report/lock action in the notification to lock the account immediately.
2. Rotate your credentials and review active sessions and connected devices.
3. Review payout destinations and revert any changes you did not make.
4. Contact the maintainers through the private reporting channel above.

## Account recovery

Account recovery challenges are time-bounded and rate-limited. A challenge
cannot be replayed after it expires or exhausts its attempts. Successful
high-risk recovery starts a 24-hour cooling period before another recovery
challenge can be completed, and existing refresh-token and password-reset
credentials are invalidated in the same database transaction.

Recovery outcomes are recorded in the account audit trail without exposing
verification codes or other secret values. Existing email/session channels
must receive an explicit notification of a recovery event. Users who did not
authorize a recovery may appeal through the maintainer private reporting
channel and should leave the cooling period in place until the case is
reviewed.

## Club activity summaries

Club activity summaries are owned by the backend activity service and are
generated from the same privacy rules that govern direct club views. Privacy
filtering is applied **before** aggregation, never after:

- Blocked and muted relationships, consent settings, and club/event visibility
  are evaluated per viewer at the service boundary. Aggregates are computed
  only over the records that survive those filters.
- Hidden members and private events must never be inferable from aggregate
  endpoints. Counts, totals, and derived metrics are computed from the filtered
  set so that a viewer cannot detect the existence of a hidden member or a
  private event by comparing totals.
- Aggregate responses are viewer-scoped and must not be cached or shared across
  viewers. A request from an unauthorized or non-member viewer returns an
  explicit authorization outcome rather than an empty or partial summary.
- Repeated requests are safe and idempotent; stale or out-of-range cursors
  return an explicit, actionable error instead of silently returning partial
  data.

Operator diagnostics expose aggregate generation failures, filter-rule
mismatches, and authorization denials without logging member identities or
private-event details. Rollout is gated behind the activity-summary feature
flag; disabling the flag falls back to the previous club view without data
migration. Recovery: if a summary is suspected of leaking data, disable the
flag, invalidate viewer-scoped caches, and audit the affected generation jobs.

## Club announcements and acknowledgements

Club announcements are owned by the backend club service and gated by club
role. Delivery status is tracked per recipient, but **acknowledgements are
opt-in and read receipts are off by default**:

- Announcement authors and club moderators can see delivery status; they
  cannot see acknowledgement state unless the announcement explicitly enables
  acknowledgements and the recipient has opted in.
- Acknowledgement preferences are per user and accessible; opting out never
  blocks delivery of required club notices.
- Expired announcements are no longer delivered or actionable, and late
  acknowledgement attempts return an explicit stale/expired outcome.
- Announcement creation and acknowledgement writes are idempotent on their
  request keys so retries do not duplicate delivery or acknowledgement state.

Operator diagnostics report delivery failures and expired-announcement
cleanup without logging announcement bodies or recipient lists. Rollout is
additive: existing announcements default to acknowledgements disabled, and
disabling the feature flag stops new acknowledgement collection while
preserving recorded state.

## Club membership appeals

Membership denials and appeals are recorded as separate states owned by the
backend membership service. Appeal evidence access is limited to reviewers
assigned to the appeal, and the original decision-maker cannot be the sole
reviewer of an appeal against their own decision:

- Only assigned reviewers can read appeal evidence; other moderators and the
  appellant receive an explicit authorization outcome.
- An appeal requires a reviewer other than the original decision-maker. If no
  eligible reviewer exists, the appeal remains pending with an explicit
  operator-visible diagnostic rather than being auto-resolved.
- Appeal state transitions are idempotent and reject stale transitions with an
  explicit conflict outcome.

Operator diagnostics expose pending appeals without eligible reviewers and
failed transition attempts without logging evidence contents. Rollout is
additive: existing denials remain valid, and appeals are enabled per club via
the feature flag. Recovery: if reviewer assignment is compromised, reassign
the appeal to an eligible reviewer and record the reassignment in the audit
trail.

## Contributor guidance

When adding or changing code that emits security notifications:

- Redact sensitive fields at the owning service boundary before the notification is composed, not in the transport layer.
- Key delivery on the security event identifier so retries remain idempotent.
- Keep the account activity link relative and first-party.
- Add focused automated coverage for authorization, failure handling, duplicate events, disabled marketing preferences, and localization.
