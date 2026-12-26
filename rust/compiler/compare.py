import argparse
import concurrent.futures
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from corpus import generated, standalone


def screens(repo):
    paths = (repo / "packages").glob
    return sorted(p.resolve() for pattern in ("*/Sources/Loom/*.loom", "*/Sources/*/Loom/*.loom")
                  for p in paths(pattern) if not p.name.endswith((".test.loom", ".mock.loom")))


def reference(swift, output, inputs, host):
    output.mkdir()
    if host:
        subprocess.run([swift, "export-profile", output / "profile", "--host-prelude"], check=True)

    def run(pair):
        index, path = pair
        target = output / str(index)
        args = [swift, path, "-o", target.with_suffix(".loomb")]
        if host:
            args.append("--host-prelude")
        proc = subprocess.run(args, capture_output=True, timeout=60)
        if proc.returncode not in (0, 1) or (proc.returncode == 0) != target.with_suffix(".loomb").is_file():
            raise RuntimeError(f"{path}: invalid Swift result {proc.returncode}: {proc.stderr!r}")
        target.with_suffix(".stderr").write_bytes(proc.stderr)

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as workers:
        list(workers.map(run, enumerate(inputs)))


def compare(swift, rust, inputs):
    matches = 0
    swift_outputs = 0
    identical_errors = 0
    failures = []
    for index, path in enumerate(inputs):
        a, b = swift / str(index), rust / str(index)
        left, right = a.with_suffix(".loomb"), b.with_suffix(".loomb")
        equal = left.is_file() and right.is_file() and left.read_bytes() == right.read_bytes()
        matches += int(equal)
        swift_outputs += int(left.exists())
        differences = []
        if not equal and (left.exists() or right.exists()):
            differences.append("bytecode")
        if a.with_suffix(".stderr").read_bytes() != b.with_suffix(".stderr").read_bytes():
            differences.append("diagnostics")
        if not left.exists() and not right.exists() and not differences:
            identical_errors += 1
        if differences:
            failures.append({"index": index, "path": str(path), "differences": differences})
    return {"inputs": len(inputs), "swift_outputs": swift_outputs, "same_bytes": matches,
            "identical_errors": identical_errors, "failures": failures}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--swift", required=True, type=Path)
    parser.add_argument("--rust", required=True, type=Path)
    parser.add_argument("--telegram", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--generated", action="store_true")
    parser.add_argument("--standalone", action="store_true")
    parser.add_argument("paths", type=Path, nargs="*")
    args = parser.parse_args()
    paths = [p.resolve() for p in args.paths] or (screens(args.telegram) if args.telegram else [])
    if args.standalone:
        if args.telegram:
            parser.error("--standalone uses an engine-only profile")
        paths.extend(standalone(Path(__file__).resolve().parents[2]))
    if (not paths and not args.generated) or any("\n" in str(p) for p in paths):
        parser.error("supply source files or --telegram <checkout>")
    with tempfile.TemporaryDirectory() as temporary:
        out = args.out or Path(temporary)
        if args.out:
            out.mkdir()
        if args.generated:
            paths.extend(generated(out / "generated"))
        (out / "inputs.json").write_text(json.dumps([str(p) for p in paths]))
        swift, rust = out / "swift", out / "rust"
        reference(args.swift, swift, paths, args.telegram)
        modules = args.telegram / "packages/LoomTelegram/Sources/LoomTelegram/Resources/modules" if args.telegram else "-"
        command = [args.rust, rust, swift / "profile" if args.telegram else "-", modules]
        subprocess.run(command, input="".join(f"{p}\n" for p in paths).encode(), check=True, timeout=60 * len(paths))
        result = compare(swift, rust, paths)
        (out / "result.json").write_text(json.dumps(result, indent=2))
        print(f"{result['same_bytes']}/{len(paths)} identical binaries, {len(result['failures'])} differences")
        for failure in result["failures"][:10]:
            print(failure)
        return int(bool(result["failures"]))


if __name__ == "__main__":
    sys.exit(main())
