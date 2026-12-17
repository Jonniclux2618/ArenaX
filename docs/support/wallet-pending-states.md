# Wallet Pending States Playbook (v1)

Owner: Backend/Payments + Support  
Affects: frontend, backend

## Symptoms

- Deposit/withdrawal/payout shows "pending" for long time
- Balance not updated after on-chain confirmation
- Transaction marked failed but user sees debit/credit ambiguity
- Duplicate pending entries for same action

## Safe diagnostics

Collect (no secrets):
- user ID, wallet public address (public), transaction reference/ID, chain/network
- timestamps (UTC): initiated, last status change
- amount, currency/asset, transaction type (deposit/withdrawal/payout/refund)
- status from UI and from backend record
- on-chain tx hash if user provided (public data)

Checks:
1. Look up internal transaction record by ID; note status, idempotency key, last error code.
2. Verify on-chain status/confirmations using tx hash (read-only explorer/RPC).
3. Compare internal status to chain status (confirmed/finalized/failed/not found).
4. Check for duplicate records with same idempotency key/user/action window.
5. Confirm no hold/fraud/compliance flag blocking release (status only, no sensitive details).

## Mitigations (allowed)

- If chain confirmed but internal pending: trigger safe re-sync/reconciliation job per runbook (idempotent, audited).
- If chain not found/failed: explain failure and instruct user to retry from UI; never resubmit server-side blindly.
- If duplicate pending UI symptom: refresh/read-only reconcile; do not credit/debit twice.
- For stuck withdrawal under review: follow payments ops approval flow.

## Do not do

- Do not ask for seed phrases, private keys, or wallet passwords.
- Do not manually credit/debit balances outside audited reconciliation tooling.
- Do not post full wallet history in tickets.

## Escalation

- Escalate S1 for potential loss of funds, double-credit, or widespread pending backlog.
- Escalate S2 for single-user funds delayed beyond SLA or reconciliation failure.
- Handoff to: payments/backend on-call; include tx ID, user ID, chain hash, statuses, timestamps (UTC), and reconciliation attempt result.

## User-facing response template

"We're checking your transaction [ID]. Current status: [pending/failed]. We verified the public transaction reference you provided and our internal record (no private keys or secrets were requested). Next step: [wait for confirmations / retry / under review]. We'll update you via ticket [ID] once the status changes."
