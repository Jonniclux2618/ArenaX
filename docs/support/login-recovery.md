# Login Recovery Playbook (v1)

Owner: Backend/Auth + Support  
Affects: frontend, backend

## Symptoms

- "Invalid credentials" for a known account
- OTP/email code not received or expired
- Session expired / repeated logouts
- Account locked or rate-limited
- OAuth callback fails or returns to login

## Safe diagnostics

Collect (no secrets):
- user ID or account email hash/handle (per policy), approximate signup date
- timestamp (UTC), locale/timezone, IP region (coarse), device/browser
- request ID / correlation ID from error response (`x-request-id`)
- auth endpoint + status code (e.g. `/api/auth/login` 401/429/423)
- whether cookies are present (`auth_token`/refresh cookie presence only, never values)

Checks:
1. Confirm service health and auth error rate dashboard.
2. Verify account exists and status (active/locked/unverified) via admin read-only view.
3. Check rate-limit/lockout counters and last successful login timestamp.
4. For OTP/email: confirm delivery provider status and message event (sent/bounced/deferred) by message ID.
5. For session expiry: confirm token expiry/refresh failures in logs by request ID (no token content).

## Mitigations (allowed)

- Guide user to password reset / re-send verification through official flow.
- Ask user to retry after lockout window; clear local site data only on user device (no server-side secret handling).
- If lockout is confirmed erroneous, perform documented admin unlock with audit note.
- For stuck OAuth link: advise disconnect/reconnect flow; do not manually inject tokens.

## Do not do

- Do not ask for passwords, OTPs, recovery codes, or session cookies.
- Do not bypass MFA/verification without approved security procedure.
- Do not edit auth records manually in DB outside runbook.

## Escalation

- Escalate S2 if >5 users affected in 15 min or login success rate drops materially.
- Escalate S1 if widespread outage, takeover indicators, or auth bypass suspected.
- Handoff to: backend on-call; include request IDs, time window (UTC), affected user IDs (sample), and error codes.

## User-facing response template

"We couldn't sign you in safely. We checked your account status and recent sign-in attempts (no passwords or codes were collected). Next step: [reset password / wait for lockout window / retry]. If it continues, reply with the time (UTC) and the error message shown; we've logged the incident under ticket [ID]."
