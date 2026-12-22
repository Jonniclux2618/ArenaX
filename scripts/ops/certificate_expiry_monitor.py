#!/usr/bin/env python3
"""Certificate and endpoint expiry monitor (Issue #428).

Discovers configured public and provider TLS endpoints plus signing
certificates, alerts before TLS or signing-certificate expiry, and publishes
machine-readable evidence without ever reading or logging private key material.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import re
import socket
import ssl
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_INVENTORY = ROOT / "docs/ops/endpoint-inventory.json"
DEFAULT_EVIDENCE_DIR = ROOT / "deploy/metrics/certificate-monitor"
PRIVATE_KEY_MARKER = re.compile(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----")
SENSITIVE_VALUE = re.compile(r"(?i)(private[_-]?key|secret|password|token|api[_-]?key)")


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat()


def redact(text: str) -> str:
    sentinel = "\x00SENTINEL\x00"
    cleaned = PRIVATE_KEY_MARKER.sub(sentinel, text)
    cleaned = SENSITIVE_VALUE.sub("[REDACTED]", cleaned)
    return cleaned.replace(sentinel, "[REDACTED-PRIVATE-KEY]")


PATH_KEYS = {"path", "ca_file", "file", "certificate"}
NON_PATH_KEYS = {"description", "note", "reason", "owner", "rotation_runbook"}


def assert_safe_value(value: Any, forbidden_patterns: list[str], key: str | None = None) -> None:
    if isinstance(value, str):
        if PRIVATE_KEY_MARKER.search(value):
            raise ValueError("private key material is forbidden in monitor configuration")
        is_path = key in PATH_KEYS or (
            key not in NON_PATH_KEYS
            and " " not in value
            and (
                "/" in value
                or bool(re.search(r"\.(crt|pem|cer|der|key|p12|pfx)$", value, re.IGNORECASE))
            )
        )
        if is_path:
            lowered = value.lower()
            for pattern in forbidden_patterns:
                if fnmatch.fnmatch(lowered, pattern.lower()):
                    raise ValueError("private key path is forbidden in monitor configuration")
    elif isinstance(value, dict):
        for k, v in value.items():
            if k == "forbidden_private_key_patterns":
                continue
            assert_safe_value(v, forbidden_patterns, k)
    elif isinstance(value, list):
        for item in value:
            assert_safe_value(item, forbidden_patterns, key)


def load_inventory(path: Path) -> dict[str, Any]:
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError("inventory must be a JSON object")
    patterns = data.get("forbidden_private_key_patterns", ["*.key", "*private*", "*.p12", "*.pfx"])
    assert_safe_value(data, patterns)
    return data


def discover_targets(inventory: dict[str, Any], env: dict[str, str] | None = None) -> dict[str, list[dict[str, Any]]]:
    env = env if env is not None else os.environ
    endpoints = [dict(e) for e in inventory.get("endpoints", [])]
    certs = [dict(c) for c in inventory.get("signing_certificates", [])]

    extra_endpoints = env.get("CERT_MONITOR_ENDPOINTS")
    if extra_endpoints:
        parsed = json.loads(extra_endpoints)
        if not isinstance(parsed, list):
            raise ValueError("CERT_MONITOR_ENDPOINTS must be a JSON array")
        endpoints.extend(dict(e) for e in parsed)

    extra_certs = env.get("CERT_MONITOR_SIGNING_CERTS")
    if extra_certs:
        parsed = json.loads(extra_certs)
        if not isinstance(parsed, list):
            raise ValueError("CERT_MONITOR_SIGNING_CERTS must be a JSON array")
        certs.extend(dict(c) for c in parsed)

    patterns = inventory.get("forbidden_private_key_patterns", ["*.key", "*private*", "*.p12", "*.pfx"])
    assert_safe_value(endpoints, patterns)
    assert_safe_value(certs, patterns)

    for entry in endpoints:
        if not entry.get("host") or not entry.get("name"):
            raise ValueError("endpoint requires name and host")
        entry.setdefault("port", 443)
        entry.setdefault("kind", "tls")
    for entry in certs:
        if not entry.get("name") or not entry.get("path"):
            raise ValueError("signing certificate requires name and path")
        entry.setdefault("kind", "signing")
    return {"endpoints": endpoints, "signing_certificates": certs}


def parse_not_after(value: str) -> datetime:
    cleaned = re.sub(r"\s+", " ", value.strip())
    for fmt in ("%b %d %H:%M:%S %Y %Z", "%b %d %H:%M:%S %Y GMT"):
        try:
            dt = datetime.strptime(cleaned, fmt)
            return dt.replace(tzinfo=timezone.utc)
        except ValueError:
            continue
    raise ValueError("unsupported certificate expiry format")


def certificate_expiry_from_pem(pem_text: str) -> datetime | None:
    match = re.search(r"-----BEGIN CERTIFICATE-----.*?-----END CERTIFICATE-----", pem_text, re.DOTALL)
    if not match:
        return None
    try:
        from cryptography import x509

        cert = x509.load_pem_x509_certificate(match.group(0).encode("utf-8"))
        not_after = getattr(cert, "not_valid_after_utc", None) or cert.not_valid_after
        if not_after.tzinfo is None:
            return not_after.replace(tzinfo=timezone.utc)
        return not_after
    except ImportError:
        pass
    proc = subprocess.run(
        ["openssl", "x509", "-noout", "-enddate"],
        input=match.group(0),
        text=True,
        capture_output=True,
        timeout=10,
        check=False,
    )
    if proc.returncode != 0:
        raise ValueError("unable to parse certificate expiry")
    for line in proc.stdout.splitlines():
        if line.startswith("notAfter="):
            return parse_not_after(line.split("=", 1)[1])
    raise ValueError("missing notAfter in certificate")


def check_tls_endpoint(
    target: dict[str, Any],
    timeout: float,
    warning_days: int,
    critical_days: int,
    ca_file: str | None = None,
) -> dict[str, Any]:
    result: dict[str, Any] = {
        "name": target["name"],
        "kind": target.get("kind", "tls"),
        "host": target["host"],
        "port": int(target.get("port", 443)),
        "region": target.get("region", "global"),
        "checked_at": utc_now(),
    }
    context = ssl.create_default_context(cafile=ca_file)
    try:
        with socket.create_connection((result["host"], result["port"]), timeout=timeout) as raw:
            with context.wrap_socket(raw, server_hostname=result["host"]) as tls:
                cert = tls.getpeercert()
    except (OSError, ssl.SSLError) as exc:
        result.update({"status": "error", "days_remaining": None, "error": redact(str(exc))})
        return result

    if not cert or "notAfter" not in cert:
        result.update({"status": "error", "days_remaining": None, "error": "peer did not present a valid certificate"})
        return result

    not_after = parse_not_after(str(cert["notAfter"]))
    remaining = (not_after - datetime.now(timezone.utc)).total_seconds() / 86400.0
    result.update({
        "status": evaluate_days_remaining(remaining, warning_days, critical_days),
        "days_remaining": round(remaining, 2),
        "not_after": not_after.isoformat(),
    })
    return result


def evaluate_days_remaining(days_remaining: float, warning_days: int, critical_days: int) -> str:
    if days_remaining <= 0:
        return "expired"
    if days_remaining <= critical_days:
        return "critical"
    if days_remaining <= warning_days:
        return "warning"
    return "ok"


def check_signing_certificate(target: dict[str, Any], warning_days: int, critical_days: int) -> dict[str, Any]:
    result: dict[str, Any] = {
        "name": target["name"],
        "kind": target.get("kind", "signing"),
        "path": redact(str(target["path"])),
        "rotation_runbook": target.get("rotation_runbook", "docs/ops/certificate-rotation.md"),
        "checked_at": utc_now(),
    }
    path = Path(str(target["path"]))
    if not path.is_absolute():
        path = ROOT / path
    if not path.exists():
        result.update({"status": "not_configured", "days_remaining": None, "note": "certificate file not present in this environment"})
        return result
    try:
        expiry = certificate_expiry_from_pem(path.read_text(encoding="utf-8"))
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        result.update({"status": "error", "days_remaining": None, "error": redact(str(exc))})
        return result
    if expiry is None:
        result.update({"status": "error", "days_remaining": None, "error": "no X.509 certificate block found"})
        return result
    remaining = (expiry - datetime.now(timezone.utc)).total_seconds() / 86400.0
    result.update({
        "status": evaluate_days_remaining(remaining, warning_days, critical_days),
        "days_remaining": round(remaining, 2),
        "not_after": expiry.isoformat(),
    })
    return result


def publish(report: dict[str, Any], evidence_dir: Path) -> Path:
    evidence_dir.mkdir(parents=True, exist_ok=True)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    path = evidence_dir / f"certificate-monitor-{stamp}.json"
    path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    (evidence_dir / "latest.json").write_text(json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return path


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Monitor TLS and signing certificate expiry.")
    parser.add_argument("--inventory", default=str(DEFAULT_INVENTORY))
    parser.add_argument("--evidence-dir", default=str(DEFAULT_EVIDENCE_DIR))
    parser.add_argument("--warning-days", type=int)
    parser.add_argument("--critical-days", type=int)
    parser.add_argument("--timeout", type=float, default=5.0)
    parser.add_argument("--ca-file", help="Optional trusted CA bundle for staging/internal endpoints")
    parser.add_argument("--fail-on-warning", action="store_true")
    parser.add_argument("--fail-on-critical", action="store_true")
    parser.add_argument("--print-json", action="store_true")
    args = parser.parse_args(argv)

    try:
        inventory = load_inventory(Path(args.inventory))
        targets = discover_targets(inventory)
        defaults = inventory.get("alert_thresholds", {})
        warning_days = args.warning_days if args.warning_days is not None else int(defaults.get("warning_days", 30))
        critical_days = args.critical_days if args.critical_days is not None else int(defaults.get("critical_days", 14))
        if warning_days <= critical_days or critical_days <= 0:
            raise ValueError("alert thresholds require warning_days > critical_days > 0")
    except (OSError, ValueError, json.JSONDecodeError) as exc:
        print(f"Invalid certificate monitor configuration: {redact(str(exc))}", file=sys.stderr)
        return 2

    checks = [
        check_tls_endpoint(t, args.timeout, warning_days, critical_days, args.ca_file)
        for t in targets["endpoints"]
    ]
    checks += [check_signing_certificate(t, warning_days, critical_days) for t in targets["signing_certificates"]]

    statuses = [c["status"] for c in checks]
    severe = {"expired", "critical", "error"}
    report = {
        "schema_version": 1,
        "kind": "certificate_expiry_report",
        "generated_at": utc_now(),
        "inventory_path": str(args.inventory),
        "thresholds": {"warning_days": warning_days, "critical_days": critical_days},
        "checks": checks,
        "summary": {
            "total": len(checks),
            "ok": statuses.count("ok"),
            "warning": statuses.count("warning"),
            "expired": statuses.count("expired"),
            "critical": statuses.count("critical"),
            "error": statuses.count("error"),
            "not_configured": statuses.count("not_configured"),
        },
        "alert": {
            "critical_or_error": any(s in severe for s in statuses),
            "warning_or_worse": any(s in severe or s == "warning" for s in statuses),
            "private_key_logged": False,
        },
    }
    evidence = publish(report, Path(args.evidence_dir))
    report["evidence_path"] = str(evidence)

    if args.print_json:
        print(json.dumps(report, indent=2, sort_keys=True))
    else:
        print(f"Certificate monitor evidence: {evidence}")
        for c in checks:
            print(f"- {c['name']}: {c['status']} (days_remaining={c['days_remaining']})")

    if args.fail_on_critical and report["alert"]["critical_or_error"]:
        return 1
    if args.fail_on_warning and report["alert"]["warning_or_worse"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
