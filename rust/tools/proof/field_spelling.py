import argparse
import os
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description="Record which words of a text field Swift marks as misspelled after any edits, for rust/spelling/tests/field.rs.")
parser.add_argument("out", type=Path, help="directory for the build products")
parser.add_argument("--check", action="store_true", help="only compare with the recording that is there")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
repo = Path(__file__).resolve().parents[3]
recording = repo / "rust/spelling/tests/fixtures/field.txt"
spelling = (repo / "Sources/LoomUI/Renderer/FieldSpelling.swift").read_text(encoding="utf-8")
start, end = spelling.index("struct FieldSpelling {"), spelling.index("extension Field {")
(out / "FieldSpelling.swift").write_text("import Foundation\n\n" + spelling[start:end], encoding="utf-8")
session = (repo / "Sources/LoomUI/Portable/TextCheckingSession.swift").read_text(encoding="utf-8")
(out / "Session.swift").write_text(session.replace("import LoomGeometry\n", "").replace("public ", ""), encoding="utf-8")
(out / "main.swift").write_text(Path(__file__).with_suffix("").joinpath("driver.swift").read_text(encoding="utf-8"), encoding="utf-8")
program = out / "swift-spelling"
subprocess.run([os.environ.get("SWIFTC", "swiftc"), "-O", "-suppress-warnings", "-module-cache-path", out / "cache", out / "main.swift", out / "Session.swift", out / "FieldSpelling.swift", "-o", program], check=True)
told = subprocess.run([program], capture_output=True, check=True).stdout.decode("utf-8").replace("\r\n", "\n")
if args.check:
    same = recording.read_text(encoding="utf-8") == told
    print("the recording is what Swift says" if same else "Swift says something else than the recording")
    raise SystemExit(0 if same else 1)
recording.parent.mkdir(exist_ok=True)
recording.write_bytes(told.encode("utf-8"))
print(f"{told.count(chr(10))} lines")
