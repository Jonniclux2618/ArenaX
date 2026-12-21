#!/usr/bin/env python3
"""Block production personal data from local and CI analytics fixtures (#440).

Scans repository fixture roots for JSON/JSONL/CSV/TXT payloads and fails when
it finds personal-data field names, email-shaped values, JWT-shaped tokens,
or Stellar secret-key-shaped values. Synthetic analytics fixtures generated
through the governed backend API contain none of these; anything that does
cannot ship as a fixture.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

FIXTURE_ROOTS = [
    "backend/tests/fixtures",
    "frontend/src/analytics/__fixtures__",
    "frontend/src/analytics/fixtures",
    "frontend/src/errors/__fixtures__",
    "frontend/src/errors/fixtures",
    "frontend/__fixtures__",
    "tests/fixtures",
]

SCANNABLE_SUFFIXES = {".json", ".jsonl", ".csv", ".txt"}

PII_FIELD_NAMES = {
    "email",
    "phone",
    "phone_number",
    "wallet_address",
    "wallet_secret",
    "secret_key",
    "password",
    "token",
    "access_token",
    "refresh_token",
    "ssn",
    "national_id",
    "ip_address",
}

EMAIL_RE = re.compile(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}")
JWT_RE = re.compile(r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\b")
STELLAR_SECRET_RE = re.compile(r"\bS[A-Z2-7]{55}\b")


class FixtureScanReport:
    """Plain result object (kept dataclass-free for importlib loading)."""

    def __init__(self) -> None:
        self.scanned_files: int = 0
        self.scanned_roots: list[str] = []
        self.findings: list[str] = []


def _walk_json(value, findings: list[str], path: str, file_label: str) -> None:
    if isinstance(value, dict):
        for key, item in value.items():
            location = f"{path}.{key}" if path else str(key)
            if str(key).strip().lower() in PII_FIELD_NAMES:
                findings.append(f"{file_label}: personal-data field '{location}'")
            _walk_json(item, findings, location, file_label)
    elif isinstance(value, list):
        for index, item in enumerate(value):
            _walk_json(item, findings, f"{path}[{index}]", file_label)
    elif isinstance(value, str):
        _check_text(value, findings, path, file_label)


def _check_text(text: str, findings: list[str], path: str, file_label: str) -> None:
    if EMAIL_RE.search(text):
        findings.append(f"{file_label}: email-shaped value at '{path}'")
    if JWT_RE.search(text):
        findings.append(f"{file_label}: token-shaped value at '{path}'")
    if STELLAR_SECRET_RE.search(text):
        findings.append(f"{file_label}: wallet secret-key-shaped value at '{path}'")


def scan_file(path: Path, report: FixtureScanReport) -> None:
    file_label = str(path)
    report.scanned_files += 1
    text = path.read_text(encoding="utf-8", errors="replace")
    if path.suffix == ".json":
        try:
            _walk_json(json.loads(text), report.findings, "", file_label)
            return
        except json.JSONDecodeError:
            # Fall through to raw-text scanning so malformed fixtures still fail
            # closed when they contain personal data.
            report.findings.append(f"{file_label}: fixture is not valid JSON")
    if path.suffix == ".jsonl":
        for line_number, line in enumerate(text.splitlines(), start=1):
            if not line.strip():
                continue
            try:
                _walk_json(
                    json.loads(line),
                    report.findings,
                    "",
                    f"{file_label}:{line_number}",
                )
            except json.JSONDecodeError:
                report.findings.append(
                    f"{file_label}:{line_number}: fixture line is not valid JSON"
                )
        return
    _check_text(text, report.findings, "", file_label)


def scan_fixtures(root: Path) -> FixtureScanReport:
    report = FixtureScanReport()
    for relative in FIXTURE_ROOTS:
        directory = root / relative
        if not directory.is_dir():
            continue
        report.scanned_roots.append(relative)
        for path in sorted(directory.rglob("*")):
            if path.is_file() and path.suffix.lower() in SCANNABLE_SUFFIXES:
                scan_file(path, report)
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    args = parser.parse_args()
    root = args.root.resolve()
    report = scan_fixtures(root)
    if report.findings:
        print("ANALYTICS FIXTURE GUARD FAILED", file=sys.stderr)
        for finding in report.findings:
            print(f"  - {finding}", file=sys.stderr)
        print(
            "Remove the personal data and regenerate fixtures through "
            "/api/analytics/governance/synthetic (#440).",
            file=sys.stderr,
        )
        return 1
    print(
        f"Analytics fixture guard passed: {report.scanned_files} fixture files "
        f"across {len(report.scanned_roots)} root(s) contain no personal data"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
