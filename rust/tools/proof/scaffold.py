import argparse
import shutil
import subprocess
import tempfile
from pathlib import Path


def compare(swift, rust):
    cases = [[], ["screen"], ["plugin", "3d-card"], ["plugin"], ["component", "v-stack"],
             ["screen", "screens/demo.card.loom"], ["screen", "card.test.loom"],
             ["screen", ".hidden"], ["screen", "components"], ["screen", "two..dots"],
             ["component", "text"], ["component", "status-label"], ["component", "_-"],
             ["component", "n/first.loom"], ["plugin", "9.2.test"], ["screen", "a" * 97], ["other"]]
    equal = total = 0
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve() / "demo"
        cases.extend([["screen", str(root / "current.loom")], ["component", str(root / "nested" / "card")],
                      ["screen", "skipped/../card.loom"]])
        def run(program, args):
            root.mkdir()
            output = []
            for _ in range(2):
                p = subprocess.run([program, "new", *args], cwd=root, capture_output=True, timeout=60)
                files = {str(f.relative_to(root)):f.read_bytes() for f in root.rglob("*") if f.is_file()}
                output.append((p.returncode,p.stdout,p.stderr,files))
            shutil.rmtree(root)
            return output
        for case in cases:
            for flags in ([], ["--json"]):
                a,b = [run(program.resolve(), case + flags) for program in (swift,rust)]
                for i,(x,y) in enumerate(zip(a,b)):
                    total += 1
                    equal += x == y
                    if x != y:
                        print(case, flags, i, [name for name,left,right in zip(("code","stdout","stderr","files"),x,y) if left != right])
    print(f"{equal}/{total} identical scaffold transcripts and outputs")
    return equal == total


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("swift",type=Path)
    p.add_argument("rust",type=Path)
    raise SystemExit(not compare(**vars(p.parse_args())))
