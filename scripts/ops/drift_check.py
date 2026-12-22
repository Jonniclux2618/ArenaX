#!/usr/bin/env python3
"""Infrastructure drift detector (Issue #429).

Compares deployed/actual infrastructure settings against reviewed source
definitions, reports security-sensitive drift, and emits a safe reconciliation
plan. The tool never overwrites deployed state.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_BASELINE = ROOT / "docs/ops/infrastructure-baseline.json"
DEFAULT_EVIDENCE_DIR = ROOT / "deploy/metrics/drift-reports"

SENSITIVE_PREFIXES = ("security.", "auth.", "network.", "storage.", "secrets.")


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat()


def load_json(path: Path) -> dict[str, Any]:
    return json.loads(path.read_text(encoding="utf-8"))


def flatten(obj: Any, prefix: str = "") -> dict[str, Any]:
    out: dict[str, Any] = {}
    if isinstance(obj, dict):
        for k, v in obj.items():
            key = f"{prefix}.{k}" if prefix else str(k)
            out.update(flatten(v, key))
    else:
        out[prefix] = obj
    return out


def classify(path: str) -> str:
    return "security_sensitive" if path.startswith(SENSITIVE_PREFIXES) else "operational"


def collect_actual(baseline: dict[str, Any], actual_file: Path | None) -> tuple[dict[str, Any], list[dict[str, Any]], bool]:
    sources: list[dict[str, Any]] = []
    merged: dict[str, Any] = {}

    if actual_file:
        merged.update(flatten(load_json(actual_file)))
        sources.append({"type": "file", "path": str(actual_file), "ok": True})
        return merged, sources, True

    # Safe read-only command probes defined in baseline. No mutating commands.
    for probe in baseline.get("probes", []):
        name = probe.get("name", "unnamed")
        command = probe.get("command")
        parse = probe.get("parse", "json")
        if not isinstance(command, str) or not command.strip():
            sources.append({"name": name, "ok": False, "error": "missing command"})
            continue
        proc = subprocess.run(command, shell=True, text=True, capture_output=True)
        entry: dict[str, Any] = {
            "name": name,
            "command": command,
            "exit_code": proc.returncode,
            "ok": proc.returncode == 0,
        }
        sources.append(entry)
        if proc.returncode != 0:
            entry["stderr_tail"] = proc.stderr[-1000:]
            continue
        try:
            if parse == "json":
                merged.update(flatten(json.loads(proc.stdout)))
            elif parse == "dotenv":
                for line in proc.stdout.splitlines():
                    line = line.strip()
                    if not line or line.startswith("#") or "=" not in line:
                        continue
                    k, v = line.split("=", 1)
                    merged[k.strip()] = v.strip()
            else:
                entry["ok"] = False
                entry["error"] = f"unsupported parse mode: {parse}"
        except Exception as e:  # noqa: BLE001
            entry["ok"] = False
            entry["error"] = f"parse failed: {e}"

    return merged, sources, bool(merged)


def build_plan(drift: dict[str, Any]) -> dict[str, Any]:
    steps = []
    for item in drift["items"]:
        if item["kind"] == "unexpected":
            action = "Review deployed-only setting; remove only via reviewed change after confirming no dependency."
        elif item["kind"] == "missing":
            action = "Apply reviewed baseline value through IaC/config PR; do not hotfix manually."
        else:
            action = "Reconcile via reviewed IaC/config PR to baseline value, or update baseline through reviewed security change."
        steps.append(
            {
                "path": item["path"],
                "classification": item["classification"],
                "action": action,
                "safe": True,
                "mutates": False,
            }
        )
    return {
        "mode": "plan-only",
        "mutates": False,
        "requires_review": True,
        "steps": steps,
    }


def compare(baseline: dict[str, Any], actual: dict[str, Any]) -> dict[str, Any]:
    desired = flatten(baseline.get("desired_state", {}))
    allow_extra = set(baseline.get("allow_extra_paths", []))
    items = []

    for path, expected in desired.items():
        if path not in actual:
            items.append({"path": path, "kind": "missing", "expected": expected, "actual": None, "classification": classify(path)})
        elif actual[path] != expected:
            items.append({"path": path, "kind": "mismatch", "expected": expected, "actual": actual[path], "classification": classify(path)})

    for path, actual_value in actual.items():
        if path not in desired and path not in allow_extra:
            items.append({"path": path, "kind": "unexpected", "expected": None, "actual": actual_value, "classification": classify(path)})

    items.sort(key=lambda i: (i["classification"] != "security_sensitive", i["path"]))
    summary = {
        "total": len(items),
        "security_sensitive": sum(1 for i in items if i["classification"] == "security_sensitive"),
        "operational": sum(1 for i in items if i["classification"] == "operational"),
        "missing": sum(1 for i in items if i["kind"] == "missing"),
        "mismatch": sum(1 for i in items if i["kind"] == "mismatch"),
        "unexpected": sum(1 for i in items if i["kind"] == "unexpected"),
    }
    return {"items": items, "summary": summary, "clean": len(items) == 0}


def publish(report: dict[str, Any], evidence_dir: Path) -> Path:
    evidence_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    path = evidence_dir / f"drift-report-{stamp}.json"
    path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    (evidence_dir / "latest.json").write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return path


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Detect infra drift and emit safe reconciliation plan.")
    parser.add_argument("--baseline", default=str(DEFAULT_BASELINE))
    parser.add_argument("--actual-file", help="JSON file containing observed deployed settings (flattened or nested).")
    parser.add_argument("--evidence-dir", default=str(DEFAULT_EVIDENCE_DIR))
    parser.add_argument("--fail-on-drift", action="store_true")
    parser.add_argument("--fail-on-sensitive-only", action="store_true")
    parser.add_argument("--print-json", action="store_true")
    args = parser.parse_args(argv)

    baseline = load_json(Path(args.baseline))
    actual, sources, observed_state = collect_actual(baseline, Path(args.actual_file) if args.actual_file else None)
    drift = compare(baseline, actual)
    sensitive_drift = observed_state and drift["summary"]["security_sensitive"] > 0
    drift_detected = observed_state and not drift["clean"]
    severity = (
        "critical" if sensitive_drift
        else "warning" if drift_detected
        else "info" if not observed_state
        else "none"
    )
    report = {
        "schema_version": 1,
        "kind": "infrastructure_drift_report",
        "generated_at": utc_now(),
        "baseline_path": str(args.baseline),
        "actual_file": args.actual_file,
        "observed_state": observed_state,
        "sources": sources,
        "drift": drift,
        "reconciliation_plan": build_plan(drift),
        "alert": {
            "severity": severity,
            "missing_observations": not observed_state,
            "security_sensitive_drift": sensitive_drift,
            "drift_detected": drift_detected,
        },
    }
    evidence = publish(report, Path(args.evidence_dir))
    report["evidence_path"] = str(evidence)

    if args.print_json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(f"Drift report: {evidence}")
        if not observed_state:
            print("- WARNING: no observed state available; configure --actual-file or baseline probes.")
            print("- Skipping plan: missing baseline entries are unobserved, not confirmed drift.")
        print(f"- clean={drift['clean']} total={drift['summary']['total']} security_sensitive={drift['summary']['security_sensitive']}")
        if drift["items"] and observed_state:
            print("- reconciliation plan (no changes applied):")
            for step in report["reconciliation_plan"]["steps"]:
                print(f"  * [{step['classification']}] {step['path']}: {step['action']}")

    if args.fail_on_sensitive_only and drift["summary"]["security_sensitive"] > 0:
        return 2
    if args.fail_on_drift and not drift["clean"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
