import argparse
import math
import os
import random
import re
import shutil
import statistics
import struct
import subprocess
import tempfile
from pathlib import Path

parser = argparse.ArgumentParser(description="Make one minute of synthetic stereo sound in every format, decode it with Swift and Rust in turns on one core, print the medians.")
parser.add_argument("out", type=Path, help="directory for build products and the sound files")
parser.add_argument("--runs", type=int, default=3, help="rounds of Swift and Rust in turns")
parser.add_argument("--repeats", type=int, default=7, help="decodings of one file in one program run")
parser.add_argument("--seconds", type=int, default=60)
parser.add_argument("--core", default=str(max(os.sched_getaffinity(0))), help="core for taskset")
parser.add_argument("--only", help="regular expression for the names of the files")
parser.add_argument("--swift-tree", type=Path, help="archived Loom checkout containing the original Swift audio readers")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
if args.swift_tree:
    sources = args.swift_tree.resolve() / "Sources"
else:
    sources = out / "Sources"
    archive = out / "reference.tar"
    subprocess.run(["git", "-C", crate, "archive", "-o", archive, "e076e528c", "Sources/LoomAudioPayload", "Sources/LoomWireBytes/WireBytes.swift"], check=True)
    subprocess.run(["tar", "-xf", archive, "-C", out], check=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
swiftc = os.environ.get("SWIFTC", "swiftc")
module, obj, swift_program = out / "LoomWireBytes.swiftmodule", out / "wire.o", out / "swift-bench"
rust_program = out / "target" / "release" / "examples" / "audio_bench"
flags = ["-O", "-wmo", "-package-name", "Loom", "-module-cache-path", str(out / "modules")]
subprocess.run([swiftc, *flags, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", "LoomWireBytes",
                "-emit-module-path", module, sources / "LoomWireBytes" / "WireBytes.swift", "-o", obj], check=True, cwd=out)
(out / "main.swift").write_text((crate / "bench.swift").read_text())
subprocess.run([swiftc, *flags, "-I", out, *sorted((sources / "LoomAudioPayload").glob("*.swift")), out / "main.swift", obj, "-o", swift_program],
               check=True, cwd=out)
subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--example", "audio_bench"], env=env, check=True)

rate, frames = 44100, 44100 * args.seconds
sounds = out / f"sounds-{frames}"
sounds.mkdir(exist_ok=True)


def tone(rng):
    return [[0.6 * math.sin(2 * math.pi * (440 + 220 * channel) * n / rate) + 0.2 * math.sin(2 * math.pi * 1320 * n / rate) for n in range(frames)] for channel in range(2)]


def noise(rng):
    return [[rng.uniform(-0.5, 0.5) for _ in range(frames)] for _ in range(2)]


def speech(rng):
    result = []
    for channel in range(2):
        samples, phase, level = [], 0.0, 0.0
        for n in range(frames):
            if n % 2205 == 0:
                level = rng.choice([0.0, 0.3, 0.5, 0.7])
                pitch = rng.uniform(90, 260)
            phase += 2 * math.pi * pitch / rate
            voiced = sum(math.sin(phase * k) / k for k in (1, 2, 3, 4, 5))
            samples.append(level * (0.25 * voiced + 0.04 * rng.uniform(-1, 1)))
        result.append(samples)
    return result


def silence(rng):
    return [[0.0] * frames for _ in range(2)]


def write_wave(path, channels):
    data = bytearray()
    for n in range(frames):
        for channel in channels:
            data += struct.pack("<h", max(-32768, min(32767, round(channel[n] * 32767))))
    path.write_bytes(b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 2, rate, rate * 4, 4, 16) + b"data" + struct.pack("<I", len(data)) + data)


def cache_sound(path, generate):
    if path.exists():
        return
    with tempfile.TemporaryDirectory(dir=path.parent) as directory:
        staged = Path(directory) / path.name
        generate(staged)
        staged.replace(path)


formats = {
    "WAV 16 bit": ("wav", ["-c:a", "pcm_s16le"]),
    "AIFF 16 bit": ("aiff", ["-c:a", "pcm_s16be"]),
    "CAF 16 bit": ("caf", ["-c:a", "pcm_s16be"]),
    "FLAC": ("flac", ["-c:a", "flac", "-compression_level", "5"]),
    "ALAC in M4A": ("m4a", ["-c:a", "alac"]),
    "AAC in M4A": ("m4a", ["-c:a", "aac", "-b:a", "128k"]),
    "AAC ADTS": ("aac", ["-c:a", "aac", "-b:a", "128k"]),
    "MP3": ("mp3", ["-c:a", "libmp3lame", "-b:a", "192k"]),
    "Ogg Vorbis": ("ogg", ["-c:a", "libvorbis", "-q:a", "5"]),
}
files = {}
for signal, make in (("tones", tone), ("noise", noise), ("speech-like", speech), ("silence", silence)):
    source = sounds / f"{signal}.wav"
    cache_sound(source, lambda path: write_wave(path, make(random.Random(360))))
    for name, (extension, codec) in formats.items():
        if args.only and not re.search(args.only, f"{name} {signal}"):
            continue
        target = sounds / f"{signal}-{name.replace(' ', '-')}.{extension}"
        cache_sound(target, lambda path: subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", source, *codec, path], check=True))
        files[(name, signal)] = target


def run(program, path):
    done = subprocess.run(["taskset", "-c", args.core, program, path, str(args.repeats)], capture_output=True, text=True, check=True)
    return {key: float(value) for key, value in re.findall(r"(median|best|worst|peak) ([\d.]+)", done.stdout)}


results = {key: {"swift": [], "rust": []} for key in files}
for _ in range(args.runs):
    if Path("/proc/loadavg").exists():
        print("load", Path("/proc/loadavg").read_text().strip(), flush=True)
    for key, path in files.items():
        results[key]["swift"].append(run(swift_program, path))
        results[key]["rust"].append(run(rust_program, path))


def middle(key, system, field):
    return statistics.median(run[field] for run in results[key][system])


print("| file | size MB | Swift median ms | Swift worst ms | Swift peak MB | Rust median ms | Rust worst ms | Rust peak MB | times faster (median) |")
print("|---|---|---|---|---|---|---|---|---|")
for (name, signal), path in files.items():
    key = (name, signal)
    swift, rust = middle(key, "swift", "median"), middle(key, "rust", "median")
    print(f"| {name}, {signal} | {path.stat().st_size / 1048576:.1f} | {swift:.1f} | {middle(key, 'swift', 'worst'):.1f} | {middle(key, 'swift', 'peak'):.1f} | "
          f"{rust:.1f} | {middle(key, 'rust', 'worst'):.1f} | {middle(key, 'rust', 'peak'):.1f} | {swift / rust:.2f} |")
