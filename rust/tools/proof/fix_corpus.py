import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


def contents(root):
    files = {}
    for path in root.rglob("*"):
        if path.is_file():
            with path.open("rb") as stream:
                files[path.relative_to(root)] = hashlib.file_digest(stream, "sha256").digest()
    return files


def run(binary, baseline, work, flags):
    shutil.copytree(baseline, work)
    try:
        p = subprocess.run([binary, "check", work, "--fix", *flags], capture_output=True, timeout=240)
        return (p.returncode, p.stdout, p.stderr), contents(work)
    finally:
        shutil.rmtree(work)


def compare(swift, rust, repo, manifest):
    screens = [Path(name).resolve() for name in manifest.read_text().splitlines()]
    if not screens:
        raise SystemExit(f"{manifest}: empty screen manifest")
    for screen in screens:
        if not screen.is_relative_to(repo) or not screen.is_file() or not screen.name.endswith((".loom", ".mock.json")):
            raise SystemExit(f"{screen}: expected a Loom source in {repo}")
        parts = screen.relative_to(repo).parts
        if any(name.startswith(".") or name.endswith(".loomb") or name in {"submodules", "third-party", "node_modules"}
               for name in parts):
            raise SystemExit(f"{screen}: excluded from the comparison")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory).resolve()
        baseline, work = root / "baseline", root / "screens"
        folders = {screen.parent for screen in screens}
        for folder in sorted(folders):
            if not folders.isdisjoint(folder.parents):
                continue
            destination = baseline / folder.relative_to(repo)
            shutil.copytree(folder, destination, ignore=shutil.ignore_patterns("*.loomb"))
        original = contents(baseline)
        equal = True
        for flags in ([], ["--json"]):
            a, b = [run(program, baseline, work, flags) for program in (swift, rust)]
            changed = sum(original.get(path) != data for path, data in a[1].items())
            print(f"{len(screens)} screens, {len(a[1])} files, {changed} Swift-modified files, "
                  f"flags={flags}, transcript equal={a[0] == b[0]}, files equal={a[1] == b[1]}")
            if flags and a[0] != b[0]:
                left, right = [json.loads(response[1]) for response in (a[0], b[0])]
                for key in sorted(left.keys() | right.keys()):
                    if left.get(key) != right.get(key):
                        print("different JSON field", key)
                left_issues, right_issues = left.get("issues", []), right.get("issues", [])
                for x, y in zip(left_issues, right_issues):
                    if x != y:
                        print("first different issue", x, y)
                        break
                if left == right:
                    i = next((i for i, (x, y) in enumerate(zip(a[0][1], b[0][1])) if x != y), 0)
                    print("first different byte", i, a[0][1][i:i+100], b[0][1][i:i+100])
            equal &= a == b
        return equal


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("swift")
    parser.add_argument("rust")
    parser.add_argument("repo", type=Path)
    parser.add_argument("manifest", type=Path, help="one source path per line, absolute or relative to the working directory")
    args = parser.parse_args()
    raise SystemExit(not compare(args.swift, args.rust, args.repo.resolve(), args.manifest))
