import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "check_analytics_fixtures.py"
spec = importlib.util.spec_from_file_location("check_analytics_fixtures", SCRIPT)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


class AnalyticsFixtureGuardTests(unittest.TestCase):
    def scan_tree(self, files: dict[str, str]):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for relative, content in files.items():
                target = root / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(content, encoding="utf-8")
            return mod.scan_fixtures(root)

    def test_clean_synthetic_fixture_passes(self):
        report = self.scan_tree(
            {
                "backend/tests/fixtures/analytics/synthetic_matches.json": json.dumps(
                    {
                        "dataset_name": "match_completion",
                        "records": [
                            {
                                "record_type": "match",
                                "record_key": "synthetic-match-000001",
                                "payload": {"duration_secs": 240, "game_mode": "ranked"},
                            }
                        ],
                    }
                ),
                "frontend/src/analytics/__fixtures__/quality_events.jsonl": json.dumps(
                    {"dataset_name": "match_completion", "status": "healthy"}
                ),
            }
        )
        self.assertEqual(report.findings, [])
        self.assertEqual(report.scanned_files, 2)
        self.assertEqual(len(report.scanned_roots), 2)

    def test_missing_fixture_roots_are_skipped_without_failing(self):
        report = self.scan_tree(
            {"backend/tests/fixtures/none.json": json.dumps({"ok": True})}
        )
        self.assertEqual(report.findings, [])
        self.assertEqual(report.scanned_roots, ["backend/tests/fixtures"])

    def test_email_values_are_blocked(self):
        report = self.scan_tree(
            {
                "backend/tests/fixtures/analytics/dev_users.json": json.dumps(
                    {"records": [{"player": "ops@example.com"}]}
                )
            }
        )
        self.assertTrue(any("email-shaped" in finding for finding in report.findings))

    def test_personal_data_field_names_are_blocked(self):
        report = self.scan_tree(
            {
                "frontend/src/analytics/fixtures/events.jsonl": json.dumps(
                    {"event": "match_completed", "email": "hidden@example.com"}
                )
            }
        )
        self.assertTrue(any("personal-data field" in finding for finding in report.findings))
        self.assertTrue(any("email-shaped" in finding for finding in report.findings))

    def test_secret_and_token_shapes_are_blocked(self):
        secret = "S" + "A" * 55
        report = self.scan_tree(
            {
                "frontend/__fixtures__/ledger.txt": (
                    "fixture wallet "
                    + secret
                    + " and token eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"
                )
            }
        )
        self.assertTrue(any("wallet secret-key-shaped" in finding for finding in report.findings))
        self.assertTrue(any("token-shaped" in finding for finding in report.findings))

    def test_invalid_json_fixture_fails_closed(self):
        report = self.scan_tree(
            {"backend/tests/fixtures/analytics/broken.json": "{not json"}
        )
        self.assertTrue(any("not valid JSON" in finding for finding in report.findings))


if __name__ == "__main__":
    unittest.main()
