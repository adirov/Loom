import argparse
import os
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description="Record what Swift tells a screen reader while a page loads and when the app announces something, for rust/runtime/tests/speech.rs.")
parser.add_argument("out", type=Path, help="directory for the build products")
parser.add_argument("--check", action="store_true", help="only compare with the recording that is there")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
repo = Path(__file__).resolve().parents[3]
recording = repo / "rust/runtime/tests/fixtures/speech.txt"
busy = (repo / "Sources/LoomUI/Renderer/BusySpeech.swift").read_text(encoding="utf-8")
told = (repo / "Sources/LoomUI/Renderer/Announcements.swift").read_text(encoding="utf-8")
(out / "BusySpeech.swift").write_text(busy[busy.index("struct BusySpeech {"):busy.index("extension Screen {")], encoding="utf-8")
(out / "Announcements.swift").write_text(told.replace("import LoomCore\n", "").replace("public ", ""), encoding="utf-8")
word = (repo / "Sources/LoomCore/BusyAnnouncement.swift").read_text(encoding="utf-8")
(out / "BusyAnnouncement.swift").write_text(word.replace("public ", ""), encoding="utf-8")
(out / "main.swift").write_text(Path(__file__).with_suffix("").joinpath("driver.swift").read_text(encoding="utf-8"), encoding="utf-8")
program = out / "swift-speech"
sources = [out / name for name in ("main.swift", "BusySpeech.swift", "Announcements.swift", "BusyAnnouncement.swift")]
subprocess.run([os.environ.get("SWIFTC", "swiftc"), "-O", "-suppress-warnings", "-module-cache-path", out / "cache", *sources, "-o", program], check=True)
said = subprocess.run([program], capture_output=True, check=True).stdout.decode("utf-8").replace("\r\n", "\n")
if args.check:
    same = recording.read_text(encoding="utf-8") == said
    print("the recording is what Swift says" if same else "Swift says something else than the recording")
    raise SystemExit(0 if same else 1)
recording.write_bytes(said.encode("utf-8"))
print(f"{said.count(chr(10))} lines")
