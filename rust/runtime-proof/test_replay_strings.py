import gzip
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest


class ReplayStringsTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="Loom prepared ")
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
        profile = self.root / "telegram/profile"
        profile.mkdir(parents=True)
        (profile / "Localizable.strings").write_text('"hello" = "Hello";\n', encoding="utf-8")
        bundle = self.root / "bundles/1"
        bundle.mkdir(parents=True)
        (bundle / "telegram-profile").touch()
        self.table = self.root / "projection/strings"
        projection = self.table.parent / "1"
        projection.mkdir(parents=True)
        (projection / "hosts").touch()
        (projection / "steps.gz").write_bytes(gzip.compress(struct.pack("<II", 0, 0)))
        self.manifest = self.root / "results.jsonl"
        self.manifest.write_text(json.dumps(dict(recorded=True, page=str(self.root / "page.loom"),
                                                bundle=str(bundle))) + "\n", encoding="utf-8")
        # A controlled protocol child: check the invoked replay's inputs and return
        # a well-formed reply. This tests the Python driver, not native rendering.
        (bundle / "__main__.py").write_text(
            "import os, struct, sys\nfrom pathlib import Path\n"
            "assert Path(os.environ['LOOM_PROOF_STRINGS']).read_bytes() == b'prepared string reference'\n"
            "assert sys.stdin.buffer.read() == struct.pack('<II', 0, 0)\n"
            "print('1\\t1\\t1\\t1\\t1\\t1\\tOK')\n", encoding="utf-8")

    def replay(self, mode, swift=None):
        script = Path(__file__).with_name("replay.py")
        return subprocess.run([sys.executable, "-B", script, "--manifest", self.manifest, mode,
                               "--swift", swift or self.root / "missing-recorder",
                               "--rust", sys.executable, "--locale-host", sys.executable],
                              cwd=self.root, capture_output=True, encoding="utf-8", errors="replace")

    def test_prepared_reuses_localization_without_the_recorder(self):
        self.table.write_bytes(b"prepared string reference")
        result = self.replay("--prepared")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.table.read_bytes(), b"prepared string reference")
        row = json.loads((self.table.parent / "results.jsonl").read_text(encoding="utf-8"))
        self.assertTrue(row["same"])

    def test_failed_generation_preserves_existing_reference(self):
        self.table.write_bytes(b"prepared string reference")
        (self.root / "strings").write_text(
            "import sys\nsys.stdout.buffer.write(b'partial')\nsys.exit(1)\n", encoding="utf-8")
        for swift in (None, sys.executable):
            with self.subTest(swift=swift):
                result = self.replay("--prepare-only", swift)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(self.table.read_bytes(), b"prepared string reference")

    def test_prepare_only_still_refreshes_localization_and_records_projection(self):
        self.table.write_bytes(b"older")
        (self.root / "strings").write_text(
            "import sys\nsys.stdout.buffer.write(b'prepared string reference')\n", encoding="utf-8")
        (self.root / "project").write_text(
            "import os, struct, sys\nfrom pathlib import Path\n"
            "assert Path(os.environ['LOOM_PROOF_PROFILE']) == Path.cwd() / 'telegram/profile'\n"
            "Path(sys.argv[2]).write_bytes(b'hosts')\n"
            "sys.stdout.buffer.write(struct.pack('<II', 0, 0))\n", encoding="utf-8")
        result = self.replay("--prepare-only", sys.executable)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.table.read_bytes(), b"prepared string reference")
        self.assertEqual((self.table.parent / "1/hosts").read_bytes(), b"hosts")
        self.assertTrue((self.table.parent / "prepared.jsonl").is_file())

    def test_missing_prepared_table_can_be_generated(self):
        # The Python executable runs this stand-in 'strings' subcommand from cwd.
        (self.root / "strings").write_text(
            "import sys\nsys.stdout.buffer.write(b'prepared string reference')\n", encoding="utf-8")
        result = self.replay("--prepared", sys.executable)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.table.read_bytes(), b"prepared string reference")


if __name__ == "__main__":
    unittest.main()
