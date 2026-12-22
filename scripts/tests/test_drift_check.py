import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "ops" / "drift_check.py"


class DriftCheckTests(unittest.TestCase):
    def baseline(self):
        return {
            "desired_state": {
                "security.tls_min_version": "TLSv1.2",
                "network.database_publicly_accessible": False,
                "auth.jwt_algorithm": "RS256",
            },
            "allow_extra_paths": ["runtime.image_tag"],
        }

    def test_clean_state_passes(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            baseline = root / "baseline.json"
            actual = root / "actual.json"
            baseline.write_text(json.dumps(self.baseline()), encoding="utf-8")
            actual.write_text(json.dumps({"security": {"tls_min_version": "TLSv1.2"}, "network": {"database_publicly_accessible": False}, "auth": {"jwt_algorithm": "RS256"}, "runtime": {"image_tag": "abc"}},), encoding="utf-8")
            proc = subprocess.run([sys.executable, str(SCRIPT), "--baseline", str(baseline), "--actual-file", str(actual), "--evidence-dir", str(root / "evidence"), "--fail-on-drift", "--print-json"], capture_output=True, text=True)
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            report = json.loads(proc.stdout)
            self.assertTrue(report["drift"]["clean"])
            self.assertEqual(report["reconciliation_plan"]["steps"], [])

    def test_security_sensitive_drift_is_reported_with_plan(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            baseline = root / "baseline.json"
            actual = root / "actual.json"
            baseline.write_text(json.dumps(self.baseline()), encoding="utf-8")
            actual.write_text(json.dumps({"security": {"tls_min_version": "TLSv1.0"}, "network": {"database_publicly_accessible": True}, "auth": {"jwt_algorithm": "RS256"}},), encoding="utf-8")
            proc = subprocess.run([sys.executable, str(SCRIPT), "--baseline", str(baseline), "--actual-file", str(actual), "--evidence-dir", str(root / "evidence"), "--fail-on-sensitive-only", "--print-json"], capture_output=True, text=True)
            self.assertEqual(proc.returncode, 2)
            report = json.loads(proc.stdout)
            self.assertFalse(report["drift"]["clean"])
            self.assertGreaterEqual(report["drift"]["summary"]["security_sensitive"], 2)
            self.assertTrue(report["alert"]["security_sensitive_drift"])
            self.assertEqual(report["alert"]["severity"], "critical")
            self.assertFalse(report["reconciliation_plan"]["mutates"])
            paths = [i["path"] for i in report["drift"]["items"]]
            self.assertIn("security.tls_min_version", paths)
            self.assertIn("network.database_publicly_accessible", paths)

    def test_unexpected_security_field_is_flagged(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            baseline = root / "baseline.json"
            actual = root / "actual.json"
            baseline.write_text(json.dumps(self.baseline()), encoding="utf-8")
            actual.write_text(json.dumps({"security": {"tls_min_version": "TLSv1.2", "debug_admin_bypass": True}, "network": {"database_publicly_accessible": False}, "auth": {"jwt_algorithm": "RS256"}},), encoding="utf-8")
            proc = subprocess.run([sys.executable, str(SCRIPT), "--baseline", str(baseline), "--actual-file", str(actual), "--evidence-dir", str(root / "evidence"), "--print-json"], capture_output=True, text=True)
            self.assertEqual(proc.returncode, 0)
            report = json.loads(proc.stdout)
            kinds = {(i["path"], i["kind"]) for i in report["drift"]["items"]}
            self.assertIn(("security.debug_admin_bypass", "unexpected"), kinds)

    def test_missing_observations_are_not_reported_as_sensitive_drift(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            baseline = root / "baseline.json"
            baseline.write_text(json.dumps(self.baseline()), encoding="utf-8")
            proc = subprocess.run([sys.executable, str(SCRIPT), "--baseline", str(baseline), "--evidence-dir", str(root / "evidence"), "--print-json"], capture_output=True, text=True)
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            report = json.loads(proc.stdout)
            self.assertFalse(report["observed_state"])
            self.assertTrue(report["alert"]["missing_observations"])
            self.assertEqual(report["alert"]["severity"], "info")
            self.assertFalse(report["alert"]["security_sensitive_drift"])
            self.assertFalse(report["reconciliation_plan"]["mutates"])


if __name__ == "__main__":
    unittest.main()
