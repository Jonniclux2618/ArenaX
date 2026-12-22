# Recovery Exercises & Infra Drift Checks (Issues #428, #429)

## Recovery exercises (#428)

**Owner:** infrastructure/operations.

**Objective source of truth:** `docs/ops/recovery-objectives.json` (RTO/RPO per component).

Run a scheduled or on-demand exercise:

```bash
python3 scripts/ops/recovery_exercise.py --mode simulate --fail-on-miss
```

Modes:
- `planned` — records evidence without executing restore commands.
- `simulate` — deterministic safe simulation (no infra mutation), measures RTO/RPO against objectives.
- `execute` — runs operator-supplied restore/verify commands (`RECOVERY_RESTORE_CMD_<COMPONENT>`, `RECOVERY_VERIFY_CMD_<COMPONENT>`, optional `RECOVERY_RPO_PROBE_CMD_<COMPONENT>`).

Evidence is written to `deploy/metrics/recovery-exercises/` as JSON (includes per-component RTO/RPO observed vs objective, checks, and command outcomes). `latest.json` is updated for dashboards/alerts.

Components covered: `database`, `queue`, `cache`, `object_storage`.

## Infrastructure drift detection (#429)

**Owner:** infrastructure/security.

**Reviewed baseline:** `docs/ops/infrastructure-baseline.json`.

Run:

```bash
python3 scripts/ops/drift_check.py --actual-file <observed-state.json> --fail-on-sensitive-only
```

Behavior:
- Compares observed state against reviewed baseline.
- Classifies drift (`security_sensitive` vs `operational`) and kind (`missing`/`mismatch`/`unexpected`).
- Emits a **plan-only** reconciliation report; it never mutates deployed systems.
- Exits non-zero on sensitive drift (`--fail-on-sensitive-only`) for CI/alerting.

Evidence is written to `deploy/metrics/drift-reports/` as JSON.

## CI automation

- `.github/workflows/ci.yml` (`ops-recovery-drift-guard`) runs the Python unit tests and smoke-runs simulation/drift reporting with temporary evidence directories on every PR.
- `.github/workflows/ops-recovery-drift.yml` runs weekly (and on `workflow_dispatch`) against the `staging` environment, uploading 90-day evidence artifacts.

## Rollout / recovery

- Start in `planned`/simulation mode in CI to validate evidence flow.
- Configure scheduled runs (cron/GitHub Actions) for staging/production exercises with approved restore commands and environment access.
- For drift, feed real read-only inventory exports into `--actual-file` (or `drift_actual_file` on `workflow_dispatch`) or configure safe probe commands in the baseline.
- Reconciliation is always via reviewed IaC/config PRs; never automatic overwrite.
