# Development

## Game-provider contract fixtures

Provider payload parsing is covered by deterministic, versioned contract fixtures so that schema changes from game providers can be validated for backward compatibility.

### Ownership

- The backend testing area owns the fixtures and the contract tests that consume them.
- Provider parsers must not be changed to accommodate a new payload shape without adding or updating a fixture that demonstrates the change.
- Fixtures are representative provider payloads, not live captures; they must be deterministic and free of secrets or personal data.

### Layout and versioning

- Fixtures live under the backend testing area, grouped by provider and version (for example `provider/<name>/v1/`, `provider/<name>/v2/`).
- Each version directory contains representative payloads for the normal path plus edge cases (missing optional fields, unexpected extra fields, empty collections, malformed or truncated payloads, and error responses).
- Versions are additive: when a provider schema evolves, add a new version directory and keep the previous versions in place.
- Do not edit or delete an existing version's fixtures to make a new parser pass; that would hide a backward-compatibility regression.

### Compatibility expectations

- Parsers must remain backward compatible with every stored fixture version unless a deprecation is explicitly documented here.
- Contract tests iterate over all fixture versions and assert the parser produces the expected normalized output or an explicit, actionable error for invalid payloads.
- When a provider version is retired, document the deprecation and removal date in this file before deleting its fixtures.

### Operator notes

- Contract test failures indicate a parser/fixture mismatch; check whether the provider schema changed and add a new fixture version rather than loosening assertions.
- Fixture updates are reviewed like production code because they define the provider contract.
