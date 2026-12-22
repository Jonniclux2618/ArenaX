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
