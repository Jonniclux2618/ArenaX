# Notification Preferences by Channel (issue #445)

ArenaX notification preferences live in one place: the Rust backend's
notification service. Every producer — in-app fan-out, push and email — reads
the same stored state, so what the user toggles is exactly what each channel
honours. The frontend preference center renders that state and writes to it;
it is not a second source of truth.

## Routes

| Route | Method | Caller | Purpose |
| --- | --- | --- | --- |
| `/api/notifications/preferences` | GET | Authenticated (self) | Read channel toggles and email category opt-outs |
| `/api/notifications/preferences` | PUT | Authenticated (self) | Flip exactly one channel or one email category |

Both routes are registered under the `/api` scope (`backend/src/http/notification_handler.rs`)
and listed in `docs/route-owner-map.json` as canonical Rust-backend routes.
Authorization is claims-derived only: handlers resolve the caller with
`req.user_id()` and never trust a request-supplied user id, so no user can read
or write another user's preference state.

## Data model

No schema change ships with this feature — both preference stores already
exist and are reused as-is:

- `user_notification_preferences(user_id PRIMARY KEY, in_app_enabled, push_enabled, email_enabled, updated_at)` — per-channel delivery toggles written by the PUT route and read by the fan-out task.
- `email_preferences(user_id, category, subscribed, updated_at)` — per-category email opt-outs, keyed off the `EmailCategory` contract from issue #905.

## GET response contract

```json
{
  "data": {
    "channels": [
      { "channel": "in_app", "enabled": true },
      { "channel": "push", "enabled": false },
      { "channel": "email", "enabled": true }
    ],
    "categories": [
      { "category": "tournament_registration", "subscribed": true, "optional": true },
      { "category": "account_security", "subscribed": true, "optional": false }
    ],
    "mandatoryCategories": ["account_security"],
    "mandatoryNotice": "Account-security notices are always delivered on every enabled channel and by email even when all optional categories are off; they cannot be disabled here."
  }
}
```

`mandatoryNotice` is part of the payload on purpose: every client renders the
same explanation of why the security row is locked, instead of each inventing
its own.

## PUT request contract

Exactly one target per request:

- `{ "channel": "in_app" | "push" | "email", "enabled": true|false }` — flips one delivery-channel toggle.
- `{ "category": "<optional email category>", "subscribed": true|false }` — flips one email category opt-out.

Outcomes:

- `200` with the full GET payload, so the persisted state is observable without a second round trip.
- `400` for an unknown channel (message lists `in_app, push, email`), an unknown category (message lists the accepted category names), a missing `enabled`/`subscribed` value, or a body targeting both a channel and a category at once.
- `401` when unauthenticated.

Repeats are safe: the channel toggle resolves the current row, applies the one
targeted change, and rewrites the row (`INSERT ... ON CONFLICT (user_id) DO
UPDATE`); the category toggle uses the same upsert shape as the existing email
preference route. Replaying a request therefore converges on the same state
rather than corrupting the other columns.

## Defaults and why

Absent preference state resolves through one pure function
(`channel_preferences_from_row`) shared by the GET, the PUT and the background
fan-out, so the three can never disagree:

- **in_app: enabled.** The in-app row is the canonical record of a notification; suppressing it would make delivery unauditable rather than quieter.
- **push: disabled.** Push requires an explicit opt-in, mirroring how device registration itself is an explicit grant.
- **email: enabled.** Email keeps its documented opt-out model — absence of a row means subscribed — so no backfill was needed for existing users.

## What each producer honours

- **In-app (fan-out)** — when `in_app_enabled` is off, the canonical row is still written (it is the audit record), but the fan-out records an explicit `skipped` delivery row for the `in_app` channel with reason `in_app disabled by user preference`, instead of a `sent` row. Preference state is therefore visible in the audit trail, not silently absent.
- **Push (fan-out)** — dispatched only while `push_enabled` is on; rate limits and retry behaviour are unchanged from issue #1107.
- **Email (fan-out + transactional)** — dispatched only while `email_enabled` is on, and the category-level opt-outs of `email_preferences` continue to gate transactional sends through `EmailService::is_subscribed`, including the per-email unsubscribe tokens from issue #905.
- **Account security (`account_security`)** — deliberately not optional. Security notices bypass optional preference state on every channel and by email, with their own hourly cap, exactly as shipped for issue #1107/#905. The preference center renders this row as locked with the shared `mandatoryNotice` explanation.

## Operator diagnostics and audit

- Every fan-out attempt lands in `notification_deliveries` with status `sent`, `retried`, `failed`, or `skipped`, keyed by `notification_id`, `user_id` and `channel`; the in-app preference suppression above is what produces `skipped` rows.
- Email outcomes (sent / skipped / failed, with dedupe keys) continue to be recorded in `email_deliveries`.
- None of these records contain credentials, tokens or message bodies' secrets — only ids, channels, statuses and short reason strings.

## Frontend integration

`frontend/src/components/notifications/NotificationPreferenceCenter.tsx` renders
channel toggles and category opt-outs from `GET`, issues one PUT per user
action, exposes an explicit retry affordance while a save is failing, and
announces state changes through the global aria-live announcer. The legacy
localStorage-only toggles in the notification context remain as an offline
fallback and are a follow-up to retire once the settings surface is migrated.

## Rollout and recovery

- Additive routes only; no existing route, payload or stored row changes shape. Offset/page clients are untouched.
- Roll back by reverting the route registration — preference rows persist harmlessly because the fan-out already tolerates their presence.
- Deprecation path for the client-side-only toggles: keep them working until the backend-backed preference center is the default in settings, then remove the localStorage keys in a follow-up issue.
