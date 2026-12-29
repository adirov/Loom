import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from corpus import OUT, uses_telegram


def prepare(swift, row, directory, profile):
    env = dict(os.environ, TZ="UTC", LC_ALL="C")
    if sys.platform.startswith("linux"):
        env["LOOM_PROOF_TEXT_MEASURE_FALLBACK"] = "1"
    source = Path(row["page"])
    if uses_telegram(source, Path(row["bundle"]), profile):
        env["LOOM_PROOF_PROFILE"] = str(profile)
    with tempfile.TemporaryDirectory(dir=directory) as temporary:
        staged = Path(temporary)
        hosts = staged / "hosts"
        hosts.write_bytes(b"")
        steps = staged / "steps.tmp"
        with tempfile.TemporaryFile(dir=staged) as stream:
            subprocess.run([swift, "project", row["bundle"], hosts], stdout=stream,
                           stderr=subprocess.PIPE, check=True, timeout=240, env=env)
            stream.seek(0)
            with gzip.open(steps, "wb", compresslevel=1) as compressed:
                shutil.copyfileobj(stream, compressed)
        hosts.replace(directory / "hosts")
        steps.replace(directory / "steps.gz")


def host_environment(swift, bundle, directory, strings=None):
    env = dict(os.environ, TZ="UTC", LC_ALL="C")
    env.setdefault("LOOM_PROOF_LOCALE_HOST", str(swift.resolve()))
    if strings:
        env["LOOM_PROOF_STRINGS"] = str(strings)
    mock = bundle / "page.mock.json"
    if mock.exists():
        data = json.loads(mock.read_text(encoding="utf-8"))
        state = data.get("state", {}) if isinstance(data, dict) else {}
        rows = state.get("chats") if isinstance(state, dict) else None
        titles = sorted({r["title"] for r in (rows or []) if isinstance(r, dict)
                         and isinstance(r.get("title"), str) and not r["title"].isascii()})
        if titles:
            path = directory / "titles.json"
            path.write_text(json.dumps(titles))
            with (directory / "clusters").open("wb") as out:
                subprocess.run([swift, "clusters", path], stdout=out, check=True)
            env["LOOM_PROOF_CLUSTERS"] = str(directory / "clusters")
    return env


def compare(rust, directory, result, env):
    with gzip.open(directory / "steps.gz", "rb") as archive, tempfile.TemporaryFile(dir=directory) as stream:
        shutil.copyfileobj(archive, stream)
        stream.seek(0)
        checked = subprocess.run([rust, result["bundle"], "project", directory / "hosts"],
                                 stdin=stream, capture_output=True, timeout=240, env=env)
    fields = checked.stdout.decode().rstrip("\n").split("\t", 8)
    if len(fields) not in (7, 9):
        raise ValueError(checked.stderr.decode(errors="replace")[-500:] or "missing projection")
    counts = dict(zip(("steps", "state", "frame", "display", "access", "calls"), map(int, fields[:6])))
    result.update(counts)
    result["same"] = checked.returncode == 0 and len(set(counts.values())) == 1 and counts["steps"] > 0
    if len(fields) == 9:
        result.update(step=int(fields[6]), channel=fields[7], issue=fields[8])
    elif not result["same"]:
        raise ValueError("incomplete result")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest", type=Path, default=OUT / "proof/all/results.jsonl")
    parser.add_argument("--swift", type=Path, default=OUT / "swift/release/loom-runtime-record")
    parser.add_argument("--rust", type=Path, default=OUT / "rust/release/examples/proof-session")
    parser.add_argument("--locale-host", type=Path, help="native formatter executable for this platform")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--prepare-only", action="store_true")
    modes.add_argument("--prepared", action="store_true")
    args = parser.parse_args()
    if args.locale_host:
        os.environ["LOOM_PROOF_LOCALE_HOST"] = str(args.locale_host.resolve(strict=True))
    folder = args.manifest.parent
    rows = [r for r in map(json.loads, args.manifest.read_text().splitlines()) if r["recorded"]]
    if not rows:
        parser.error("the manifest contains no recorded pages")
    cache = folder / "projection"
    cache.mkdir(exist_ok=True)

    profile = folder / "telegram/profile"
    strings = cache / "strings"
    if profile.exists() and (not args.prepared or not strings.is_file()):
        with tempfile.TemporaryDirectory(dir=cache) as scratch:
            pending_strings = Path(scratch) / "strings"
            with pending_strings.open("wb") as output:
                subprocess.run([args.swift, "strings", profile / "Localizable.strings"], stdout=output, check=True)
            pending_strings.replace(strings)

    def check(row):
        directory = cache / Path(row["bundle"]).name
        directory.mkdir(exist_ok=True)
        result = dict(page=row["page"], bundle=row["bundle"], same=False)
        try:
            if not args.prepared:
                prepare(args.swift, row, directory, folder / "telegram/profile")
            if not args.prepare_only:
                source = Path(row["page"])
                localized = uses_telegram(source, Path(row["bundle"]), profile)
                env = host_environment(args.swift, Path(row["bundle"]), directory, strings if localized else None)
                compare(args.rust, directory, result, env)
        except (subprocess.SubprocessError, OSError, ValueError) as error:
            message = getattr(error, "stderr", None)
            result["error"] = message.decode(errors="replace")[-600:] if message else str(error)
        return result

    target = cache / ("prepared.jsonl" if args.prepare_only else "results.jsonl")
    pending = target.with_suffix(".tmp")
    with ThreadPoolExecutor(max_workers=2) as workers, pending.open("w") as output:
        same = errors = 0
        for row in workers.map(check, rows):
            print(json.dumps(row), file=output, flush=True)
            if "error" in row:
                print(row["page"], row["error"][:200], flush=True)
                errors += 1
            elif "issue" in row:
                print(row["page"], "step", row["step"], row["channel"], row["issue"])
            same += row["same"]
    pending.replace(target)
    if args.prepare_only:
        return int(errors != 0)
    print(f"{same} of {len(rows)} pages the same")
    return int(same != len(rows))


if __name__ == "__main__":
    raise SystemExit(main())
