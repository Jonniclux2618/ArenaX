# Frontend Timezone Display & Draft Recovery (v1)

Owner: Frontend

## Timezone-aware event display (#448)

- Canonical instants are stored/transmitted as ISO timestamps (UTC).
- Display resolution precedence: explicit event timezone (when provided by event payload) > user profile timezone preference > browser timezone > UTC fallback.
- User preference is stored locally (`arenax.timezone.preference.v1`) and can be set in Profile Settings (`browser` or `profile` IANA timezone).
- All rendered event times use `EventTime` / `formatEventInstant` and include an explicit timezone label to avoid DST ambiguity.
- Invalid/missing timezones fall back to UTC (or browser) and never crash rendering.
- DST behavior is covered by `frontend/src/__tests__/timezone-display.test.ts`.

## Recoverable form drafts (#450)

- Drafts are stored locally only (`localStorage`), namespaced by user scope + form key + resource ID.
- Draft envelope includes `baseVersion`, `savedAt`, `expiresAt`, and checksum; default TTL is 24h.
- Expired/corrupt drafts are discarded on read. No draft is auto-submitted.
- Sensitive fields must not be persisted; callers pass redacted data.
- On restore, the UI surfaces conflicts when server version changed since the draft (`server_newer`) and requires an explicit user choice (restore draft / keep server / discard).
- Covered by `frontend/src/__tests__/form-draft.test.ts`.

## Color-independent status communication (#449)

- Match/tournament/payment/dispute status badges include text + icon/shape (not color alone) and `data-status`/`aria-label`.
- Status palette styles keep contrast in light/dark themes; visual states are covered by existing visual/a11y test suites and component-level status markers.

## Operator/support diagnostics

- Timezone rendering source is exposed on rendered `<time>` elements via `data-timezone` and `data-timezone-source`.
- Draft conflicts are surfaced in-UI with explicit resolution choices; no silent overwrite.
- Support playbooks: `docs/support/`.
