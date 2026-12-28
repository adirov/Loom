import argparse
import json
import subprocess
import sys
from pathlib import Path


def result(program, args):
    process = subprocess.run([program, "check", *args], capture_output=True, timeout=120)
    return process.returncode, process.stdout, process.stderr


def compare(swift, rust, paths, output):
    paths = list(paths)
    if not paths or any(not path.strip() for path in paths):
        raise SystemExit("check manifest must contain at least one path and no blank lines")
    equal = 0
    total = 0
    with output.open("w") as different:
        for path in paths:
            for args in ([path], [path, "--json"], [path, "--fix", "--dry-run"], [path, "--fix", "--dry-run", "--json"]):
                left = result(swift, args)
                right = result(rust, args)
                total += 1
                if left == right:
                    equal += 1
                else:
                    different.write(json.dumps({"args": args, "swift": [left[0], *[s.decode(errors="replace") for s in left[1:]]],
                                                "rust": [right[0], *[s.decode(errors="replace") for s in right[1:]]]}) + "\n")
    print(f"{equal}/{total} check transcripts equal")
    return equal == total


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("swift")
    parser.add_argument("rust")
    parser.add_argument("manifest", type=Path)
    parser.add_argument("differences", type=Path)
    args = parser.parse_args()
    sys.exit(not compare(args.swift, args.rust, args.manifest.read_text().splitlines(), args.differences))
