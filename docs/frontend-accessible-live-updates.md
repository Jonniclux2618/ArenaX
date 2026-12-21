# Accessible live updates with user-controlled announcement rate (#443)

Owner: frontend (live-region semantics are entirely client-side; backend
status APIs and WebSocket frames are unchanged).

## Contract

`frontend/src/lib/liveAnnouncements.ts` is the authoritative contract:

- Preference key: `arenax.live.announcements.v1` (`rate`:
  `essential` | `standard` | `detailed`, plus `updatedAt`), synced in-page
  via `arenax:live-announcements-changed` and across tabs via the `storage`
  event.
- Rates gate announcement kinds: `urgent` is announced at every rate;
  `standard` adds `status` transitions; `detailed` also voices `detail`
  messages. `shouldAnnounce(kind, rate)` is the single decision point.
- Batching windows: 1500ms / 750ms / 250ms (`announcementBatchWindowMs`).
  Noisy updates inside a window collapse into one announcement
  (`summarizeStatusUpdates`, capped at three distinct updates plus a count).
- Helpers: `coalesceAnnouncements`, `statusTransitionMessage`,
  `urgentStatusMessage`, `isUrgentStatus`, `staleDataMessage`.

## Live-region semantics

- `AccessibilityProvider` exposes `announcementRate`,
  `setAnnouncementRate(rate)`, and a rate-aware
  `announce(message, level?, kind?)`. Assertive (or `kind: "urgent"`)
  messages are voiced immediately; polite messages are rate-gated and queued,
  then flushed once per batching window. Existing `useAriaLive` callers keep
  working unchanged; urgent messages bypass every limit.
- `LiveStatusAnnouncer` (`frontend/src/components/common/`) renders one
  visually-hidden `role="status"` polite region and one `role="alert"`
  assertive region per core flow. It accepts `domain` (`match` |
  `tournament`), a polite status message, an assertive/urgent message,
  optional detail messages, and the #442 stale-freshness object used to
  voice stale-data disclosure exactly once per stale transition.

## Integration

- Match hub (`MatchHubPageClient`): status transitions announce politely;
  `disputed`/`cancelled` transitions announce assertively via
  `urgentStatusMessage`; the #442 stale notice is voiced once.
- Tournament pages (`TournamentHeader`): status transitions announce
  politely; cancelled tournaments announce assertively; stale status data is
  voiced once per stale transition.
- Profile Settings -> Live Announcements lets users pick the rate
  (`essential`, `standard`, `detailed`) with descriptions that state urgent
  changes are always announced.

## Rollout / recovery

Default rate is `standard` for everyone; no schema or API change is involved.
Switching the rate applies immediately (queued batches flush on the new
window) and persists per browser profile; clearing the stored preference
restores the default. Announcement text never includes secrets or personal
data — only status wording and timestamps.

## Verification

- `frontend/src/__tests__/live-announcements.test.ts` covers rate
  normalization and persistence, the rate/kind gating matrix (urgent always
  announced), batching-window ordering, coalescing, and summary capping.
- `frontend/src/__tests__/live-status-announcer.test.tsx` renders the
  announcer and asserts region semantics, batched flush timing, immediate
  urgent announcements at the `essential` rate, polite suppression at
  `essential`, and single-shot stale disclosure with re-arming after recovery.
