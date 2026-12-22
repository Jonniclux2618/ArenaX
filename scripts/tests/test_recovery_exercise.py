import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "ops" / "recovery_exercise.py"
spec = importlib.util.spec_from_file_location("recovery_exercise", SCRIPT)
mod = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = mod
spec.loader.exec_module(mod)


class RecoveryExerciseTests(unittest.TestCase):
    def objectives(self):
        return {
            "database": {"rto_seconds": 300, "rpo_seconds": 60, "verification": "select 1 and row count"},
            "queue": {"rto_seconds": 120, "rpo_seconds": 30, "verification": "enqueue/dequeue probe"},
            "cache": {"rto_seconds": 60, "rpo_seconds": 300, "verification": "cache get/set probe"},
            "object_storage": {"rto_seconds": 180, "rpo_seconds": 60, "verification": "object put/get probe"},
        }

    def test_simulated_exercise_publishes_evidence_and_passes(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            obj = root / "objectives.json"
            obj.write_text(json.dumps(self.objectives()), encoding="utf-8")
            evidence = root / "evidence"
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "--objectives", str(obj), "--evidence-dir", str(evidence), "--mode", "simulate", "--fail-on-miss", "--print-json"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            report = json.loads(proc.stdout)
            self.assertEqual(report["summary"]["fail"], 0)
            self.assertEqual(report["summary"]["pass"], 4)
            evidence_path = Path(report["evidence_path"])
            self.assertTrue(evidence_path.exists())
            latest = json.loads((evidence / "latest.json").read_text(encoding="utf-8"))
            self.assertEqual(latest["kind"], "recovery_exercise")
            for component in mod.COMPONENTS:
                entry = next(c for c in latest["components"] if c["component"] == component)
                self.assertIn("rto_seconds", entry["observed"])
                self.assertIn("data_loss_seconds", entry["observed"])
                self.assertTrue(entry["checks"]["rto_within_objective"])
                self.assertTrue(entry["checks"]["rpo_within_objective"])

    def test_simulated_failure_is_reported_and_fails_gate(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            obj = root / "objectives.json"
            obj.write_text(json.dumps(self.objectives()), encoding="utf-8")
            evidence = root / "evidence"
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "--objectives", str(obj), "--evidence-dir", str(evidence), "--mode", "simulate", "--simulate-failure", "queue", "--fail-on-miss", "--print-json"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 1)
            report = json.loads(proc.stdout)
            queue = next(c for c in report["components"] if c["component"] == "queue")
            self.assertEqual(queue["status"], "fail")
            self.assertFalse(queue["checks"]["restore_ok"])

    def test_regional_drills_apply_overrides_and_publish_per_region_evidence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            obj = root / "objectives.json"
            obj.write_text(json.dumps({
                "defaults": self.objectives(),
                "regions": {
                    "us-east-1": {"role": "primary", "failover_region": "eu-west-1", "overrides": {}},
                    "eu-west-1": {
                        "role": "secondary",
                        "failover_region": "us-east-1",
                        "overrides": {"database": {"rto_seconds": 1200}},
                    },
                },
            }), encoding="utf-8")
            evidence = root / "evidence"
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "--objectives", str(obj), "--evidence-dir", str(evidence),
                 "--mode", "simulate", "--fail-on-miss", "--print-json"],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
            self.assertTrue((evidence / "latest-us-east-1.json").exists())
            self.assertTrue((evidence / "latest-eu-west-1.json").exists())
            primary = json.loads((evidence / "latest-us-east-1.json").read_text())
            secondary = json.loads((evidence / "latest-eu-west-1.json").read_text())
            self.assertEqual(primary["regional_failover"]["role"], "primary")
            self.assertEqual(secondary["regional_failover"]["failover_region"], "us-east-1")
            p_db = next(c for c in primary["components"] if c["component"] == "database")
            s_db = next(c for c in secondary["components"] if c["component"] == "database")
            self.assertEqual(p_db["objective"]["rto_seconds"], 300)
            self.assertEqual(s_db["objective"]["rto_seconds"], 1200)
            self.assertEqual(p_db["region"], "us-east-1")
            self.assertEqual(s_db["region"], "eu-west-1")

    def test_unknown_region_and_conflicting_region_flags_fail_explicitly(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            obj = root / "objectives.json"
            obj.write_text(json.dumps({
                "defaults": self.objectives(),
                "regions": {"us-east-1": {"role": "primary", "overrides": {}}},
            }), encoding="utf-8")
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "--objectives", str(obj), "--evidence-dir", str(root / "evidence"),
                 "--region", "ap-south-1", "--mode", "simulate"],
                capture_output=True, text=True, check=False,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("unknown recovery region", proc.stderr)
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "--objectives", str(obj), "--evidence-dir", str(root / "evidence"),
                 "--region", "us-east-1", "--regions", "us-east-1", "--mode", "simulate"],
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(proc.returncode, 2)
            self.assertIn("either --region or --regions", proc.stderr)

    def test_invalid_objectives_fail_closed(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            obj = root / "objectives.json"
            bad = self.objectives()
            del bad["cache"]
            obj.write_text(json.dumps(bad), encoding="utf-8")
            proc = subprocess.run(
                [sys.executable, str(SCRIPT), "--objectives", str(obj), "--evidence-dir", str(root / "evidence"), "--mode", "simulate"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("missing objective", proc.stderr)


if __name__ == "__main__":
    unittest.main()
