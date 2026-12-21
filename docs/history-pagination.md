# Large-History Pagination (issue #447)

Long-running history surfaces — wallet transactions, reputation event feeds
and notification lists — page with stable, resumable cursors instead of
unbounded or offset-only loading.

## Contract

Three endpoints share one contract (see `backend/src/models/pagination.rs`):

| Endpoint | Legacy style | Cursor style |
| --- | --- | --- |
| `GET /api/wallet/transactions` | `?page=`/`?offset=` + `?limit=` | `?cursor=<opaque>&limit=` |
| `GET /api/reputation/history/{user_id}` | `?page=`/`?offset=` + `?limit=` | `?cursor=<opaque>&limit=` |
| `GET /api/notifications` | `?page=`/`?offset=` + `?limit=` | `?cursor=<opaque>&limit=` |

- `limit` keeps the shared clamp of default 20, maximum 100 in both styles.
- Cursor-mode responses add a single field: `nextCursor`, an opaque string
  present only while more rows may exist. Its absence means "end of listing";
  clients must never synthesize a cursor themselves.
- Page/offset responses are unchanged byte-for-byte — the `nextCursor` field
  is omitted, not nulled — so existing clients need no migration. There is no
  sunset date for the page/offset style; it remains supported for bounded
  admin listings.

## Cursor format and stability

A cursor encodes the `(created_at, id)` keyset boundary of the last row the
client has already seen, versioned as `v1:<created_at_micros>.<row id>`.
Servers page with the predicate:

```sql
WHERE user_id = $1
  AND (created_at < $boundary_ts
       OR (created_at = $boundary_ts AND id < $boundary_id))
ORDER BY created_at DESC, id DESC
LIMIT $limit + 1
```

Consequences, each pinned by tests:

- **Newly inserted rows** land above the boundary and are simply not in the
  current window — they never reappear as duplicates of an already-delivered
  row.
- **Deleted rows** elsewhere in the feed never shift the window: the boundary
  is a row identity, not an arithmetic offset.
- **End of list** is signalled by the server fetching `limit + 1` rows and
  withholding the extra one, so `nextCursor` is emitted only when a further
  page demonstrably exists.
- **Tampered cursors** (unknown version, non-integer timestamp, invalid row
  id, missing segment) fail parsing with a field-level message and surface as
  `400` with that message — a resumed view never silently rewinds to the top
  and re-delivers rows.

## Frontend behaviour

- `frontend/src/hooks/useCursorHistory.ts` accumulates cursor pages, de-duplicates
  rows by id (defensive against any provider that re-delivers boundary rows),
  keeps `hasMore` from `nextCursor`, and exposes an explicit retry action plus
  `loading`/`loadMore` for UIs.
- The wallet dashboard and reputation page render retry affordances while a
  page load fails, and re-issue the same cursor on retry — a failed page never
  advances the boundary, so retries cannot skip rows.
- Filters are carried in the URL (match-history surfaces) or in query
  parameters (wallet/reputation), so navigating away and back restores the
  same filtered view rather than resetting it.

## Telemetry

Cursor-mode UIs report per-batch latency through the existing batch-load hooks
(`onBatchLoad`), and the API layer records request failures through the shared
API client error path. No user content is logged.

## Rollout and recovery

- Additive query parameter and response field on existing authenticated,
  user-scoped routes; no schema migration and no stored-row change.
- Roll back by reverting the handlers to offset-only — cursors are pure request
  state, so nothing persisted needs cleanup.
