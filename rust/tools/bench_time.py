import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time


def check_status(program, returncode, stderr):
    if returncode:
        error = stderr.decode(errors="replace").strip()
        raise SystemExit(f"{program} exited with status {returncode}\n{error}".rstrip())


def run(timer, program, args, stream, env):
    start = time.perf_counter()
    result = subprocess.run([*timer, program, *args], input=stream, capture_output=True, env=env)
    wall = time.perf_counter() - start
    check_status(program, result.returncode, result.stderr)
    return result, wall


def measure_windows(program, args, stream, env):
    from process_memory import windows_memory_counters

    start = time.perf_counter()
    with subprocess.Popen([program, *args], stdin=subprocess.PIPE if stream is not None else None,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env) as process:
        try:
            stdout, stderr = process.communicate(stream)
        except BaseException:
            process.kill()
            process.wait()
            raise
        wall = time.perf_counter() - start
        check_status(program, process.returncode, stderr)
        peak = windows_memory_counters(process.pid).PeakWorkingSetSize
    return stdout, stderr, str(wall), peak


def measure_bytes(program, *args, stream=None, env=None, high_resolution=False):
    env = {**os.environ, **(env or {}), "LC_ALL": "C"}
    if sys.platform == "win32":
        return measure_windows(program, args, stream, env)
    if sys.platform == "linux":
        timer = shutil.which("time")
        if not timer:
            raise SystemExit("Install GNU time to measure elapsed time and peak RSS on Linux.")
        with tempfile.TemporaryDirectory() as folder:
            report = Path(folder) / "time"
            result, wall = run([timer, "-f", "%e %M", "-o", str(report), "--"], program, args, stream, env)
            seconds, kib = report.read_text(encoding="ascii").split()
        return result.stdout, result.stderr, str(wall) if high_resolution else seconds, int(kib) * 1024

    result, wall = run(["/usr/bin/time", "-l"], program, args, stream, env)
    reports = list(re.finditer(rb"[ \t]*(\d+\.\d+) real\b", result.stderr))
    if not reports:
        raise SystemExit(f"Missing elapsed time for {program}")
    elapsed = reports[-1]
    peak = re.search(rb"(\d+)\s+maximum resident set size", result.stderr[elapsed.end():])
    if not peak:
        raise SystemExit(f"Missing peak RSS for {program}")
    seconds = str(wall) if high_resolution else elapsed[1].decode()
    return result.stdout, result.stderr[:elapsed.start()], seconds, int(peak[1])


def measure(program, *args):
    output, _, seconds, peak = measure_bytes(program, *args)
    return output.decode(), seconds, peak
