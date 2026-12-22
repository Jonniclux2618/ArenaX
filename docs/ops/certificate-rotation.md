# Certificate & Endpoint Expiry Monitoring and Rotation (Issue #428)

## Owner

- **Authoritative owner:** infrastructure/security (`scripts/ops/certificate_expiry_monitor.py`).
- **Reviewed inventory:** `docs/ops/endpoint-inventory.json` (public endpoints, provider endpoints, signing certificates, alert thresholds).
- **Evidence:** `deploy/metrics/certificate-monitor/` (`latest.json` plus timestamped reports).

## Contract

`certificate_expiry_monitor.py` discovers:

1. Reviewed endpoints and signing certificates from `docs/ops/endpoint-inventory.json`.
2. Runtime additions from `CERT_MONITOR_ENDPOINTS` and `CERT_MONITOR_SIGNING_CERTS` (JSON arrays).

For each TLS endpoint it opens a read-only TLS handshake (SNI enabled) and reads only `notAfter` from the peer certificate. For each configured signing certificate it parses the X.509 public certificate `notAfter`. Private key files are never opened; configuration containing PEM private key markers or paths matching `*.key`, `*private*`, `*.p12`, `*.pfx` is rejected with exit code `2`. All evidence strings are redacted before publication.

Alert thresholds (override via `--warning-days` / `--critical-days`):

| Status | Condition | Action |
|---|---|---|
| `ok` | `days_remaining > warning_days` | No action. |
| `warning` | `critical_days < days_remaining <= warning_days` | Open rotation ticket and schedule renewal. |
| `critical` / `expired` | `days_remaining <= critical_days` | Page on-call; rotate immediately. |
| `error` | Handshake failure, TLS error, or unparsable certificate | Page on-call; verify endpoint/certificate health. |
| `not_configured` | Signing certificate file absent in this environment | Informational; expected outside deployed environments. |

Exit codes: `0` healthy, `1` when `--fail-on-warning` or `--fail-on-critical` detects a matching condition, `2` for invalid/unsafe configuration.

## Rotation procedure (tested in staging)

1. **Verify inventory:** confirm `docs/ops/endpoint-inventory.json` lists the affected endpoint/certificate, owner, and `rotation_runbook`.
2. **Generate a new key/certificate** using the provider or internal CA. Keep private keys in environment secrets / secret manager; never commit them or pass them through monitor env vars.
3. **Stage and validate:** deploy the new certificate to staging; run
   ```bash
   python3 scripts/ops/certificate_expiry_monitor.py --fail-on-warning --print-json
   ```
   and confirm `status=ok` for the rotated target with a later `not_after` than the previous evidence in `deploy/metrics/certificate-monitor/latest.json`.
4. **Prove expiry alerting:** run the unit suite (`python3 -m unittest scripts/tests/test_certificate_expiry_monitor.py`), which covers a local TLS server with known near-expiry certificates, invalid/private-key config rejection, and redaction.
5. **Deploy to production** via the reviewed config/release PR; confirm the TLS handshake and `notAfter` in the published evidence.
6. **Revoke old certificate** only after all regions and providers report healthy handshakes for at least one monitoring cycle.
7. **Rollback:** restore the previous certificate version from the secret manager and re-run the monitor; do not weaken thresholds to silence alerts.

## Automation

- `.github/workflows/ci.yml` (`ops-recovery-drift-guard`) runs the certificate monitor unit tests on every PR.
- `.github/workflows/ops-recovery-drift.yml` runs weekly monitoring against the `staging` environment and uploads evidence for 90 days.
