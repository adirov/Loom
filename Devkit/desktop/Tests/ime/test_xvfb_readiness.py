import json
import os
import pathlib
import signal
import subprocess
import sys
import tempfile
import time
import unittest

import hosted


FIXTURE = '''import os, pathlib, signal, sys, time
fd = int(sys.argv[sys.argv.index("-displayfd") + 1])
mode = os.environ["XVFB_TEST_MODE"]
if mode.startswith("stubborn"):
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
pathlib.Path(os.environ["XVFB_TEST_ROOT"], "child.pid").write_text(str(os.getpid()))
if mode in ("ready", "stubborn-ready"):
    os.write(fd, b"47\\n")
elif mode == "split":
    os.write(fd, b"4")
    time.sleep(.05)
    os.write(fd, b"7\\n")
elif mode == "zero":
    os.write(fd, b"0\\n")
elif mode == "max":
    os.write(fd, b"59535\\n")
elif mode == "outside":
    os.write(fd, b"59536\\n")
elif mode == "negative":
    os.write(fd, b"-1\\n")
elif mode == "partial":
    os.write(fd, b"47")
elif mode == "partial-exit":
    os.write(fd, b"47")
    sys.exit(0)
elif mode == "malformed":
    os.write(fd, b"invalid\\n")
elif mode == "oversized":
    os.write(fd, b"1" * 100)
elif mode == "extra":
    os.write(fd, b"47\\n999")
elif mode == "exit":
    sys.exit(17)
time.sleep(60)
'''


class ReachedInputMethod(Exception):
    pass


class ProbeDeadline(Exception):
    pass


def interrupt_probe(_signum, _frame):
    raise ProbeDeadline


class ReadinessProbe(hosted.X11):
    def ibus_settings(self):
        raise ReachedInputMethod


def drive():
    signal.signal(signal.SIGTERM, interrupt_probe)
    hosted.XVFB_READY_SECONDS = .3
    root = pathlib.Path(os.environ["XVFB_TEST_ROOT"])
    out = root / "logs"
    out.mkdir()
    desktop = ReadinessProbe("ibus", out)
    before = len(os.listdir("/proc/self/fd"))
    started = time.monotonic()
    try:
        desktop.begin()
        raise AssertionError("input method boundary not reached")
    except ReachedInputMethod:
        result = {"display": desktop.env["DISPLAY"]}
    except (hosted.Failure, OSError) as error:
        result = {"error": str(error), "type": type(error).__name__}
    except ProbeDeadline:
        result = {"error": "supervisor deadline"}
    finally:
        try:
            desktop.stop()
            result.update(seconds=time.monotonic()-started, descriptors=len(os.listdir("/proc/self/fd"))-before,
                          owned_reaped=all(p.returncode is not None and not pathlib.Path(f"/proc/{p.pid}").exists() for p in desktop.running),
                          returncodes=[p.returncode for p in desktop.running], runtime_removed=not desktop.folder.exists())
        finally:
            for child in desktop.running:
                if child.returncode is None:
                    child.kill()
                    child.wait(3)
    print(json.dumps(result), flush=True)


class ReadinessTests(unittest.TestCase):
    def run_probe(self, mode):
        with tempfile.TemporaryDirectory() as work:
            root = pathlib.Path(work)
            tools = root / "tools"
            tools.mkdir()
            if mode != "missing":
                command = tools / "Xvfb"
                command.write_text("#!" + sys.executable + "\n" + FIXTURE)
                command.chmod(0o755)
            environment = dict(os.environ, PATH=str(tools), TMPDIR=work, XVFB_TEST_ROOT=work, XVFB_TEST_MODE=mode)
            process = subprocess.Popen([sys.executable, "-B", __file__, "--drive"],
                                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                       env=environment, start_new_session=True)
            try:
                out, err = process.communicate(timeout=5 if mode.startswith("stubborn") else 2)
            except subprocess.TimeoutExpired:
                process.terminate()
                try:
                    process.communicate(timeout=7)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.communicate(timeout=2)
                self.fail("Xvfb readiness did not finish")
            finally:
                if process.poll() is None:
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait()
            self.assertEqual(process.returncode, 0, err)
            receipt = json.loads(out)
            self.assertEqual(receipt["descriptors"], 0, receipt)
            self.assertTrue(receipt["owned_reaped"], receipt)
            self.assertTrue(receipt["runtime_removed"], receipt)
            return receipt

    def test_complete_display(self):
        self.assertEqual(self.run_probe("ready")["display"], ":47")

    def test_split_display(self):
        self.assertEqual(self.run_probe("split")["display"], ":47")

    def test_display_zero(self):
        self.assertEqual(self.run_probe("zero")["display"], ":0")

    def test_highest_automatic_display(self):
        self.assertEqual(self.run_probe("max")["display"], ":59535")

    def test_outside_automatic_display_range(self):
        self.assertEqual(self.run_probe("outside").get("error"), "invalid Xvfb display number")

    def test_negative_display(self):
        self.assertEqual(self.run_probe("negative").get("error"), "invalid Xvfb display number")

    def test_eof_without_ready(self):
        self.assertEqual(self.run_probe("exit").get("error"), "Xvfb did not start")

    def test_eof_with_partial_display(self):
        self.assertEqual(self.run_probe("partial-exit").get("error"), "Xvfb did not start")

    def test_silent_display_deadline(self):
        result = self.run_probe("silent")
        self.assertEqual(result["error"], "timed out: Xvfb display number")
        self.assertLess(result["seconds"], 1.5)

    def test_partial_display_deadline(self):
        result = self.run_probe("partial")
        self.assertEqual(result["error"], "timed out: Xvfb display number")
        self.assertLess(result["seconds"], 1.5)

    def test_ready_stubborn_child_reaped(self):
        result = self.run_probe("stubborn-ready")
        self.assertEqual(result["display"], ":47")
        self.assertEqual(result["returncodes"], [-signal.SIGKILL])
        self.assertLess(result["seconds"], 4.5)

    def test_silent_stubborn_child_reaped(self):
        result = self.run_probe("stubborn-silent")
        self.assertEqual(result["error"], "timed out: Xvfb display number")
        self.assertEqual(result["returncodes"], [-signal.SIGKILL])
        self.assertLess(result["seconds"], 4.5)

    def test_malformed_display(self):
        self.assertEqual(self.run_probe("malformed").get("error"), "invalid Xvfb display number")

    def test_oversized_display(self):
        self.assertEqual(self.run_probe("oversized").get("error"), "invalid Xvfb display number")

    def test_trailing_display_payload(self):
        self.assertEqual(self.run_probe("extra").get("error"), "invalid Xvfb display number")

    def test_launch_error_closes_descriptors(self):
        self.assertEqual(self.run_probe("missing")["type"], "FileNotFoundError")


if __name__ == "__main__":
    if sys.argv[1:] == ["--drive"]:
        drive()
    else:
        unittest.main()
