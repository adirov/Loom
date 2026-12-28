import argparse
import os
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description="Record what the right click menu of a text field looks like in Swift, for rust/runtime/tests/edit_menu.rs.")
parser.add_argument("out", type=Path, help="directory for the build products")
parser.add_argument("--check", action="store_true", help="only compare with the recording that is there")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
repo = Path(__file__).resolve().parents[3]
recording = repo / "rust/runtime/tests/fixtures/edit-menu.txt"
menu = (repo / "Sources/LoomUI/Renderer/EditMenu.swift").read_text(encoding="utf-8")
start, end = menu.index("struct EditMenu {"), menu.index("    private var entries: [LoomMenuEntry]")
(out / "EditMenu.swift").write_text("import Foundation\n\n" + menu[start:end] + "}\n", encoding="utf-8")
(out / "main.swift").write_text(Path(__file__).with_suffix("").joinpath("driver.swift").read_text(encoding="utf-8"), encoding="utf-8")
program = out / "swift-menu"
subprocess.run([os.environ.get("SWIFTC", "swiftc"), "-O", "-suppress-warnings", "-module-cache-path", out / "cache", out / "main.swift", out / "EditMenu.swift", repo / "Sources/LoomCore/EditCommand.swift", "-o", program], check=True)
told = subprocess.run([program], capture_output=True, check=True).stdout.decode("utf-8").replace("\r\n", "\n")
if args.check:
    same = recording.read_text(encoding="utf-8") == told
    print("the recording is what Swift says" if same else "Swift says something else than the recording")
    raise SystemExit(0 if same else 1)
recording.write_bytes(told.encode("utf-8"))
print(f"{told.count(chr(10))} lines")
