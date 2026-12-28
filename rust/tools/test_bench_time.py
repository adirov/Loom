import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from bench_time import measure, measure_bytes
from proof import release


class BenchTimeTests(unittest.TestCase):
    @patch("sys.platform", "linux")
    @patch("shutil.which", return_value="/usr/bin/time")
    def test_linux_converts_kib_to_bytes_and_preserves_binary_streams(self, which):
        def run(command, **options):
            self.assertEqual(options["env"]["LC_ALL"], "C")
            self.assertEqual(command[:4], ["/usr/bin/time", "-f", "%e %M", "-o"])
            self.assertEqual(command[5:], ["--", "swipe", "--bench"])
            Path(command[4]).write_text("0.12 3072\n")
            self.assertEqual(options["input"], b"\x00\xff")
            self.assertEqual(options["env"]["SWIFT_DETERMINISTIC_HASHING"], "1")
            return subprocess.CompletedProcess(command, 0, b"\xff1234\r\n", b"a warning\n")

        with patch("subprocess.run", run):
            result = measure_bytes("swipe", "--bench", stream=b"\x00\xff", env={"SWIFT_DETERMINISTIC_HASHING": "1"})
            self.assertEqual(result, (b"\xff1234\r\n", b"a warning\n", "0.12", 3145728))
        which.assert_called_once_with("time")

    @patch("sys.platform", "linux")
    @patch("shutil.which", return_value="/usr/bin/time")
    def test_short_flight_uses_wall_time_when_gnu_time_rounds_to_zero(self, which):
        def run(command, **options):
            Path(command[4]).write_text("0.00 2048\n")
            return subprocess.CompletedProcess(command, 0, b"abcd\n", b"")

        with patch("subprocess.run", run), patch("time.perf_counter", side_effect=[1.0, 1.003125]):
            output, _, seconds, peak = measure_bytes("flight", "turn", high_resolution=True)
        self.assertAlmostEqual(float(seconds) * 1000, 3.125)
        self.assertEqual((output, peak), (b"abcd\n", 2097152))

    @patch("sys.platform", "linux")
    def test_missing_timer(self):
        with patch("shutil.which", return_value=None), self.assertRaisesRegex(SystemExit, "GNU time"):
            measure("scene")

    @patch("proof.release.measure_bytes")
    def test_release_checks_stderr_even_when_stdout_matches(self, timed):
        timed.side_effect = [(b"ok", b"", "0.12", 1024), (b"ok", b"warning", "0.15", 2048)]
        with tempfile.TemporaryDirectory() as folder:
            report = Path(folder) / "report.json"
            with self.assertRaisesRegex(RuntimeError, "transcript mismatch, rust run 1"):
                release.measure("swift", "rust", report, ["mcp"], 1, b"\x00\xff")
            self.assertFalse(report.exists())
        timed.assert_called_with("rust", "mcp", stream=b"\x00\xff", env={"SWIFT_DETERMINISTIC_HASHING": "1"})

    @patch("sys.platform", "darwin")
    def test_mac_reports_bytes_separately_from_program_stderr(self):
        warning = b"\xff 0.35 real\n42 maximum resident set size\nanswer \t"

        def run(command, **options):
            self.assertEqual(command[:3], ["/usr/bin/time", "-l", "-o"])
            self.assertEqual(command[4:], ["swipe", "--bench"])
            Path(command[3]).write_bytes(b"  0.12 real  0.10 user  0.02 sys\n   3145728  maximum resident set size\n")
            return subprocess.CompletedProcess(command, 0, b"1234\n", warning)

        with patch("subprocess.run", run):
            self.assertEqual(measure_bytes("swipe", "--bench"), (b"1234\n", warning, "0.12", 3145728))
            self.assertEqual(measure("swipe", "--bench"), ("1234\n", "0.12", 3145728))

    @patch("sys.platform", "linux")
    @patch("subprocess.run")
    def test_failed_program_reports_its_error_before_parsing_time(self, run):
        run.return_value = subprocess.CompletedProcess([], 17, b"", b"missing input\n")
        with patch("shutil.which", return_value="/usr/bin/time"):
            with self.assertRaisesRegex(SystemExit, "status 17\nmissing input"):
                measure("scene")


    def test_measure_preserves_binary_streams_and_environment(self):
        program = "import os,sys; sys.stdout.buffer.write(sys.stdin.buffer.read() + os.environ['LOOM_PROOF_TEST'].encode()); sys.stderr.buffer.write(b'err\\xff \\t')"
        out, err, elapsed, peak = measure_bytes(sys.executable, "-c", program, stream=b"in\x00\xff",
                                                env={"LOOM_PROOF_TEST": "yes"}, high_resolution=True)
        self.assertEqual(out, b"in\x00\xffyes")
        self.assertEqual(err, b"err\xff \t")
        self.assertGreater(float(elapsed), 0)
        self.assertGreater(peak, 0)

    def test_peak_counts_memory_freed_before_exit(self):
        program = "a=bytearray(48*1024*1024); a[::4096]=bytes([1])*len(a[::4096]); del a"
        _, _, _, peak = measure_bytes(sys.executable, "-c", program)
        self.assertGreaterEqual(peak, 48 * 1024 * 1024)

    def test_failure_never_reports_a_measurement(self):
        with self.assertRaisesRegex(SystemExit, "exited with status 7\\nfailed"):
            measure_bytes(sys.executable, "-c", "import sys; sys.stderr.write('failed'); sys.exit(7)")

    def test_release_proof_writes_native_measurements(self):
        release = Path(__file__).resolve().parent / "proof" / "release.py"
        with tempfile.TemporaryDirectory() as folder:
            dest = Path(folder) / "results.json"
            result = subprocess.run([sys.executable, "-B", release, "--runs", "2", sys.executable,
                                     sys.executable, dest, "-c", "import sys; sys.stdout.buffer.write(b'answer')"],
                                    capture_output=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr.decode(errors="replace"))
            report = json.loads(dest.read_bytes())
        self.assertEqual(report["output_bytes"], 6)
        self.assertEqual(report["columns"], ["wall_s", "maximum_rss_bytes"])
        for name in ("swift", "rust"):
            self.assertEqual(len(report[name]), 2)
            self.assertTrue(all(wall >= 0 and peak > 0 for wall, peak in report[name]))


if __name__ == "__main__":
    unittest.main()
