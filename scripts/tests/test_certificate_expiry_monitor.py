import json
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import unittest
from datetime import datetime, timedelta, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ops"))
import certificate_expiry_monitor as monitor

SCRIPT = Path(__file__).resolve().parents[1] / "ops" / "certificate_expiry_monitor.py"


def make_cert(dirpath: Path, days: int, name: str = "cert") -> tuple[Path, Path]:
    key = dirpath / f"{name}.key"
    crt = dirpath / f"{name}.crt"
    subprocess.run(
        [
            "openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
            "-keyout", str(key), "-out", str(crt),
            "-days", str(days), "-subj", "/CN=localhost",
            "-addext", "subjectAltName=DNS:localhost",
        ],
        check=True,
        capture_output=True,
    )
    return crt, key


class CertificateMonitorTests(unittest.TestCase):
    def inventory(self, **overrides):
        data = {
            "version": 1,
            "alert_thresholds": {"warning_days": 30, "critical_days": 14},
            "endpoints": [],
            "signing_certificates": [],
            "forbidden_private_key_patterns": ["*.key", "*private*", "*.p12", "*.pfx"],
        }
        data.update(overrides)
        return data

    def run_script(self, inventory_path: Path, evidence_dir: Path, *extra):
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--inventory", str(inventory_path),
             "--evidence-dir", str(evidence_dir), "--print-json", *extra],
            capture_output=True, text=True,
        )

    def test_expiry_boundaries(self):
        self.assertEqual(monitor.evaluate_days_remaining(-1, 30, 14), "expired")
        self.assertEqual(monitor.evaluate_days_remaining(0, 30, 14), "expired")
        self.assertEqual(monitor.evaluate_days_remaining(14, 30, 14), "critical")
        self.assertEqual(monitor.evaluate_days_remaining(15, 30, 14), "warning")
        self.assertEqual(monitor.evaluate_days_remaining(30, 30, 14), "warning")
        self.assertEqual(monitor.evaluate_days_remaining(31, 30, 14), "ok")

    def test_discovery_and_redaction(self):
        inv = self.inventory(
            endpoints=[{"name": "public", "host": "app.arenax.gg"}],
            signing_certificates=[{"name": "signing", "path": "deploy/certs/signing.crt"}],
        )
        targets = monitor.discover_targets(inv, {
            "CERT_MONITOR_ENDPOINTS": json.dumps([{"name": "provider", "host": "api.paystack.co", "port": 443}]),
            "CERT_MONITOR_SIGNING_CERTS": json.dumps([{"name": "extra", "path": "certs/extra.crt"}]),
        })
        self.assertEqual(len(targets["endpoints"]), 2)
        self.assertEqual(targets["endpoints"][0]["port"], 443)
        self.assertEqual(len(targets["signing_certificates"]), 2)
        self.assertIn("[REDACTED-PRIVATE-KEY]", monitor.redact("-----BEGIN PRIVATE KEY-----\nabc"))

    def test_private_key_material_and_paths_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            bad = root / "bad.json"
            bad.write_text(json.dumps(self.inventory(
                signing_certificates=[{"name": "bad", "path": "deploy/certs/server.key"}]
            )), encoding="utf-8")
            proc = self.run_script(bad, root / "evidence")
            self.assertEqual(proc.returncode, 2, proc.stdout + proc.stderr)
            self.assertIn("private key path is forbidden", proc.stderr)
            self.assertNotIn("server.key", proc.stderr)

            bad.write_text(json.dumps(self.inventory(
                signing_certificates=[{"name": "bad", "path": "-----BEGIN PRIVATE KEY-----"}]
            )), encoding="utf-8")
            proc = self.run_script(bad, root / "evidence")
            self.assertEqual(proc.returncode, 2)
            self.assertIn("private key material is forbidden", proc.stderr)

    def test_signing_certificate_expiry_and_not_configured(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            crt, _ = make_cert(root, 20, "signing")
            inv = root / "inventory.json"
            inv.write_text(json.dumps(self.inventory(signing_certificates=[
                {"name": "near-expiry", "path": str(crt)},
                {"name": "absent", "path": str(root / "missing.crt")},
            ])), encoding="utf-8")
            proc = self.run_script(inv, root / "evidence", "--fail-on-warning")
            self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
            report = json.loads(proc.stdout)
            by_name = {c["name"]: c for c in report["checks"]}
            self.assertEqual(by_name["near-expiry"]["status"], "warning")
            self.assertLessEqual(by_name["near-expiry"]["days_remaining"], 20)
            self.assertEqual(by_name["absent"]["status"], "not_configured")
            self.assertTrue((root / "evidence" / "latest.json").exists())
            self.assertFalse((root / "evidence" / "latest.json").read_text().count("PRIVATE KEY"))

    def test_tls_endpoint_handshake_and_evidence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            crt, key = make_cert(root, 10, "tls")
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.load_cert_chain(certfile=str(crt), keyfile=str(key))
            server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
            server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            server.bind(("127.0.0.1", 0))
            server.listen(5)
            port = server.getsockname()[1]

            def serve():
                for _ in range(3):
                    try:
                        conn, _ = server.accept()
                        with context.wrap_socket(conn, server_side=True):
                            pass
                    except OSError:
                        break

            thread = threading.Thread(target=serve, daemon=True)
            thread.start()
            try:
                inv = root / "inventory.json"
                inv.write_text(json.dumps(self.inventory(endpoints=[
                    {"name": "local-tls", "host": "localhost", "port": port},
                ])), encoding="utf-8")
                proc = self.run_script(inv, root / "evidence", "--ca-file", str(crt), "--fail-on-critical")
                self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
                report = json.loads(proc.stdout)
                check = report["checks"][0]
                self.assertEqual(check["status"], "critical")
                self.assertTrue(report["alert"]["critical_or_error"])
                self.assertFalse(report["alert"]["private_key_logged"])
                latest = json.loads((root / "evidence" / "latest.json").read_text())
                self.assertEqual(latest["summary"]["critical"], 1)
            finally:
                server.close()

    def test_invalid_thresholds_and_config(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            inv = root / "inventory.json"
            inv.write_text(json.dumps(self.inventory(
                alert_thresholds={"warning_days": 10, "critical_days": 10}
            )), encoding="utf-8")
            proc = self.run_script(inv, root / "evidence")
            self.assertEqual(proc.returncode, 2)
            self.assertIn("warning_days > critical_days", proc.stderr)


if __name__ == "__main__":
    unittest.main()
