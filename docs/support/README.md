# Product Support Playbooks (v1)

Version: 1.0  
Owner: ArenaX Support + Operations  
Last reviewed: 2026-03-17

These playbooks cover common user journeys with safe diagnostics and escalation paths. They are written for support agents, on-call operators, and developers handling user reports.

## Safety and privacy rules (apply to every playbook)

- Never ask for or log secrets: passwords, OTP codes, private keys, wallet seed phrases, session cookies, API keys, or full auth tokens.
- Do not paste raw PII into tickets. Use user ID, match ID, tournament ID, tx reference, and timestamps.
- Prefer read-only diagnostics first. Any state-changing action must follow the owning service's runbook and be auditable.
- Record: reporter, affected user ID, symptom, timeline (UTC), IDs, diagnostics performed, action taken, and outcome.
- If money movement, account takeover, or data exposure is suspected, escalate immediately (see Escalation Matrix).

## How to use

1. Identify the symptom.
2. Confirm scope/impact (single user vs systemic).
3. Collect the safe diagnostics listed for the symptom.
4. Apply the allowed mitigation.
5. Escalate when criteria are met.
6. Close with user-facing outcome and internal audit note.

## Playbooks

- [Login Recovery](./login-recovery.md)
- [Tournament Disputes](./tournament-disputes.md)
- [Wallet Pending States](./wallet-pending-states.md)
- [Game Integration Issues](./game-integration-issues.md)

## Escalation Matrix

| Severity | When | First response | Escalate to |
|---|---|---|---|
| S1 | Auth outage, mass login failures, wallet funds at risk, data exposure | Acknowledge within 15 min, start incident channel, freeze risky actions | On-call backend + security + product owner |
| S2 | Multiple users blocked (login/dispute/wallet/payout) but workaround exists | Acknowledge within 30 min, capture IDs/log refs | Owning service team + support lead |
| S3 | Single-user issue, no funds/security risk | Acknowledge within 4 business hours | Owning service team via ticket |
| S4 | How-to/question/documentation gap | Respond with playbook guidance | Docs owner for backlog |

## Audit evidence

For operationally significant actions (account recovery override, dispute resolution, payout/manual review, integration credential rotation), record:

- actor (agent/operator ID)
- timestamp (UTC)
- target entity IDs
- reason/category
- action taken
- before/after status (no secrets/PII)
- ticket/incident link

This evidence must be stored in the existing admin/audit log channel for the owning service.
