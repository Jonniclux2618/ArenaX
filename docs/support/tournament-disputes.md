# Tournament Dispute Playbook (v1)

Owner: Backend/Match + Support/Ops  
Affects: frontend, backend

## Symptoms

- Match result contested by one or both players
- Score mismatch between players
- "Disputed" status stuck with no resolution
- Player cannot submit evidence or dispute window expired unexpectedly

## Safe diagnostics

Collect (no secrets/PII beyond IDs):
- tournament ID, match ID, round, both player IDs
- timestamps (UTC): match start/end, score submissions, dispute opened
- reported scores from each side, evidence references (URLs/IDs) as provided
- dispute status and deadline (`canDisputeUntil`)
- request IDs for submit/dispute actions

Checks:
1. Load match detail and score reports; confirm both submissions and ordering.
2. Verify dispute window against server time (UTC) and match completion time.
3. Check audit/event trail for score submissions and dispute state transitions.
4. Confirm no duplicate/conflicting resolution already recorded (idempotency).
5. If bracket advancement is affected, confirm downstream match state before action.

## Mitigations (allowed)

- Ask both parties for evidence through the official channel; attach refs to ticket.
- If within window and missing submission, instruct player to re-submit via UI.
- For clear, evidenced cases, authorized moderator resolves dispute via admin tool (audited).
- If resolution requires bracket correction, follow bracket admin runbook (audited, idempotent).

## Do not do

- Do not edit scores directly in DB.
- Do not resolve without evidence when rules require it.
- Do not share the other party's private contact/payment data.

## Escalation

- Escalate S2 if dispute blocks tournament progression or affects payouts.
- Escalate S1 if mass disputes indicate scoring/system failure.
- Handoff to: match/tournament owner; include match/tournament IDs, timeline, submissions, and audit log refs.

## User-facing response template

"We've placed match [ID] under review. We can see the submitted scores and timestamps (UTC) and will review the evidence attached to ticket [ID]. No action is needed unless we request more evidence. You'll be notified when a decision is recorded."
