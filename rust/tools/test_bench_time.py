import subprocess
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
    @patch("subprocess.run")
    def test_mac_already_reports_bytes(self, run):
        report = b"  0.12 real  0.10 user  0.02 sys\n   3145728  maximum resident set size\n"
        warning = b"\xff 0.35 real\n"
        run.return_value = subprocess.CompletedProcess([], 0, b"1234\n", warning + report)
        self.assertEqual(measure_bytes("swipe", "--bench"), (b"1234\n", warning, "0.12", 3145728))
        self.assertEqual(measure("swipe", "--bench"), ("1234\n", "0.12", 3145728))
        self.assertEqual(run.call_args.args[0], ["/usr/bin/time", "-l", "swipe", "--bench"])

    @patch("sys.platform", "linux")
    @patch("subprocess.run")
    def test_failed_program_reports_its_error_before_parsing_time(self, run):
        run.return_value = subprocess.CompletedProcess([], 17, b"", b"missing input\n")
        with patch("shutil.which", return_value="/usr/bin/time"):
            with self.assertRaisesRegex(SystemExit, "status 17\nmissing input"):
                measure("scene")


if __name__ == "__main__":
    unittest.main()
