# Game Integration Issues Playbook (v1)

Owner: Integrations/Backend + Support  
Affects: backend, frontend

## Symptoms

- Game results not syncing to ArenaX
- Player cannot link/connect game account
- Webhook/signature validation failures
- Match created but missing stats/result payload
- Duplicate or missing game events

## Safe diagnostics

Collect (no secrets):
- user ID, game/provider, external match/event ID, ArenaX match/tournament ID
- timestamps (UTC), environment (prod/stage), client version
- request/correlation IDs, webhook delivery ID, HTTP status codes
- error code/message returned (redacted)

Checks:
1. Confirm integration health (provider status, our webhook receiver, queue lag).
2. Look up delivery by webhook/event ID: received, signature-valid (yes/no), processed, retry count.
3. Validate payload schema version and required fields (no secret fields).
4. Check idempotency/dedupe key to detect duplicate or dropped event.
5. For account linking: confirm OAuth state/redirect outcome and token exchange status by request ID only.

## Mitigations (allowed)

- Retry failed webhook delivery through approved replay tool (idempotent).
- Ask user to re-link account via official flow if link is invalid/expired.
- Re-run safe backfill/reconcile job for a specific match/event ID (audited).
- Disable a misbehaving integration feature flag per runbook if causing systemic errors.

## Do not do

- Do not request or store provider passwords, API secrets, or private tokens.
- Do not disable signature verification.
- Do not manually fabricate match results.

## Escalation

- Escalate S2 for repeated failures for one integration or blocked tournament reporting.
- Escalate S1 for widespread ingestion failure, signature bypass, or corrupted results at scale.
- Handoff to: integrations owner; include provider, event IDs, delivery IDs, request IDs, timestamps (UTC), and error codes.

## User-facing response template

"We're investigating the game sync issue for match/event [ID]. We checked delivery and processing status (no passwords or private keys were requested). Next step: [retry sync / re-link account / awaiting provider]. Ticket [ID] tracks this case."
