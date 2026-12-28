import argparse
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
import tempfile
import threading

from corpus import OUT, ROOT
from replay import host_environment

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
from process_memory import windows_resident_bytes

OPEN_TIMEOUT = 60


def resident_bytes(pid):
    if os.name == "nt":
        return windows_resident_bytes(pid)
    return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)])) * 1024


def measure_rust(rust, bundle, env):
    command = [rust, bundle, "measure", bundle / "hosts", bundle / "projection"]
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=env) as process:
        try:
            expired = threading.Event()

            def stop():
                expired.set()
                process.kill()

            timer = threading.Timer(OPEN_TIMEOUT, stop)
            timer.start()
            try:
                opened = process.stdout.readline().strip()
            finally:
                timer.cancel()
                timer.join()
            if expired.is_set():
                raise subprocess.TimeoutExpired(command, OPEN_TIMEOUT)
            if not opened:
                raise RuntimeError("Rust could not open the list")
            rss = resident_bytes(process.pid)
            remaining, _ = process.communicate("\n", timeout=60)
        except BaseException:
            process.kill()
            process.wait()
            raise
        if process.returncode:
            raise RuntimeError("Rust benchmark failed")
        return [opened + f"\t{rss}"] + [line + "\t0" for line in remaining.splitlines()]


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--recorder", type=Path, default=OUT / "swift/release/loom-runtime-record")
    parser.add_argument("--bundles", type=Path, default=OUT / "proof/bench")
    parser.add_argument("--prepared", action="store_true")
    parser.add_argument("--rust", type=Path)
    args = parser.parse_args()
    os.environ.update(TZ="UTC", LC_ALL="C")
    folder = args.bundles
    folder.mkdir(parents=True, exist_ok=True)
    if not args.prepared:
        sources = folder / "sources"
        subprocess.run([args.recorder, "generate", sources], check=True)
        scene = ROOT / "Benchmarks/LoomLayoutBench/Scenes/Scenarios"
        for name in ("chatlist-live.loom", "kit.loom"):
            (sources / name).write_bytes((scene / name).read_bytes())
        pages = {"list": sources / "chatlist-live.loom", "game": sources / "gallery/g3d-lighting/page.loom"}
        for key, page in pages.items():
            subprocess.run([args.recorder, "prepare", page, folder / key], check=True)

    if args.rust:
        bundle = folder / "list"
        with tempfile.TemporaryDirectory(dir=bundle) as temporary:
            staged = Path(temporary)
            hosts = staged / "hosts"
            hosts.write_bytes(b"")
            projection = staged / "projection"
            with projection.open("wb") as out:
                subprocess.run([args.recorder, "project", bundle, hosts], stdout=out, check=True)
            hosts.replace(bundle / "hosts")
            projection.replace(bundle / "projection")
        env = host_environment(args.recorder, bundle, bundle)

    expected_operations = {
        "list": {"open default", "update", "scrollIfPresent", "idle"},
        "game": {"frame"},
    }
    samples: dict[str, list[float]] = {}
    for run in range(1, 6):
        for page in (("list",) if args.rust else ("list", "game")):
            if args.rust:
                rows = measure_rust(args.rust, bundle, env)
            else:
                rows = subprocess.check_output([args.recorder, "bench", folder / page], text=True).splitlines()
            expected = expected_operations[page]
            observations: dict[str, tuple[str, str]] = {}
            for row in rows:
                _, op, duration, rss = row.split("\t")
                if op not in expected:
                    continue
                if op in observations:
                    raise ValueError(f"{page} run {run}: duplicate operation {op!r}")
                observations[op] = (duration, rss)
            missing = expected - observations.keys()
            if missing:
                raise ValueError(
                    f"{page} run {run}: missing operations: {', '.join(sorted(missing))}"
                )
            for op, (duration, rss) in observations.items():
                if page == "list" and op == "open default":
                    samples.setdefault("open page RSS (MiB)", []).append(int(rss) / 1048576)
                samples.setdefault(page + " " + op + " (ms)", []).append(int(duration) / 1e6)
    for name, values in samples.items():
        print(f"{name}: {median(values):.4f} [{min(values):.4f}, {max(values):.4f}]")
    (folder / ("rust-samples.json" if args.rust else "samples.json")).write_text(json.dumps(samples, indent=2) + "\n")


if __name__ == "__main__":
    main()
