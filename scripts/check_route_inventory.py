#!/usr/bin/env python3
"""Check Rust and TypeScript route registrations against the canonical owner map."""

from __future__ import annotations

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OWNER_MAP = ROOT / "docs" / "route-owner-map.json"


def normalize_path(path: str) -> str:
    path = path.strip().strip("\"").strip("'")
    if not path.startswith("/"):
        path = "/" + path
    return re.sub(r"/{2,}", "/", path).rstrip("/") or "/"


def extract_typescript(root: Path) -> list[tuple[str, str, str]]:
    mounts: dict[str, str] = {}
    index = (root / "server" / "src" / "routes" / "index.ts").read_text(encoding="utf-8")
    mount_re = re.compile(r"mountVersioned\(['\"]([^'\"]+)['\"],\s*(\w+)\)")
    direct_re = re.compile(r"router\.use\(['\"]([^'\"]+)['\"],\s*(\w+)\)")
    for prefix, name in mount_re.findall(index):
        mounts[name.lower()] = prefix
    for prefix, name in direct_re.findall(index):
        mounts[name.lower()] = prefix

    found = []
    route_re = re.compile(r"router\.(get|post|put|patch|delete)\(['\"]([^'\"]+)['\"]")
    for file in sorted((root / "server" / "src" / "routes").glob("*.routes.ts")):
        stem = file.stem.lower()
        stem_alias = stem.replace(".routes", "")
        symbol_alias = stem_alias + "routes"
        prefix = mounts.get(stem, mounts.get(stem_alias, mounts.get(symbol_alias, "")))
        if prefix:
            prefix = prefix if prefix.startswith("/") else "/" + prefix
        text = file.read_text(encoding="utf-8")
        for method, path in route_re.findall(text):
            full = normalize_path("/api/v1" + prefix + ("/" + path if not path.startswith("/") else path))
            found.append((method.upper(), full, f"server/src/routes/{file.name}"))
    return found


def extract_rust(root: Path) -> list[tuple[str, str, str]]:
    found = []
    scope_stack: list[str] = []
    main = (root / "backend" / "src" / "main.rs").read_text(encoding="utf-8")

    for match in re.finditer(r"web::scope\(['\"]([^'\"]+)['\"]\)", main):
        scope_stack.append(match.group(1))

    direct_re = re.compile(r"\.route\(['\"]([^'\"]+)['\"],\s*web::(get|post|put|patch|delete)\(")
    for match in direct_re.finditer(main):
        path, method = match.group(1), match.group(2)
        prefix = ""
        start = main.rfind("web::scope", 0, match.start())
        if start >= 0:
            scope_chunk = main[start:match.start()]
            scopes = re.findall(r"web::scope\(['\"]([^'\"]+)['\"]\)", scope_chunk)
            if scopes:
                prefix += "/" + "/".join(scopes)
        full = normalize_path(prefix + path)
        found.append((method.upper(), full, "backend/src/main.rs"))

    for file in sorted((root / "backend" / "src" / "http").glob("*.rs")):
        text = file.read_text(encoding="utf-8")
        prefix_match = re.search(r"web::scope\(['\"]([^'\"]+)['\"]\)", text)
        prefix = prefix_match.group(1) if prefix_match else ""
        for match in re.finditer(r"(?:\.route|cfg\.route)\(['\"]([^'\"]*)['\"],\s*(?:web::)?(get|post|put|patch|delete)\(", text):
            path, method = match.group(1), match.group(2)
            full = normalize_path("/api/" + prefix + path)
            found.append((method.upper(), full, f"backend/src/http/{file.name}"))
    return found


def load_owner_map(path: Path) -> dict:
    text = path.read_text(encoding="utf-8")
    duplicate_keys = []

    def reject_duplicate_keys(pairs):
        value = {}
        for key, item in pairs:
            if key in value:
                duplicate_keys.append(key)
            value[key] = item
        return value

    data = json.loads(text, object_pairs_hook=reject_duplicate_keys)
    if duplicate_keys:
        raise ValueError("duplicate owner-map key(s): " + ", ".join(sorted(set(duplicate_keys))))
    owners = data.get("owners")
    allowlist = data.get("cross_service_read_allowlist", [])
    if not isinstance(owners, dict) or not isinstance(allowlist, list):
        raise ValueError("owner map must contain 'owners' and 'cross_service_read_allowlist'")
    # Optional per-prefix ownership rules. Each entry maps a route prefix (e.g.
    # "/api/v1/clubs") to the single service that owns every route beneath it.
    # This lets a feature area declare its ownership boundary once instead of
    # enumerating every method/path pair, while still failing closed on
    # conflicting or missing declarations.
    prefix_owners = data.get("prefix_owners", {})
    if not isinstance(prefix_owners, dict):
        raise ValueError("owner map 'prefix_owners' must be an object")
    normalized_prefixes = {}
    for prefix, owner in prefix_owners.items():
        norm = normalize_path(prefix)
        owner_name = owner_key(owner)
        if not owner_name:
            raise ValueError(f"prefix owner entry has no owner: {prefix!r}")
        if norm in normalized_prefixes and normalized_prefixes[norm] != owner_name:
            raise ValueError(f"conflicting prefix owner entries for {norm!r}")
        normalized_prefixes[norm] = owner_name
    return {
        "owners": owners,
        "allowlist": allowlist,
        "prefix_owners": normalized_prefixes,
    }


def prefix_owner_for(path: str, prefix_owners: dict[str, str]) -> str | None:
    """Return the owner for the most specific prefix matching ``path``."""
    best_prefix = None
    best_owner = None
    for prefix, owner in prefix_owners.items():
        if path == prefix or path.startswith(prefix.rstrip("/") + "/"):
            if best_prefix is None or len(prefix) > len(best_prefix):
                best_prefix = prefix
                best_owner = owner
    return best_owner


def owner_key(owner: object) -> str:
    if isinstance(owner, dict):
        owner = owner.get("owner")
    return str(owner or "")


def validate(registrations: list[tuple[str, str, str]], owner_map: dict) -> list[str]:
    owners = owner_map["owners"]
    allowlist = set(owner_map["allowlist"])
    prefix_owners = owner_map.get("prefix_owners", {})
    owners_by_route = defaultdict(list)

    for service_route, owner in owners.items():
        parts = service_route.split(" ", 1)
        if len(parts) != 2:
            raise ValueError(f"invalid owner-map entry: {service_route!r}")
        method, path = parts[0].upper(), normalize_path(parts[1])
        owners_by_route[(method, path)].append(owner_key(owner))

    route_sources = defaultdict(set)
    for method, path, source in registrations:
        route_sources[(method, normalize_path(path))].add(source)

    problems = []
    for route, sources in sorted(route_sources.items(), key=lambda item: (item[0][1], item[0][0])):
        method, path = route
        entry = f"{method} {path}"
        matched_owners = owners_by_route.get(route, [])
        if len(matched_owners) > 1:
            problems.append(f"DUPLICATE OWNER MAP ENTRIES: {entry}; relevant owners: {matched_owners}")
        if not matched_owners:
            prefix_owner = prefix_owner_for(path, prefix_owners)
            if prefix_owner:
                continue
            if entry in allowlist:
                continue
            problems.append(f"UNOWNED ROUTE: {entry}; no owner-map entry; source={sorted(sources)}")
        elif len(matched_owners) == 1:
            owner = matched_owners[0]
            if not owner:
                problems.append(f"UNOWNED ROUTE: {entry}; owner-map entry has no owner")
            else:
                prefix_owner = prefix_owner_for(path, prefix_owners)
                if prefix_owner and prefix_owner != owner:
                    problems.append(
                        f"OWNER CONFLICT: {entry}; owner-map entry says {owner!r} "
                        f"but prefix owner says {prefix_owner!r}"
                    )

    # Detect two live registrations that resolve to the same route but no owner entry.
    for route, sources in sorted(route_sources.items(), key=lambda item: (item[0][1], item[0][0])):
        if len(sources) > 1:
            method, path = route
            problems.append(f"DUPLICATE ROUTE REGISTRATION: {method} {path}; sources={sorted(sources)}")
    return problems


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--fixture-root", type=Path)
    parser.add_argument("--owner-map", type=Path)
    args = parser.parse_args()
    root = args.fixture_root.resolve() if args.fixture_root else ROOT
    owner_path = args.owner_map.resolve() if args.owner_map else OWNER_MAP

    try:
        owner_map = load_owner_map(owner_path)
        registrations = extract_typescript(root) + extract_rust(root)
        problems = validate(registrations, owner_map)
        problems.extend(check_club_routes(registrations, owner_map))
    except (OSError, json.JSONDecodeError, ValueError) as exc:
        print(f"ROUTE INVENTORY CHECK FAILED: {exc}", file=sys.stderr)
        return 1

    if problems:
        print("ROUTE INVENTORY CHECK FAILED", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1

    print(f"Route inventory check passed: {len(registrations)} registered routes checked")
    return 0


def check_club_routes(registrations: list[tuple[str, str, str]], owner_map: dict) -> list[str]:
    """Ensure club feature routes are owned by the canonical club service.

    The club feature area (events, activity summaries, announcements, appeals)
    must be owned by a single service boundary so authorization and privacy
    rules are enforced in one place. This check fails closed if a club route
    is registered without a matching owner-map entry or prefix rule.
    """
    club_prefix = "/api/v1/clubs"
    owners = owner_map["owners"]
    prefix_owners = owner_map.get("prefix_owners", {})
    allowlist = set(owner_map["allowlist"])

    owners_by_route = {}
    for service_route, owner in owners.items():
        parts = service_route.split(" ", 1)
        if len(parts) != 2:
            continue
        method, path = parts[0].upper(), normalize_path(parts[1])
        owners_by_route[(method, path)] = owner_key(owner)

    problems = []
    for method, path, source in registrations:
        norm = normalize_path(path)
        if not (norm == club_prefix or norm.startswith(club_prefix + "/")):
            continue
        entry = f"{method} {norm}"
        owner = owners_by_route.get((method, norm))
        if owner is None:
            owner = prefix_owner_for(norm, prefix_owners)
        if owner is None:
            if entry in allowlist:
                continue
            problems.append(
                f"UNOWNED CLUB ROUTE: {entry}; club routes must be owned by the club service; source={source}"
            )
    return problems


if __name__ == "__main__":
    raise SystemExit(main())
