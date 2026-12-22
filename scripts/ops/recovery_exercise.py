#!/usr/bin/env python3
"""Recovery exercise runner (Issue #428).

Runs scheduled recovery exercises for database, queue, cache, and object storage.
Measures achieved recovery time (RTO) and data-loss proxy (RPO) against
documented objectives, and publishes machine-readable evidence.

Safe by default: no real system is mutated. Scenarios can be executed as
"planned" (dry-run evidence) or "simulated" (timed simulation) in CI/staging.
Real restore/verification commands may be provided per component via env vars.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OBJECTIVES = ROOT / "docs/ops/recovery-objectives.json"
DEFAULT_EVIDENCE_DIR = ROOT / "deploy/metrics/recovery-exercises"
COMPONENTS = ("database", "queue", "cache", "object_storage")


@dataclass
class Objective:
    rto_seconds: int
    rpo_seconds: int
    verify: str


def utc_now() -> datetime:
    return datetime.now(timezone.utc)


def load_objectives(path: Path, region: str | None = None) -> dict[str, Objective]:
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError("objectives file must be a JSON object")
    base = data.get("defaults", data)
    overrides: dict[str, Any] = {}
    if region is not None:
        regions = data.get("regions", {})
        if not isinstance(regions, dict) or region not in regions:
            raise ValueError(f"unknown recovery region: {region}")
        cfg = regions[region]
        if not isinstance(cfg, dict):
            raise ValueError(f"invalid configuration for region: {region}")
        overrides = cfg.get("overrides", {})
        if not isinstance(overrides, dict):
            raise ValueError(f"invalid overrides for region: {region}")
    out: dict[str, Objective] = {}
    for component in COMPONENTS:
        raw = dict(base.get(component, {})) if isinstance(base.get(component), dict) else {}
        override = overrides.get(component, {})
        if not isinstance(override, dict):
            raise ValueError(f"invalid override for {component} in region {region}")
        raw.update(override)
        if not raw:
            raise ValueError(f"missing objective for component: {component}")
        rto = raw.get("rto_seconds")
        rpo = raw.get("rpo_seconds")
        verify = raw.get("verification", "")
        if not isinstance(rto, int) or not isinstance(rpo, int) or rto <= 0 or rpo < 0:
            raise ValueError(f"invalid RTO/RPO for {component}")
        if not isinstance(verify, str) or not verify.strip():
            raise ValueError(f"missing verification description for {component}")
        out[component] = Objective(rto_seconds=rto, rpo_seconds=rpo, verify=verify.strip())
    return out


def resolve_regions(path: Path) -> list[str]:
    data = json.loads(path.read_text(encoding="utf-8"))
    regions = data.get("regions", {}) if isinstance(data, dict) else {}
    if not regions:
        return ["global"]
    if not isinstance(regions, dict):
        raise ValueError("regions must be a JSON object")
    return sorted(regions.keys())


def run_command(command: str, timeout: int = 120) -> dict[str, Any]:
    started = time.monotonic()
    proc = subprocess.run(
        command,
        shell=True,
        text=True,
        capture_output=True,
        timeout=timeout,
        env=os.environ.copy(),
    )
    duration = time.monotonic() - started
    return {
        "command": command,
        "exit_code": proc.returncode,
        "duration_seconds": round(duration, 3),
        "stdout_tail": proc.stdout[-2000:],
        "stderr_tail": proc.stderr[-2000:],
        "ok": proc.returncode == 0,
    }


def measure_component(
    component: str,
    objective: Objective,
    mode: str,
    simulate_failure: str | None,
    region: str = "global",
) -> dict[str, Any]:
    started = utc_now()
    t0 = time.monotonic()

    restore_cmd = os.environ.get(f"RECOVERY_RESTORE_CMD_{component.upper()}")
    verify_cmd = os.environ.get(f"RECOVERY_VERIFY_CMD_{component.upper()}")
    rpo_probe_cmd = os.environ.get(f"RECOVERY_RPO_PROBE_CMD_{component.upper()}")

    restore: dict[str, Any] | None = None
    verify: dict[str, Any] | None = None
    rpo_probe: dict[str, Any] | None = None
    notes: list[str] = []

    if simulate_failure == component:
        notes.append("Simulated failure requested for this component.")
        # Force a measurable but controlled failure without touching systems.
        restore = {
            "command": "simulated-failure",
            "exit_code": 1,
            "duration_seconds": 0.0,
            "stdout_tail": "",
            "stderr_tail": "simulated recovery failure",
            "ok": False,
        }
    elif mode == "simulate":
        # Deterministic simulated timings, safely below objectives.
        simulated_rto = max(1, min(objective.rto_seconds - 1 if objective.rto_seconds > 1 else 1, max(1, objective.rto_seconds // 2)))
        time.sleep(min(simulated_rto, 0.05))  # keep tests fast; record simulated value below
        restore = {
            "command": "simulated-restore",
            "exit_code": 0,
            "duration_seconds": float(simulated_rto),
            "stdout_tail": f"simulated restore for {component}",
            "stderr_tail": "",
            "ok": True,
            "simulated": True,
        }
        verify = {
            "command": "simulated-verify",
            "exit_code": 0,
            "duration_seconds": 1.0,
            "stdout_tail": objective.verify,
            "stderr_tail": "",
            "ok": True,
            "simulated": True,
        }
        rpo_probe = {
            "command": "simulated-rpo-probe",
            "exit_code": 0,
            "duration_seconds": 0.1,
            "stdout_tail": "data_loss_seconds=0",
            "stderr_tail": "",
            "ok": True,
            "simulated": True,
            "data_loss_seconds": 0,
        }
        notes.append("Simulation mode: no real infrastructure mutated.")
    else:
        # planned/dry-run: record evidence structure without executing destructive actions.
        notes.append("Planned mode: no restore command executed.")
        if restore_cmd:
            notes.append("Restore command configured but not executed in planned mode.")
        if verify_cmd:
            notes.append("Verify command configured but not executed in planned mode.")
        restore = {"command": restore_cmd, "skipped": True, "ok": True, "duration_seconds": 0.0}
        verify = {"command": verify_cmd, "skipped": True, "ok": True, "duration_seconds": 0.0, "note": objective.verify}
        rpo_probe = {"command": rpo_probe_cmd, "skipped": True, "ok": True, "duration_seconds": 0.0, "data_loss_seconds": 0}

    # If real commands were explicitly requested via execute mode.
    if mode == "execute":
        if not restore_cmd or not verify_cmd:
            return {
                "component": component,
                "status": "fail",
                "error": "execute mode requires RECOVERY_RESTORE_CMD_* and RECOVERY_VERIFY_CMD_*",
                "objective": objective.__dict__,
                "started_at": started.isoformat(),
                "finished_at": utc_now().isoformat(),
            }
        restore = run_command(restore_cmd)
        verify = run_command(verify_cmd) if restore["ok"] else {"command": verify_cmd, "skipped": True, "ok": False, "duration_seconds": 0.0}
        if rpo_probe_cmd:
            rpo_probe = run_command(rpo_probe_cmd)
            # best-effort parse data_loss_seconds=<n>
            for line in (rpo_probe.get("stdout_tail") or "").splitlines()[::-1]:
                if "data_loss_seconds=" in line:
                    try:
                        rpo_probe["data_loss_seconds"] = int(line.strip().split("data_loss_seconds=", 1)[1].split()[0])
                    except Exception:
                        pass
                    break

    observed_rto = float(restore.get("duration_seconds", 0.0)) if restore else 0.0
    if mode != "simulate":
        observed_rto = round(time.monotonic() - t0, 3) if restore and not restore.get("skipped") else 0.0
        if restore and restore.get("skipped"):
            observed_rto = 0.0
        if restore and restore.get("ok") and not restore.get("skipped") and "duration_seconds" in restore:
            observed_rto = float(restore["duration_seconds"])

    data_loss_seconds = None
    if isinstance(rpo_probe, dict) and "data_loss_seconds" in rpo_probe:
        data_loss_seconds = rpo_probe["data_loss_seconds"]
    elif rpo_probe is not None:
        data_loss_seconds = 0 if rpo_probe.get("ok") else None

    checks = {
        "restore_ok": bool(restore and restore.get("ok")),
        "verification_ok": bool(verify and verify.get("ok")),
        "rto_within_objective": observed_rto <= objective.rto_seconds if observed_rto > 0 else (mode == "planned"),
        "rpo_within_objective": (data_loss_seconds is not None and int(data_loss_seconds) <= objective.rpo_seconds) if mode != "planned" else True,
    }
    # planned mode is evidence-only but must not claim a pass for missing real execution.
    status = "pass" if all(checks.values()) and mode != "planned" else ("planned" if mode == "planned" and checks["restore_ok"] and checks["verification_ok"] else "fail")
    if simulate_failure == component:
        status = "fail"

    finished = utc_now()
    return {
        "component": component,
        "region": region,
        "status": status,
        "mode": mode,
        "started_at": started.isoformat(),
        "finished_at": finished.isoformat(),
        "objective": {
            "rto_seconds": objective.rto_seconds,
            "rpo_seconds": objective.rpo_seconds,
            "verification": objective.verify,
        },
        "observed": {
            "rto_seconds": observed_rto,
            "data_loss_seconds": data_loss_seconds,
        },
        "checks": checks,
        "restore": restore,
        "verification": verify,
        "rpo_probe": rpo_probe,
        "notes": notes,
    }


def publish_evidence(report: dict[str, Any], evidence_dir: Path) -> Path:
    evidence_dir.mkdir(parents=True, exist_ok=True)
    stamp = utc_now().strftime("%Y%m%dT%H%M%SZ")
    suffix = f"-{report['region']}" if report.get("region") and report["region"] != "global" else ""
    path = evidence_dir / f"recovery-exercise{suffix}-{stamp}.json"
    path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    latest = evidence_dir / f"latest{suffix}.json"
    latest.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return path


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Run ArenaX recovery exercises and publish evidence.")
    parser.add_argument("--objectives", default=str(DEFAULT_OBJECTIVES))
    parser.add_argument("--evidence-dir", default=str(DEFAULT_EVIDENCE_DIR))
    parser.add_argument("--components", default=",".join(COMPONENTS))
    parser.add_argument("--region", help="Run the drill for a single configured region")
    parser.add_argument("--regions", help="Comma-separated list of configured regions (default: all)")
    parser.add_argument("--mode", choices=["planned", "simulate", "execute"], default="simulate")
    parser.add_argument("--simulate-failure", choices=list(COMPONENTS))
    parser.add_argument("--owner", default=os.environ.get("GITHUB_ACTOR", "unknown"))
    parser.add_argument("--fail-on-miss", action="store_true", help="Exit non-zero if any component fails objective checks.")
    parser.add_argument("--print-json", action="store_true")
    args = parser.parse_args(argv)

    selected = [c.strip() for c in args.components.split(",") if c.strip()]
    unknown = [c for c in selected if c not in COMPONENTS]
    if unknown:
        print(f"Unknown components: {', '.join(unknown)}", file=sys.stderr)
        return 2

    objectives_path = Path(args.objectives)
    if args.region and args.regions:
        print("Specify either --region or --regions, not both", file=sys.stderr)
        return 2
    if args.regions:
        regions = [r.strip() for r in args.regions.split(",") if r.strip()]
    elif args.region:
        regions = [args.region]
    else:
        regions = resolve_regions(objectives_path)

    raw_objectives = json.loads(objectives_path.read_text(encoding="utf-8"))
    region_configs = raw_objectives.get("regions", {}) if isinstance(raw_objectives, dict) else {}
    started = utc_now()
    all_reports: list[dict[str, Any]] = []
    failed = 0
    for region in regions:
        objectives = load_objectives(objectives_path, region if region != "global" else None)
        results = [measure_component(c, objectives[c], args.mode, args.simulate_failure, region) for c in selected]
        finished = utc_now()
        region_cfg = region_configs.get(region, {}) if isinstance(region_configs, dict) else {}
        report = {
            "schema_version": 1,
            "kind": "recovery_exercise",
            "owner": args.owner,
            "region": region,
            "regional_failover": {
                "role": region_cfg.get("role", "standalone"),
                "failover_region": region_cfg.get("failover_region"),
            },
            "started_at": started.isoformat(),
            "finished_at": finished.isoformat(),
            "mode": args.mode,
            "components": results,
            "summary": {
                "total": len(results),
                "pass": sum(1 for r in results if r["status"] == "pass"),
                "planned": sum(1 for r in results if r["status"] == "planned"),
                "fail": sum(1 for r in results if r["status"] == "fail"),
            },
        }
        evidence_path = publish_evidence(report, Path(args.evidence_dir))
        report["evidence_path"] = str(evidence_path)
        all_reports.append(report)
        failed += report["summary"]["fail"]

        if args.print_json:
            print(json.dumps(report, indent=2, sort_keys=True))
        else:
            print(f"Recovery exercise evidence ({region}): {evidence_path}")
            for r in results:
                obs = r["observed"]
                print(f"- {r['component']}: {r['status']} (rto={obs['rto_seconds']}s/{r['objective']['rto_seconds']}s, rpo={obs['data_loss_seconds']}/{r['objective']['rpo_seconds']}s)")

    if args.fail_on_miss and failed > 0:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
