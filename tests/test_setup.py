"""Test local setup without contacting any routers or reading existing credentials."""
import contextlib
import io
import json
from pathlib import Path
import secrets
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from tools import setup


class SetupTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name) / "private"
        self.pw = secrets.token_hex(18)
        self.other = secrets.token_hex(18)

    def run_setup(self, mode, replies, passwords):
        with patch("builtins.input", side_effect=replies), \
                patch("getpass.getpass", side_effect=passwords), \
                contextlib.redirect_stdout(io.StringIO()) as output:
            setup.setup(mode, self.dir)
        for value in passwords:
            self.assertNotIn(value, output.getvalue())

    def cfg(self, name="routers"):
        return json.loads((self.dir / (name + ".json")).read_text(encoding="utf8"))

    def test_storage_only_and_change_address(self):
        self.run_setup("init", ["10.0.0.7", "", "0"], [self.pw] * 2)
        self.assertIsNone(self.cfg())
        self.assertNotIn(self.pw, str(self.cfg("account")))
        old = self.cfg("account")
        with self.assertRaises(SystemExit):
            self.run_setup("init", [], [])
        self.run_setup("listen", ["10.0.0.15", "23"], [])
        self.assertEqual(self.cfg("network"), {"listen":"10.0.0.15", "prefix":23})
        self.assertEqual(old, self.cfg("account"))

    def test_mesh_credentials_and_disable(self):
        self.run_setup("init", ["10.0.0.7", "24", "3", "10.0.0.1", "10.0.0.7", "y"],
                       [self.pw, self.pw, self.other])
        c = self.cfg()
        self.assertEqual(c["primary"]["password"], c["node"]["password"])
        self.run_setup("routers", ["3", "10.0.0.1", "10.0.0.7", ""], [self.pw, self.other])
        c = self.cfg()
        self.assertNotEqual(c["primary"]["password"], c["node"]["password"])
        self.run_setup("routers", ["2", "10.0.0.7"], [self.other])
        self.assertNotIn("node", self.cfg())
        self.assertEqual(self.cfg()["primary"]["model"], "BE7000")
        self.run_setup("routers", ["0"], [])
        self.assertIsNone(self.cfg())

    def test_preview_separate(self):
        self.run_setup("preview", [], [self.pw] * 2)
        self.assertFalse((self.dir / "routers.json").exists())
        self.assertFalse((self.dir / "network.json").exists())
        self.assertTrue((self.dir / "test-Z" / "共享").is_dir())


if __name__ == "__main__":
    unittest.main()
