# Tournament circuit calculations

`calculateCircuitStandings` is the deterministic projection for circuit result
histories. Events have a stable `eventId` and non-negative sequence. A result
contributes its points to its player; a correction replaces the points for an
earlier result; a withdrawal removes that result from the total.

Exact redelivery of an event ID is ignored. Reusing an ID with different
content, adjusting a missing or not-yet-recorded result, invalid points, or an
unsafe integer total is rejected rather than silently producing standings.
Events are replayed by sequence and then ID, so delivery order does not affect
the result. Players with equal totals share a competition rank, and the next
rank skips the tied positions. Player IDs provide a stable display order only;
they do not break qualification ties.

The generated-history tests exercise corrections, withdrawals, ties, and
duplicate delivery using fixed property-test seeds managed by fast-check's
runner. The projection is pure and can be verified without a database or
external tournament service.
