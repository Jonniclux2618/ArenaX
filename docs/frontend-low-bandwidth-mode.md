# Resilient low-bandwidth mode for core competitive flows (#442)

Owner: frontend (Rust backend owns the underlying status APIs; no API contract
changes are required by this feature).

## Contract

`frontend/src/lib/bandwidth.ts` is the authoritative contract:

- Preference key: `arenax.bandwidth.preference.v1` (`mode`:
  `standard` | `low` | `auto`, plus `updatedAt`). Cross-tab and in-page sync
  use the `arenax:bandwidth-preference-changed` event and the `storage`
  event, mirroring the timezone preference pattern.
- `auto` resolves from browser `Save-Data` and `connection.effectiveType`
  (`slow-2g`/`2g` -> low) and falls back to `standard` when unavailable.
- `useBandwidthPreference` (hook) exposes `{ preference, mode,
  isLowBandwidth, setBandwidthMode, clearPreference }` and toggles the
  `low-bandwidth` class on `<html>`.

## Bounded refresh behavior

- Core flows (`match_status`, `tournament_status`) poll at 5s/10s normally
  and at 2x in low mode, hard-capped at 30s/60s (`resolveRefreshIntervalMs`).
- Nonessential flows (`leaderboards`, `activity_feed`, `spectator_feed`,
  `media`) degrade by 4x in low mode, still hard-capped per kind.
- Live match sockets stay connected in low mode; the heartbeat cadence drops
  from 25s to a bounded 60s (`resolveHeartbeatIntervalMs`), and the match hub
  adds a bounded REST refresh (`useMatch(matchId, { refetchIntervalMs })`) so
  status keeps flowing even when the socket is unavailable.

## Security boundary

`shouldReduceRequest(path)` answers `false` for authentication, profile,
wallet, match report/dispute/evidence, tournament join/withdraw/report, and
idempotency paths. Low-bandwidth mode never defers, batches, or skips those
requests, so no security or integrity check is weakened.

## Stale-data disclosure

`describeDataFreshness(kind, lastUpdatedAt, mode)` returns an explicit
`{ isStale, secondsSinceUpdate, label }`. Thresholds: 20s/45s (standard) and
60s/120s (low) for match/tournament status. The match hub renders a visible
`role="status"` notice (`data-testid="match-stale-notice"`) and
`TournamentHeader` renders `data-testid="tournament-stale-notice"` whenever
data is stale; the accessible-live-updates announcer (#443) voices the same
disclosure once per stale transition.

## Asset reduction

`resolveImageDeliveryPolicy(mode)` caps nonessential image delivery in low
mode: candidate widths <= 640px, quality <= 55, and no remote LQIP fetch.
`ProgressiveImage` applies this policy (and exposes
`data-bandwidth="{mode}"`) while keeping layout reservation and lazy loading.

## Operator rollout / recovery

- Default behavior is unchanged (`auto` resolves to `standard` on capable
  connections); users opt into `low` from Profile Settings -> Bandwidth Mode,
  which also shows the effective mode.
- Recovery: switching back to Standard (or clearing the stored preference)
  immediately restores standard refresh and asset delivery; no server-side
  migration is involved.
- `frontend/env.example` documents optional deployment defaults
  (`NEXT_PUBLIC_DEFAULT_BANDWIDTH_MODE`).

## Verification

`frontend/src/__tests__/low-bandwidth-mode.test.ts` covers preference
round-trip and corruption handling, auto-mode resolution from network hints,
bounded interval math for core vs nonessential flows, the security-path
exclusion list, stale disclosure thresholds and labels, image delivery caps,
and the bounded heartbeat change.
