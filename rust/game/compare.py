import argparse
import json
import subprocess
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare the Rust and the Swift version: every answer, then the time.")
parser.add_argument("out", type=Path, help="directory for the Swift reference programs")
parser.add_argument("--part", choices=["grid", "nav", "mesh", "tiles", "frames"], help="only one part")
parser.add_argument("--maps", type=int, default=60000, help="random maps for the path finding on cells")
parser.add_argument("--grids", type=int, default=3000, help="random navigation grids")
parser.add_argument("--meshes", type=int, default=40000, help="random navigation meshes")
parser.add_argument("--tiles", type=int, default=20000, help="random tile maps")
parser.add_argument("--runs", type=int, default=3000, help="random runs of the camera, clock, sprites, pixel art and platformer")
parser.add_argument("--seed", type=int, default=1, help="start of the random navigation grids, meshes, tile maps and runs")
parser.add_argument("--limit", type=int, default=1800, help="seconds until a program that does not end is reported")
arguments = parser.parse_args()
SWITCHED = {"GridPath": "79d6e31c5", "NavGrid": "79d6e31c5", "Tilemap": "79d6e31c5", "Platformer": "6e827baf1"}
crate = Path(__file__).resolve().parent
arguments.out.mkdir(parents=True, exist_ok=True)


def swift_source(name):
    root, path = crate.parents[1], f"Sources/LoomGame/{name}.swift"
    if name not in SWITCHED:
        return (root / path).read_text(encoding="utf-8")
    return subprocess.run(["git", "-C", root, "show", f"{SWITCHED[name]}:{path}"], stdout=subprocess.PIPE, check=True).stdout.decode()


def copied(folder, source):
    copy = folder / f"{source}.swift"
    copy.write_text(swift_source(source).replace("import LoomSIMD\n", "import simd\n" if sys.platform == "darwin" else ""))
    return copy


def programs(part, *sources):
    folder = arguments.out / part
    folder.mkdir(exist_ok=True)
    main, swift, name = folder / "main.swift", folder / "reference", f"compare_{part}"
    main.write_text((crate / f"reference/{part}.swift").read_text())
    files = [copied(folder, source) for source in sources]
    if part in ("mesh", "tiles", "frames") and sys.platform != "darwin":
        files += (crate.parents[1] / "Sources/LoomPortableSIMD").glob("*.swift")
    subprocess.run(["swiftc", "-O", "-wmo", "-package-name", "loom", *files, main, "-o", swift], check=True)
    cargo = ["cargo", "build", "--quiet", "--release", "--message-format", "json-render-diagnostics", "--manifest-path", crate / "Cargo.toml", "--example", name]
    built = [json.loads(line) for line in subprocess.run(cargo, text=True, stdout=subprocess.PIPE, check=True).stdout.splitlines()]
    return [swift], [next(entry["executable"] for entry in built if entry.get("executable"))]


def lines(program, *options):
    command = [*program, *map(str, options)]
    try:
        done = subprocess.run(command, text=True, stdout=subprocess.PIPE, check=True, timeout=arguments.limit)
    except subprocess.TimeoutExpired as stopped:
        answered = len((stopped.stdout or b"").splitlines())
        raise SystemExit(f"{Path(program[0]).name} did not end in {arguments.limit} s, after {answered} lines")
    return done.stdout.splitlines()


def same(swift, rust, *options):
    old, new = lines(swift, *options), lines(rust, *options)
    for number, (expected, actual) in enumerate(zip(old, new), 1):
        if expected != actual:
            raise SystemExit(f"Line {number}\nSwift: {expected}\nRust:  {actual}")
    if len(old) != len(new) or not old:
        raise SystemExit("A version stopped too early")
    return old


def compare_grid():
    swift, rust = programs("grid", "GridPath")
    old = same(swift, rust, arguments.maps)
    found = sum(line.split()[3] == "true" for line in old)
    print(f"{len(old)} maps, {found} with a path, no difference")
    print("side  walls  kinds  expanded   Swift us   Rust us  times   Swift 99%  Rust 99%")
    for before, after in zip(lines(swift), lines(rust), strict=True):
        (side, walls, kinds, expanded, *old_times), (*_, count, new, new_slow) = before.split(), after.split()
        if expanded != count:
            raise SystemExit("The measured searches differ")
        (old, old_slow), new, new_slow = map(float, old_times), float(new), float(new_slow)
        print(f"{side:>4} {walls:>5}% {kinds:>6} {expanded:>9} {old:>10.2f} {new:>9.2f} {old / new:>6.2f} {old_slow:>11.2f} {new_slow:>9.2f}")


def table(swift, rust, unit="us"):
    print(f"scene              Swift {unit}    Rust {unit}  times  Swift worst   Rust worst")
    for before, after in zip(lines(swift, "all", 1), lines(rust, "all", 1), strict=True):
        name, old, old_slow = before.split()
        new, new_slow = map(float, after.split()[1:])
        print(f"{name:<16} {float(old):>10.1f} {new:>10.1f} {float(old) / new:>6.2f} {float(old_slow):>12.1f} {new_slow:>12.1f}")


def compare_nav():
    swift, rust = programs("nav", "NavGrid", "GridPath")
    old = same(swift, rust, arguments.grids, arguments.seed)
    kinds = [line.split()[0] for line in old]
    counted = ", ".join(f"{kinds.count(kind)} {kind}" for kind in ("update", "path", "reachable", "free", "clearance"))
    print(f"{arguments.grids} navigation grids, {counted}, no difference")
    table(swift, rust)


def compare_mesh():
    swift, rust = programs("mesh", "NavMesh")
    old = same(swift, rust, arguments.meshes, arguments.seed)
    kinds = [line.split()[0] for line in old]
    counted = ", ".join(f"{kinds.count(kind)} {kind}" for kind in ("path", "nearest", "at"))
    print(f"{arguments.meshes} navigation meshes, {counted}, no difference")
    table(swift, rust)


def compare_tiles():
    swift, rust = programs("tiles", "Tilemap", "TileColliders", "Sprites")
    old, new = lines(swift, arguments.tiles, arguments.seed), lines(rust, arguments.tiles, arguments.seed)
    loose = {number for number, line in enumerate(old) if line.endswith(" loose")}
    for number, (expected, actual) in enumerate(zip(old, new)):
        if number in loose:
            expected = "decode none"
        if expected != actual:
            raise SystemExit(f"Line {number + 1}\nSwift: {expected}\nRust:  {actual}")
    if len(old) != len(new) or not old:
        raise SystemExit("A version stopped too early")
    answers = [line.split() for line in old]
    kinds = [answer[0] for answer in answers]
    counted = ", ".join(f"{kinds.count(kind)} {kind}" for kind in ("whole", "area", "chunk", "ask", "blocked", "encode", "decode", "ascii"))
    print(f"{arguments.tiles} tile maps, {counted}, no difference")
    found = [list(map(int, answer[1:7])) for answer in answers if answer[0] in ("whole", "area", "chunk")]
    names = ("solids", "one-ways", "polygons", "triggers", "tiles", "NaN coordinates compared only as NaN")
    print("compared: " + ", ".join(f"{sum(column)} {name}" for name, column in zip(names, zip(*found))))
    print(f"without any collider: {sum(not any(numbers) for numbers in found)} of {len(found)}")
    refused = [answer[0] for answer in answers if answer[1:2] in (["none"], ["refused"])]
    print(f"refused by both: {refused.count('decode')} decode, {refused.count('ascii')} ascii")
    accepted = sum(old[number] != "decode none loose" for number in loose)
    print(f"left out: {len(loose)} texts that only Foundation reads as Base64, {accepted} of them with an answer in Swift, all refused in Rust")
    table(swift, rust)


def compare_frames():
    swift, rust = programs("frames", "Camera", "FixedClock", "Sprites", "PixelArt", "Platformer")
    swift_lines, new = lines(swift, arguments.runs, arguments.seed), lines(rust, arguments.runs, arguments.seed)
    place, unsure = 0, 0
    for line in swift_lines:
        if line.startswith("camera unsure"):
            place, unsure = place + 4 - int(line.split()[2]), unsure + 1
            continue
        if place >= len(new) or line != new[place]:
            raise SystemExit(f"Swift: {line}\nRust:  {new[place] if place < len(new) else 'stopped too early'} (line {place + 1})")
        place += 1
    if place != len(new) or not new:
        raise SystemExit("A version stopped too early")
    old = [line.split(" ") for line in swift_lines]
    kinds = [answer[0] for answer in old]
    counted = ", ".join(f"{kinds.count(kind)} {kind}" for kind in ("camera", "clock", "sprites", "parse", "encode", "decode", "rgba", "color", "platformer"))
    print(f"{arguments.runs} runs of each, lines: {counted}, no difference")
    ends = [list(map(int, answer[1:])) for number, answer in enumerate(old) if answer[0] == "platformer" and kinds[number + 1 : number + 2] != ["platformer"]]
    names = ("casts", "frames on the ground", "jumps", "landings", "frames at a wall", "frames of dropping")
    print("platformer: " + ", ".join(f"{sum(column)} {name}" for name, column in zip(names, zip(*ends))))
    nans = sum(int(answer[-2]) for answer in old if answer[0] in ("camera", "clock", "sprites", "platformer") and answer[1] != "unsure")
    print(f"NaN compared only as NaN: {nans} numbers, counted again on each line of a run")
    refused = [answer[0] for answer in old if answer[1:2] in (["none"], ["refused"])]
    print(f"refused by both: {refused.count('parse')} parse, {refused.count('decode')} decode, {refused.count('color')} color")
    print(f"left out: the rest of {unsure} of {arguments.runs} camera runs from the first NaN at the bounds, where Swift differs between macOS and other systems")
    if sys.platform != "darwin":
        print("0 and -0 of the camera count as equal, Swift keeps another one at the bounds than on macOS")
    table(swift, rust, "ns")


for part, compare in (("grid", compare_grid), ("nav", compare_nav), ("mesh", compare_mesh), ("tiles", compare_tiles), ("frames", compare_frames)):
    if arguments.part in (None, part):
        compare()
