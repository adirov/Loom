import argparse
import ctypes
import math
import os
import statistics
import subprocess
import sys
from pathlib import Path

from compare import build_programs, resolve_swift_sources, split_lines

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from bench_time import measure


def run_with_peak_rss(cmd: list[str]) -> tuple[str, int]:
    if os.name == "nt":
        from ctypes import wintypes

        class ProcessMemoryCounters(ctypes.Structure):
            _fields_ = [
                ("cb", wintypes.DWORD),
                ("PageFaultCount", wintypes.DWORD),
                ("PeakWorkingSetSize", ctypes.c_size_t),
                ("WorkingSetSize", ctypes.c_size_t),
                ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t),
                ("PeakPagefileUsage", ctypes.c_size_t),
            ]

        get_mem = ctypes.windll.kernel32.K32GetProcessMemoryInfo
        get_mem.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
        get_mem.restype = wintypes.BOOL

        with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
            stdout, stderr = proc.communicate()
            if proc.returncode != 0:
                raise RuntimeError(
                    f"Command failed ({proc.returncode}): {' '.join(cmd)}\n{stderr.decode('utf-8', errors='replace')}"
                )
            counters = ProcessMemoryCounters()
            counters.cb = ctypes.sizeof(ProcessMemoryCounters)
            if not get_mem(int(proc._handle), ctypes.byref(counters), counters.cb):
                raise ctypes.WinError()
            return stdout.decode("utf-8"), int(counters.PeakWorkingSetSize)

    stdout, _, peak = measure(*cmd)
    return stdout, peak


def parse_timing(output: str) -> tuple[dict[str, float], tuple[int, ...]]:
    keys = ("read", "accepts", "suggestions")
    rows = [line.split() for line in output.splitlines() if line.strip()]
    fields = {name: values for name, *values in rows}
    if len(rows) != 4 or any(len(fields.get(key, ())) != 1 for key in keys) or len(fields.get("counts", ())) != 5:
        raise RuntimeError(f"Expected three timings and five counts:\n{output}")
    try:
        times = {key: float(fields[key][0]) for key in keys}
        counts = tuple(map(int, fields["counts"]))
    except ValueError as error:
        raise RuntimeError(f"Invalid timing output:\n{output}") from error
    if not all(math.isfinite(value) and value >= 0 for value in times.values()):
        raise RuntimeError(f"Invalid timings: {times}")
    if min(counts) < 0 or counts[1:3] != counts[3:]:
        raise RuntimeError(f"Invalid counts for a single run: {counts}")
    return times, counts


def format_ms(seconds: float) -> str:
    return f"{seconds * 1000.0:.1f} ms"


def format_mib(rss_bytes: float) -> str:
    return f"{rss_bytes / (1024.0 * 1024.0):.1f} MiB"


def format_ratio(numerator: float, denominator: float, suffix: str = "x") -> str:
    if denominator <= 0.0:
        return "-"
    return f"{numerator / denominator:.2f}{suffix}"


def main() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")
    crate = Path(__file__).resolve().parent
    root = crate.parents[1]
    parser = argparse.ArgumentParser(description="Benchmark Rust vs Swift LoomSpelling in Release.")
    parser.add_argument("out", type=Path, help="directory for build products and generated heavy fixture")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--fixtures", type=Path, help="directory containing heavy.aff, heavy.dic, heavy.*.words")
    parser.add_argument("--swift-sources", type=Path)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")

    out = args.out.resolve()
    swift_sources = resolve_swift_sources(root, out, args.swift_sources)
    swift_program, rust_program = build_programs(crate, root, out, swift_sources)

    heavy_dir = args.fixtures.resolve() if args.fixtures else out / "heavy"
    aff = heavy_dir / "heavy.aff"
    dic = heavy_dir / "heavy.dic"
    accepts_words = heavy_dir / "heavy.accepts.words"
    suggest_words = heavy_dir / "heavy.suggest.words"
    if not (aff.is_file() and dic.is_file() and accepts_words.is_file() and suggest_words.is_file()):
        subprocess.run(
            [sys.executable, str(crate / "make-fixtures.py"), "--heavy-only", "--out", str(heavy_dir)],
            check=True,
        )

    time_args = ["--time", str(aff), str(dic), str(accepts_words), str(suggest_words), "1"]
    swift_times: dict[str, list[float]] = {"read": [], "accepts": [], "suggestions": []}
    rust_times: dict[str, list[float]] = {"read": [], "accepts": [], "suggestions": []}
    swift_peaks: list[int] = []
    rust_peaks: list[int] = []
    expected_counts: tuple[int, ...] | None = None

    for _ in range(args.runs):
        swift_out, swift_peak = run_with_peak_rss([str(swift_program), *time_args])
        s_times, s_counts = parse_timing(swift_out)
        rust_out, rust_peak = run_with_peak_rss([str(rust_program), *time_args])
        r_times, r_counts = parse_timing(rust_out)
        if s_counts != r_counts:
            print(f"count mismatch: swift={s_counts} rust={r_counts}", file=sys.stderr)
            return 1
        if expected_counts is None:
            expected_counts = s_counts
        elif expected_counts != s_counts:
            print(f"unstable counts: {expected_counts} vs {s_counts}", file=sys.stderr)
            return 1
        for key in ("read", "accepts", "suggestions"):
            swift_times[key].append(s_times[key])
            rust_times[key].append(r_times[key])
        swift_peaks.append(swift_peak)
        rust_peaks.append(rust_peak)

    assert expected_counts is not None
    accepts_count = len(split_lines(accepts_words.read_bytes()))
    suggest_count = len(split_lines(suggest_words.read_bytes()))
    rows = [
        ("read", f"Read ({expected_counts[0]:,} entries)"),
        ("accepts", f"Accepts ({accepts_count:,} words)"),
        ("suggestions", f"Suggestions ({suggest_count:,} wrong words)"),
    ]
    print("| Benchmark | Swift median | Swift worst | Rust median | Rust worst | Speedup |")
    print("|---|---:|---:|---:|---:|---:|")
    for key, label in rows:
        s_med = statistics.median(swift_times[key])
        s_max = max(swift_times[key])
        r_med = statistics.median(rust_times[key])
        r_max = max(rust_times[key])
        print(
            f"| {label} | {format_ms(s_med)} | {format_ms(s_max)} | "
            f"{format_ms(r_med)} | {format_ms(r_max)} | {format_ratio(s_med, r_med)} |"
        )
    s_rss_med = statistics.median(swift_peaks)
    s_rss_max = max(swift_peaks)
    r_rss_med = statistics.median(rust_peaks)
    r_rss_max = max(rust_peaks)
    print(
        f"| Peak memory (RSS) | {format_mib(s_rss_med)} | {format_mib(s_rss_max)} | "
        f"{format_mib(r_rss_med)} | {format_mib(r_rss_max)} | "
        f"{format_ratio(s_rss_med, r_rss_med, 'x less')} |"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
