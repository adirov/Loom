import argparse
import io
import os
import random
import re
import statistics
import struct
import subprocess
import tarfile
import zlib
from pathlib import Path

parser = argparse.ArgumentParser(description="Generate Aseprite files and compare the original Swift implementation and current Rust on one core: parse, compose every frame, and build the sprite sheet.")
parser.add_argument("out", type=Path, help="directory for build products and the sprite files")
parser.add_argument("--runs", type=int, default=3, help="rounds of Swift and Rust in turns")
parser.add_argument("--repeats", type=int, default=5, help="repetitions of one stage in one program run")
parser.add_argument("--core", default=str(min(os.sched_getaffinity(0))), help="core for taskset")
parser.add_argument("--only", help="regular expression for the names of the files")
parser.add_argument("--before", type=Path, help="a bench program built from the code before the change: it is run in turns as a third system")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
swift_reference = "d190a4e6e413d63fc66375c9331dc7fefa5fc6b2"
swift_modules = (
    ("LoomWireBytes", ["ByteWords.swift", "LoomInflater.swift", "WireBytes.swift"]),
    ("LoomGame", ["Sprites.swift", "PixelArt.swift"]),
)
archive = subprocess.run(
    ["git", "archive", swift_reference, "Sources/LoomAsepriteImport",
     *(f"Sources/{module}/{name}" for module, names in swift_modules for name in names)],
    cwd=crate.parents[1], capture_output=True,
)
if archive.returncode:
    parser.exit(1, f"Could not archive Swift reference {swift_reference}. "
                   f"Fetch this revision if it is missing.\n{archive.stderr.decode(errors='replace')}")
with tarfile.open(fileobj=io.BytesIO(archive.stdout)) as source_archive:
    source_archive.extractall(out / "swift-reference", filter="data")
sources = out / "swift-reference" / "Sources"
print(f"Swift reference {swift_reference}", flush=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
swiftc = os.environ.get("SWIFTC", "swiftc")
swift_program = out / "swift-bench"
rust_program = out / "target" / "release" / "examples" / "bench"
flags = ["-O", "-wmo", "-package-name", "Loom", "-module-cache-path", str(out / "modules")]
objects = []
for module, names in swift_modules:
    obj = out / f"{module}.o"
    subprocess.run([swiftc, *flags, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", module,
                    "-emit-module-path", out / f"{module}.swiftmodule", *[sources / module / name for name in names], "-o", obj], check=True, cwd=out)
    objects.append(obj)
(out / "main.swift").write_text((crate / "bench.swift").read_text())
subprocess.run([swiftc, *flags, "-I", out, *sorted((sources / "LoomAsepriteImport").glob("*.swift")), out / "main.swift", *objects, "-o", swift_program],
               check=True, cwd=out)
subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--example", "bench"], env=env, check=True)

rng = random.Random(2026)


def pool(size, make):
    parts, total = [], 0
    while total < size:
        run = rng.randint(1, 12)
        parts.append(bytes([make()]) * run)
        total += run
    return b"".join(parts)[:size]


POOL = 1 << 20
red, green, blue = (pool(POOL, lambda: rng.randrange(256)) for _ in range(3))
alpha = pool(POOL, lambda: rng.choice([255, 255, 255, 0, rng.randrange(256)]))
solid = pool(POOL, lambda: 255)
indices = pool(POOL, lambda: rng.choice([0, 0, rng.randrange(256)]))
grey = pool(POOL, lambda: rng.randrange(256))


COLOURS = [tuple(rng.randrange(256) for _ in range(3)) for _ in range(12)]
art_index = pool(POOL, lambda: rng.randrange(12))
art_alpha = pool(POOL, lambda: rng.choice([255, 255, 255, 0]))
sprite_alpha = pool(POOL, lambda: rng.choice([255] * 40 + [0] * 12 + [rng.randrange(1, 255)]))
art_red, art_green, art_blue = (bytes(c[k] for c in COLOURS).ljust(256, b"\0") for k in range(3))
art_forty = bytes(i % 40 for i in range(256))


def pixels(depth, width, height, opaque=False, art=False, mostly=False):
    count = width * height
    offset = rng.randrange(POOL - count) if count < POOL else 0
    take = lambda source: source[offset:offset + count]
    if art and depth == 32:
        data = bytearray(count * 4)
        index = take(art_index)
        data[0::4], data[1::4], data[2::4] = index.translate(art_red), index.translate(art_green), index.translate(art_blue)
        data[3::4] = take(solid if opaque else art_alpha)
        return bytes(data)
    if art:
        return take(art_index).translate(art_forty)
    if depth == 32:
        data = bytearray(count * 4)
        data[0::4], data[1::4], data[2::4], data[3::4] = take(red), take(green), take(blue), take(solid if opaque else sprite_alpha if mostly else alpha)
        return bytes(data)
    if depth == 16:
        data = bytearray(count * 2)
        data[0::2], data[1::2] = take(grey), take(solid if opaque else alpha)
        return bytes(data)
    return take(indices)


def chunk(kind, data):
    return struct.pack("<IH", len(data) + 6, kind) + data


def layer(name, kind=0, level=0, blend=0, opacity=255, visible=True):
    name = name.encode()
    return chunk(0x2004, struct.pack("<6HB3xH", 1 if visible else 0, kind, level, 0, 0, blend, opacity, len(name)) + name)


def cel(index, x, y, width, height, data, opacity=255, z=0):
    return chunk(0x2005, struct.pack("<HhhBHh5xHH", index, x, y, opacity, 2, z, width, height) + zlib.compress(data, 6))


def linked(index, frame, opacity=255):
    return chunk(0x2005, struct.pack("<HhhBHh5xH", index, 0, 0, opacity, 1, 0, frame))


def palette(count=256):
    colors = b"".join(struct.pack("<HBBBB", 0, i, (i * 7) % 256, (255 - i), 255) for i in range(count))
    return chunk(0x2019, struct.pack("<III8x", count, 0, count - 1) + colors)


def tags(entries):
    body = struct.pack("<H8x", len(entries))
    for name, start, end, direction in entries:
        body += struct.pack("<HHBH10x", start, end, direction, 0) + struct.pack("<H", len(name)) + name.encode()
    return chunk(0x2018, body)


def slices(entries):
    body = b""
    for name, count in entries:
        body += struct.pack("<II4xH", count, 0, len(name)) + name.encode()
        for frame in range(count):
            body += struct.pack("<IiiII", frame, 1, 2, 8, 8)
    return chunk(0x2022, body)


def document(width, height, depth, frames, flags=1, transparent=0):
    body = bytearray()
    for index, chunks in enumerate(frames):
        content = b"".join(chunks)
        body += struct.pack("<IHHHxxI", 16 + len(content), 0xf1fa, len(chunks), 100, len(chunks)) + content
    header = struct.pack("<I5HI", 128 + len(body), 0xa5e0, len(frames), width, height, depth, flags)
    header += struct.pack("<H8xB3xH", 100, transparent, 0)
    return header + bytes(128 - len(header)) + bytes(body)


def sprite(width, height, depth, frame_count, layers, cel_size, link_after=None, extra_first=(), flags=1, per_frame=None, opaque_first=True, extras_last=(), art=False, mostly=False):
    frames = []
    for number in range(frame_count):
        chunks = list(extra_first) if number == 0 else []
        if number == 0:
            chunks += layers
        for index in range(len(layers)):
            if link_after is not None and number >= link_after and index == 0:
                chunks.append(linked(index, 0))
                continue
            w, h = cel_size(number, index)
            if w <= 0 or h <= 0:
                continue
            x = rng.randrange(0, max(1, width - w + 1)) if index else 0
            y = rng.randrange(0, max(1, height - h + 1)) if index else 0
            chunks.append(cel(index, x, y, w, h, pixels(depth, w, h, opaque=index == 0 and opaque_first, art=art, mostly=mostly), opacity=255 if art or mostly or not index else rng.choice([255, 255, 200, 128]), z=0))
        if number == frame_count - 1:
            chunks += list(extras_last)
        frames.append(chunks)
    return document(width, height, depth, frames, flags=flags)


NAMES = ["normal", "multiply", "screen", "overlay", "darken", "lighten", "color dodge", "color burn", "hard light", "soft light", "difference", "exclusion", "hue", "saturation", "color", "luminosity", "addition", "subtract", "divide"]


def make_all():
    files = {}
    files["small ordinary"] = sprite(32, 32, 32, 8, [layer("background"), layer("hero")], lambda n, i: (32, 32) if i == 0 else (16, 20),
                                      extras_last=[tags([("walk", 0, 3, 0), ("jump", 4, 7, 1)]), slices([("hitbox", 8)])])
    files["large RGBA, 48 frames, 6 layers"] = sprite(512, 384, 32, 48, [layer(f"layer {i}", blend=[0, 1, 2, 0, 3, 16][i]) for i in range(6)],
                                                       lambda n, i: (512, 384) if i == 0 else (128, 96), link_after=1)
    files["every blend mode, RGBA"] = sprite(192, 192, 32, 8, [layer("background")] + [layer(NAMES[i], blend=i) for i in range(19)],
                                              lambda n, i: (192, 192) if i == 0 else (128, 128))
    files["every blend mode, mostly opaque sprites"] = sprite(192, 192, 32, 8, [layer("background")] + [layer(NAMES[i], blend=i) for i in range(19)],
                                                              lambda n, i: (192, 192) if i == 0 else (128, 128), mostly=True)
    files["indexed, 24 frames"] = sprite(384, 256, 8, 24, [layer("background"), layer("middle"), layer("top")], lambda n, i: (384, 256) if i == 0 else (200, 150),
                                          extra_first=[palette()], opaque_first=False)
    files["grey with alpha, 24 frames"] = sprite(384, 256, 16, 24, [layer("background"), layer("middle", blend=1), layer("top", blend=2)],
                                                  lambda n, i: (384, 256) if i == 0 else (200, 150))
    groups = [layer("group", kind=1, opacity=200), layer("a", level=1), layer("b", level=1, blend=1), layer("inner", kind=1, level=1, opacity=180),
              layer("c", level=2, blend=2), layer("d", level=2), layer("e")]
    files["groups, 16 frames"] = sprite(256, 256, 32, 16, groups, lambda n, i: (0, 0) if i in (0, 3) else (120, 120), flags=3)
    files["linked cels, 300 frames"] = sprite(256, 256, 32, 300, [layer("background"), layer("sprite"), layer("shadow")],
                                               lambda n, i: (256, 256) if i == 0 else (48, 48), link_after=1)
    files["1000 small frames"] = sprite(64, 64, 32, 1000, [layer("background"), layer("sprite")], lambda n, i: (64, 64) if i == 0 else (24, 24),
                                         link_after=1, extras_last=[tags([(f"clip {k}", k * 50, k * 50 + 49, 0) for k in range(20)])])
    files["pixel art RGBA, 48 frames, 12 colours"] = sprite(48, 48, 32, 48, [layer("background"), layer("body"), layer("detail")], lambda n, i: (48, 48) if i < 2 else (30, 30),
                                                           art=True, extras_last=[tags([("idle", 0, 11, 0), ("run", 12, 35, 2), ("hit", 36, 47, 3)])])
    files["pixel art indexed, 64 frames, 40 colours"] = sprite(32, 32, 8, 64, [layer("background"), layer("body")], lambda n, i: (32, 32) if i == 0 else (24, 24),
                                                               extra_first=[palette(40)], art=True, opaque_first=False)
    return files


names = {}
for title, data in make_all().items():
    if args.only and not re.search(args.only, title):
        continue
    path = out / (re.sub(r"[^a-z0-9]+", "-", title.lower()).strip("-") + ".aseprite")
    path.write_bytes(data)
    names[title] = path

STAGES = ["parse", "compose", "sheet"]


def run(program, path, stage):
    done = subprocess.run(["taskset", "-c", args.core, program, path, str(args.repeats), stage], capture_output=True, text=True)
    if done.returncode and "affinity" in done.stderr:
        done = subprocess.run([program, path, str(args.repeats), stage], capture_output=True, text=True)
    if done.returncode:
        return None
    return {key: float(value) for key, value in re.findall(r"(median|best|worst|peak|faults) ([\d.]+)", done.stdout)}


systems = [("swift", swift_program), ("rust", rust_program)] + ([("before", args.before.resolve())] if args.before else [])
results = {(title, stage): {system: [] for system, _ in systems} for title in names for stage in STAGES}
for _ in range(args.runs):
    print("load", open("/proc/loadavg").read().strip(), flush=True)
    for title, path in names.items():
        for stage in STAGES:
            for system, program in systems:
                row = run(program, path, stage)
                if row is not None:
                    results[(title, stage)][system].append(row)


def middle(key, system, field):
    values = [row[field] for row in results[key][system]]
    return statistics.median(values) if values else float("nan")


before = "Rust before median ms | " if args.before else ""
print(f"| file | KB | stage | Swift median ms | Swift worst ms | Swift peak MB | Swift faults | {before}Rust median ms | Rust worst ms | Rust peak MB | Rust faults | times faster (median) |")
print("|" + "---|" * (12 + bool(args.before)))
for title, path in names.items():
    for stage in STAGES:
        key = (title, stage)
        if not results[key]["swift"] and not results[key]["rust"]:
            continue
        swift, rust = middle(key, "swift", "median"), middle(key, "rust", "median")
        earlier = f"{middle(key, 'before', 'median'):.2f} | " if args.before else ""
        print(f"| {title} | {path.stat().st_size // 1024} | {stage} | {swift:.2f} | {middle(key, 'swift', 'worst'):.2f} | {middle(key, 'swift', 'peak'):.0f} | {middle(key, 'swift', 'faults'):.0f} | "
              f"{earlier}{rust:.2f} | {middle(key, 'rust', 'worst'):.2f} | {middle(key, 'rust', 'peak'):.0f} | {middle(key, 'rust', 'faults'):.0f} | {swift / rust:.2f} |")
