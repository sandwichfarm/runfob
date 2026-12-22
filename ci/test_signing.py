"""Exercise OpenSSL, the actual signing helper and both local verification steps."""

import base64
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


HERE = Path(__file__).resolve().parent


class SigningTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for name in ("ci", "signing", "assets"):
            (self.root / name).mkdir()
        for name in ("sign.sh", "receive.py"):
            shutil.copyfile(HERE / name, self.root / "ci" / name)
        self.assets = self.root / "assets"
        self.key = self.openssl("genpkey", "-algorithm", "Ed25519")
        self.pub = self.openssl("pkey", "-pubout", input=self.key)
        raw = self.openssl("pkey", "-pubout", "-outform", "DER", input=self.key)[-32:]
        (self.root / "signing/release.pub").write_bytes(self.pub)
        (self.root / "signing/public.hex").write_text(raw.hex() + "\n")
        (self.assets / "release.json").write_text('{"schema":1}\n')
        (self.assets / "SHA256SUMS").write_text("example\n")

    @staticmethod
    def openssl(*args, input=b""):
        return subprocess.run(["openssl", *args], input=input, stdout=subprocess.PIPE,
                              check=True).stdout

    def sign(self, key=None, success=True):
        result = subprocess.run(
            ["bash", "ci/sign.sh", "assets", "signatures"], cwd=self.root,
            env={"PATH": os.environ["PATH"], "RUNFOB_SIGNING_KEY": (key or self.key).decode()},
            stdin=subprocess.DEVNULL, capture_output=True,
        )
        self.assertNotIn(b"PRIVATE KEY", result.stdout + result.stderr)
        self.assertEqual(result.returncode == 0, success)
        if not success:
            return []
        rows = [b"job\tstep\t2026-01-01T10:00:00Z runfob " + path.name.encode() + b" "
                + base64.b64encode(path.read_bytes()) + b"\r\n"
                for path in sorted((self.root / "signatures").iterdir())]
        self.assertEqual(len(rows), 2)
        return rows

    def receive(self, rows, success=False):
        result = subprocess.run(
            [sys.executable, "-I", "ci/receive.py", "--assets", "assets"], cwd=self.root,
            capture_output=True, input=b"setup\n" + b"".join(rows),
        )
        self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_roundtrip(self):
        rows = self.sign()
        self.receive(rows, success=True)
        for path in (self.root / "signatures").iterdir():
            self.assertEqual(path.read_bytes(), (self.assets / path.name).read_bytes())
        self.receive(rows)

    def test_wrong_signing_key_and_linked_index(self):
        self.sign(key=self.openssl("genpkey", "-algorithm", "Ed25519"), success=False)
        shutil.rmtree(self.root / "signatures")
        (self.assets / "release.json").unlink()
        (self.assets / "release.json").symlink_to("SHA256SUMS")
        self.sign(success=False)

    def test_missing_duplicate_and_forged_records(self):
        rows = self.sign()
        for invalid in [rows[:1], rows + rows, [rows[0], rows[1][:-6] + b"####\n"],
                        [rows[0], rows[1].split(b".sig ")[0] + b".sig " + rows[0].split(b".sig ")[1]]]:
            self.receive(invalid)
            self.assertFalse(list(self.assets.glob("*.sig")))

    def test_changed_index_installs_neither_signature(self):
        rows = self.sign()
        (self.assets / "SHA256SUMS").write_text("different bytes")
        self.receive(rows)
        self.assertFalse(list(self.assets.glob("*.sig")))

    def test_key_pin_mismatch(self):
        (self.root / "signing/public.hex").write_text("00" * 32)
        self.sign(success=False)
        self.assertFalse((self.root / "signatures").exists())


if __name__ == "__main__":
    unittest.main()
