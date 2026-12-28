import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess


TARGETS = ["decoder", "compiler", "runtime", "json", "regex", "date", "vm", "audioPayload", "shader",
           "spelling", "zstandard", "soundFile", "aseprite", "modelPayload", "gltf", "vm-describe"]
SEEDS = [7, 4269, 2**64 - 1]
BATCHES = [(0, 400), (47790, 20)]


def digest(lines):
    return hashlib.sha256("".join(line + "\n" for line in lines).encode()).hexdigest()


def compare(rust, recorded, only=None):
    targets = list(only or TARGETS)
    if any(t not in TARGETS for t in targets):
        print("unknown fuzz target")
        return False
    if "vm" in targets and "vm-describe" not in targets:
        targets.append("vm-describe")
    total = equal = 0
    for target in targets:
        for seed in SEEDS:
            for start, count in BATCHES:
                key = f"{target}:{seed}:{start}:{count}"
                command = [rust, "fuzz-input", target.split("-")[0], str(seed), str(start), str(count)]
                if target == "vm-describe":
                    command.append("--describe")
                output = subprocess.run(command, capture_output=True, timeout=600, check=True)
                lines = output.stdout.decode().splitlines()
                total += count
                if len(lines) == count and recorded.get(key) == digest(lines):
                    equal += count
                else:
                    print(f"{key} differs from the Swift recording ({len(lines)} lines returned)")
    print(f"{equal}/{total} generated inputs in matching batches")
    return total > 0 and equal == total


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("rust", help="the Rust loomc")
    parser.add_argument("--only", help="comma separated targets")
    args = parser.parse_args()
    folder = Path(__file__).resolve().parent
    fixture = json.loads((folder / "fuzz.json").read_bytes())
    vm = (folder.parent / "src/fuzz/vm.rs").read_text()
    declared = int(re.search(r"const SWIFT_BUILTINS: usize = (\d+);", vm).group(1))
    if declared != fixture["builtins"]:
        raise SystemExit("Swift builtin count differs from the recording")
    raise SystemExit(not compare(args.rust, fixture["batches"], args.only.split(",") if args.only else None))
