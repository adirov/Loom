import gzip
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import replay


class ReplayProjectionTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="Loom replay ")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        bundle = self.root / "bundles/1"
        bundle.mkdir(parents=True)
        self.bundle = bundle
        self.directory = self.root / "projection/1"
        self.directory.mkdir(parents=True)
        self.hosts = self.directory / "hosts"
        self.steps = self.directory / "steps.gz"
        self.hosts.write_bytes(b"old hosts")
        self.old_steps = gzip.compress(b"old steps")
        self.steps.write_bytes(self.old_steps)
        self.manifest = self.root / "results.jsonl"
        self.manifest.write_text(json.dumps(dict(recorded=True,
                                                page=str(self.root / "page.loom"),
                                                bundle=str(bundle))) + "\n", encoding="utf-8")
        self.project = self.root / "project"
        self.recorder(False)

    def recorder(self, fails):
        self.project.write_text(
            "import sys\nfrom pathlib import Path\n"
            "hosts = Path(sys.argv[2])\n"
            "assert hosts.read_bytes() == b''\n"
            "hosts.write_bytes(b'new hosts')\n"
            "sys.stdout.buffer.write(b'new steps')\n"
            "sys.stdout.flush()\n"
            f"sys.exit({7 if fails else 0})\n", encoding="utf-8")

    def cli(self, mode, swift):
        return subprocess.run(
            [sys.executable, "-B", Path(replay.__file__), "--manifest", self.manifest,
             mode, "--swift", swift, "--rust", sys.executable],
            cwd=self.root, capture_output=True, timeout=30, encoding="utf-8", errors="replace")

    def assert_original(self):
        self.assertEqual(self.hosts.read_bytes(), b"old hosts")
        self.assertEqual(self.steps.read_bytes(), self.old_steps)
        self.assertEqual({p.name for p in self.directory.iterdir()}, {"hosts", "steps.gz"})

    def assert_failed(self, result, detail=None):
        self.assertEqual(result.returncode, 1, result.stderr)
        row = json.loads((self.directory.parent / "prepared.jsonl").read_text(encoding="utf-8"))
        self.assertFalse(row["same"])
        self.assertIn("error", row)
        if detail:
            self.assertIn(detail, row["error"])

    def test_missing_recorder_preserves_prepared_pair(self):
        self.assert_failed(self.cli("--prepare-only", self.root / "missing-recorder"))
        self.assert_original()

    def test_partial_recorder_failure_preserves_prepared_pair(self):
        self.recorder(True)
        self.assert_failed(self.cli("--prepare-only", sys.executable), "returned non-zero exit status 7")
        self.assert_original()

    def test_failed_first_recording_leaves_no_partial_pair(self):
        self.hosts.unlink()
        self.steps.unlink()
        self.recorder(True)
        self.assert_failed(self.cli("--prepare-only", sys.executable), "returned non-zero exit status 7")
        self.assertEqual(list(self.directory.iterdir()), [])

    def test_timed_out_recorder_preserves_prepared_pair(self):
        row = json.loads(self.manifest.read_text(encoding="utf-8"))
        self.project.write_text(
            "import sys, time\nfrom pathlib import Path\n"
            "Path(sys.argv[2]).write_bytes(b'partial hosts')\n"
            "sys.stdout.buffer.write(b'partial steps')\n"
            "sys.stdout.flush()\n"
            "time.sleep(30)\n", encoding="utf-8")
        run = subprocess.run

        def record(command, **kwargs):
            return run([command[0], self.project, *command[2:]], **dict(kwargs, timeout=1))

        with (
            patch("replay.subprocess.run", side_effect=record),
            self.assertRaises(subprocess.TimeoutExpired),
        ):
            replay.prepare(sys.executable, row, self.directory, self.root / "telegram/profile")
        self.assert_original()

    def test_compression_failure_preserves_prepared_pair(self):
        row = json.loads(self.manifest.read_text(encoding="utf-8"))

        def fail_copy(source, output):
            output.write(source.read(3))
            raise OSError("injected compression failure")

        run = subprocess.run

        def record(command, **kwargs):
            return run([command[0], self.project, *command[2:]], **kwargs)

        with (
            patch("replay.subprocess.run", side_effect=record),
            patch("replay.shutil.copyfileobj", side_effect=fail_copy),
            self.assertRaisesRegex(OSError, "injected compression failure"),
        ):
            replay.prepare(sys.executable, row, self.directory, self.root / "telegram/profile")
        self.assert_original()

    def test_successful_recording_replaces_pair_and_prepared_replay_uses_it(self):
        result = self.cli("--prepare-only", sys.executable)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.hosts.read_bytes(), b"new hosts")
        self.assertEqual(gzip.decompress(self.steps.read_bytes()), b"new steps")
        self.assertTrue(self.steps.read_bytes()[10:].startswith(b"steps.tmp\x00"))
        self.assertEqual({p.name for p in self.directory.iterdir()}, {"hosts", "steps.gz"})
        (self.bundle / "__main__.py").write_text(
            "import sys\nfrom pathlib import Path\n"
            "assert sys.argv[1] == 'project'\n"
            "assert Path(sys.argv[2]).read_bytes() == b'new hosts'\n"
            "assert sys.stdin.buffer.read() == b'new steps'\n"
            "print('1\\t1\\t1\\t1\\t1\\t1\\tOK')\n", encoding="utf-8")
        result = self.cli("--prepared", self.root / "missing-recorder")
        self.assertEqual(result.returncode, 0, result.stderr)
        row = json.loads((self.directory.parent / "results.jsonl").read_text(encoding="utf-8"))
        self.assertTrue(row["same"])

    def test_linux_recording_requests_text_measure_fallback(self):
        self.project.write_text(
            "import os, sys\nfrom pathlib import Path\n"
            "assert os.environ['LOOM_PROOF_TEXT_MEASURE_FALLBACK'] == '1'\n"
            "Path(sys.argv[2]).write_bytes(b'new hosts')\n"
            "sys.stdout.buffer.write(b'new steps')\n",
            encoding="utf-8",
        )
        row = json.loads(self.manifest.read_text(encoding="utf-8"))
        run = subprocess.run

        def record(command, **kwargs):
            return run([command[0], self.project, *command[2:]], **kwargs)

        with patch("replay.sys.platform", "linux"), patch("replay.subprocess.run", side_effect=record):
            replay.prepare(sys.executable, row, self.directory, self.root / "telegram/profile")
        self.assertEqual(self.hosts.read_bytes(), b"new hosts")

    def test_non_linux_recording_keeps_text_measure_fallback_disabled(self):
        self.project.write_text(
            "import sys\nfrom pathlib import Path\n"
            "Path(sys.argv[2]).write_bytes(b'new hosts')\n"
            "sys.stdout.buffer.write(b'new steps')\n",
            encoding="utf-8",
        )
        row = json.loads(self.manifest.read_text(encoding="utf-8"))
        run = subprocess.run
        marker = []

        def record(command, **kwargs):
            marker.append(kwargs["env"].get("LOOM_PROOF_TEXT_MEASURE_FALLBACK"))
            return run([command[0], self.project, *command[2:]], **kwargs)

        with patch("replay.sys.platform", "darwin"), patch("replay.subprocess.run", side_effect=record):
            replay.prepare(sys.executable, row, self.directory, self.root / "telegram/profile")
        self.assertEqual(marker, [None])


if __name__ == "__main__":
    unittest.main()
