import argparse
import os
import random
import shutil
import statistics
import struct
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bridge"))
import swift_bridge

parser = argparse.ArgumentParser(description="Compare retained 3D frames with Swift, word by word")
parser.add_argument("out", type=Path)
parser.add_argument("--reuse-reference", action="store_true")
parser.add_argument("--suite", choices=["all","tree","camera","voxels","emitters","models","panels","ticks","terrain","sprites","phases","lighting","page"], default="all")
parser.add_argument("--bench", action="store_true")
parser.add_argument("--bench-only", action="store_true")
parser.add_argument("--reuse-modules", action="store_true")
parser.add_argument("--cases", type=int, default=2000)
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(exist_ok=True, parents=True)
crate = Path(__file__).resolve().parent
root = crate.parents[1]
target = out / "target"
compare_models = args.suite in ("models", "all") and not args.bench_only
swift = out / "scene-reference"
if compare_models or (args.reuse_reference and not swift.is_file()):
    swift = out / "scene-model-reference"
rust = target / "release/examples/scene_compare"
env = dict(os.environ, CARGO_TARGET_DIR=str(target))

def run_swift(command, name):
    if os.environ.get("FW_SANDBOX"):
        sys.path.insert(0, str(Path(shutil.which("fw")).resolve().parent))
        from fwlib import build, slots
        build.heavy(slots.current(), command, name, cwd=root)
    else:
        subprocess.run(command, cwd=root, check=True)

def cargo(package, *extra):
    subprocess.run(["cargo", "build", "-j", "5", "--release", "-p", package, *extra],
                   env=env, cwd=crate, check=True)

def swift_models():
    revision = "18a11261481f6d4e0cc0b776a0f05c257d4060d7"
    def source(name):
        path = f"{revision}:Sources/Loom3D/Portable/{name}.swift"
        result = subprocess.run(["git", "show", path], cwd=root, env=dict(os.environ, GIT_NO_LAZY_FETCH="1"),
                                capture_output=True, encoding="utf-8")
        if result.returncode:
            sys.exit(f"Swift model reference needs {path}. Use a checkout with that commit in its history.")
        return result.stdout
    asset = source("ModelAsset3D")
    morph = source("MorphTargets3D")
    return "\n".join([
        asset[asset.index("extension ModelVertex3D {"):asset.index("protocol ModelUpload3D")],
        "enum SwiftModels {",
        morph[morph.index("struct MorphReach3D {"):],
        asset[asset.index("public final class ModelSubmesh3D {"):asset.index("extension LoomRigVector {")],
        "}",
    ])

def build_reference():
    models = swift_models() if compare_models else ""
    library = swift_bridge.library(target)
    scratch = out / "swift"
    if not args.reuse_modules:
        for module in ("LoomCompiler", "Loom3D"):
            run_swift(["env", "LOOM_PORTABLE=1", f"LOOM_RUST_LIBRARY={target / 'release'}",
                       "swift", "build", "--target", module, "--scratch-path", scratch, "-c", "release",
                       "-Xswiftc", "-enable-testing", "-j", "5"], "scene-swift")
    release = scratch / "release"
    main = out / "main.swift"
    main.write_text((crate / "reference.txt").read_text(encoding="utf-8") + "\n" + models, encoding="utf-8")
    objects = [p for p in sorted(release.glob("*.build/*.o"))
               if not p.parent.name.endswith("-tool.build") and p.parent.name not in ("loom_plans.build", "loom-plans.build")]
    modules = [s for m in release.glob("*.build/module.modulemap") for s in ("-Xcc", "-fmodule-map-file=" + str(m))]
    include = release / "Modules"
    products = scratch / "out/Products/Release"
    if (products / "Loom3D.swiftmodule").exists():
        include = products
        objects = sorted(products.glob("*.o"))
        maps = scratch / "out/Intermediates.noindex/GeneratedModuleMaps"
        modules = [s for m in maps.glob("LoomAtomic.modulemap") for s in ("-Xcc", "-fmodule-map-file=" + str(m))]
    if compare_models:
        modules.extend(["-D", "SWIFT_MODELS"])
    run_swift(["swiftc", "-O", "-package-name", "loom", "-I", include, *swift_bridge.include(target), *modules,
               main, *objects, *library, "-lz", "-o", swift], "scene-link")

def bits(x):
    return struct.unpack("<I", struct.pack("<f", x))[0]

def scenes():
    rng = random.Random(35891)
    for count in (0, 1, 2, 17, 64, args.cases, 10000):
        yield f"tree {count}"
        for i in range(count):
            parent = rng.randrange(-1, i) if i % 5 else -1
            fields = [rng.uniform(-20, 20) for _ in range(3)] + [rng.uniform(-360, 360) for _ in range(3)]
            fields += [rng.uniform(-2, 2) for _ in range(6)] + [rng.uniform(-3, 3) for _ in range(6)]
            words = list(map(bits, fields))
            if i % 7 == 0:
                words[3:6] = [0, 0, 0]
            if i % 13 == 0:
                words[i % 18] = rng.choice([0, 0x80000000, 0x7fc00001, 0xff800000, 0x7f800000,
                                           1, 0xffffffff, 0x7fffffff, 0x7f7fffff])
            yield " ".join(map(str, [parent, int(i % 4 == 0), int(i % 9 != 3), int(i % 10 == 2), *words]))
    for i in range(args.cases):
        fields = [rng.uniform(.01, 100), rng.uniform(-4,4), rng.uniform(-4,4), rng.uniform(.1, 200), rng.uniform(.1, 4), rng.uniform(1, 170)]
        fields += [rng.uniform(-100, 100) for _ in range(7)]
        yield " ".join(map(str,[1, i%2, *map(bits,fields)]))
    for i in range(60):
        x,y,z = [rng.randrange(1,9) for _ in range(3)]
        yield " ".join(map(str,[2,x,y,z,bits(.37),i%2,*[rng.choice([0,0,1,1,2,63]) for _ in range(x*y*z)]]))
    for n in (0, -1, 65, -2**63, 2**63-1):
        yield f"2 {n} 1 1 0 1"
    for i in range(100):
        rate = [0,0x7fc00001,0x7f800000,0x80000000,0xff800000,bits(10000)][i] if i<6 else bits(rng.uniform(0,400))
        yield f"3 {rate} {bits(rng.uniform(-1,5))} {rng.choice([-2**63,2**63-1,i])} {bits(rng.uniform(0,180))}"
    for i in range(args.cases):
        fields = [rng.uniform(-25,25) for _ in range(22)]
        fields[18:20] = [abs(n) for n in fields[18:20]]
        yield " ".join(map(str,[5,*map(bits,fields)]))
    for i in range(50):
        times = [rng.choice([0.,2.,7.,110.,rng.uniform(-1,100)]) for _ in range(90)]
        yield " ".join(map(str,[6,i%3,bits(rng.uniform(-1,10)),*map(bits,times)]))
    for i in range(args.cases):
        o = [rng.uniform(-4,4) for _ in range(3)]
        d = [rng.uniform(-2,2) for _ in range(3)] if i%3 else [0,-1,0]
        fields = list(map(bits, o+d))
        if i%13==0: fields[i%6] = rng.choice([0x80000000,0x7fc00001,0xff800000,0x7f800000])
        yield " ".join(map(str,[7,i%2,*fields,*[rng.randrange(-2,3) for _ in range(25)]]))
    for i in range(200):
        w,h = rng.randrange(1,17),rng.randrange(1,17)
        fields = [rng.uniform(0,2),2,1,0]+[rng.uniform(0,1) for _ in range(4)]+[rng.uniform(-2,2) for _ in range(6)]
        yield " ".join(map(str,[8,w,h,*map(bits,fields),*[rng.randrange(256) for _ in range(4*w*h)]]))
    for i in range(100):
        series = []
        for j,t in enumerate([0,1/60,2/60,5.5,3,3,3.1]):
            wind = [rng.uniform(-6,6) for _ in range(3)] if i%4 else [0,0,0]
            series.extend([bits(t),*map(bits,wind),bits(rng.uniform(0,6)),j%2,*map(bits,[rng.uniform(-10,10) for _ in range(4)])])
        yield " ".join(map(str,[9,*series]))
    for i in range(500):
        n = rng.randrange(1,32)
        magnitude = (1.,1e-20,1e20,1000.)[i % 4]
        raw = [bits(rng.uniform(-1,1)*magnitude) for _ in range(n*3)]
        if i % 9 == 0: raw[0] = 0x80000000
        normals = [] if i % 3 else [bits(rng.uniform(-2,2)) for _ in range(n*3)]
        indices = [rng.randrange(n) for _ in range(rng.randrange(1,70)*3)]
        yield " ".join(map(str, [10,n,int(bool(normals)),*raw,*normals,*indices]))
    for i in range(250):
        lamps = []
        for j in range(i % 15):
            direction = [0.,0.,0.] if j%6==1 else [rng.uniform(-1,1) for _ in range(3)]
            values = [rng.uniform(-5,120),rng.uniform(-3,12),*direction,*[rng.uniform(-20,20) for _ in range(3)]]
            lamps.extend([rng.randrange(3),rng.randrange(2**32),int(j%4!=0),j%2,*map(bits,values)])
        yield " ".join(map(str,[11,i%2,*lamps]))
    for n in (0,1,17,1000):
        yield f"4 {n}"

def fits_bridge(row):
    fields = row.split()
    if fields[0] == "4":
        return True
    positions = fields[3:3 + 3 * int(fields[1])]
    limit = bits(1e9)
    return all((int(x) & 0x7fffffff) <= limit for x in positions)

def boundary_models():
    for axis in range(3):
        for limit in (1e9, -1e9):
            points = [0,0,0,1,0,0,0,1,0]
            points[axis] = limit
            yield " ".join(map(str, [10,3,0,*map(bits,points),0,1,2]))

def compare():
    models = []
    suites = {"1":"camera","2":"voxels","3":"emitters","4":"models","5":"panels","6":"ticks","7":"terrain","8":"sprites","9":"phases","10":"models","11":"lighting"}
    def selected():
        remaining = 0
        for row in scenes():
            first = row.split(" ",1)[0]
            if remaining:
                remaining -= 1
                suite = "tree"
            elif first == "tree":
                remaining = int(row.split()[1])
                suite = "tree"
            else:
                suite = suites[first]
            if args.suite in ("all",suite):
                if suite == "models":
                    models.append(row)
                yield row
    compare_rows(args.suite, selected())
    if models:
        eligible = [row for row in models if fits_bridge(row)]
        compare_rows(f"model bridge ({len(eligible)} of {len(models)})", eligible, "bridge")
        compare_rows("model bridge at the position limit", boundary_models(), "bridge")

def compare_rows(label, source, *mode):
    import itertools
    import tempfile
    with tempfile.TemporaryFile(dir=out) as inputs, tempfile.TemporaryFile(dir=out) as reference:
        for row in source:
            inputs.write(row.encode()+b"\n")
        inputs.seek(0)
        subprocess.run([swift, *mode], stdin=inputs, stdout=reference, check=True)
        reference.seek(0)
        inputs.seek(0)
        rows = words = 0
        with subprocess.Popen([rust],stdin=inputs,stdout=subprocess.PIPE) as candidate:
            for line,(a,b) in enumerate(itertools.zip_longest(reference,candidate.stdout)):
                if a!=b:
                    candidate.terminate()
                    expected,actual = (x.split() if x else [] for x in (a,b))
                    for k,(x,y) in enumerate(itertools.zip_longest(expected,actual)):
                        if x!=y:
                            sys.exit(f"row {line}, word {k}, Swift {x}, Rust {y}, prefix {expected[:4]}")
                    sys.exit(f"row {line}, different row endings: Swift {a!r}, Rust {b!r}")
                rows += 1
                words += len(a.split())
            if candidate.wait():
                sys.exit("Rust driver failed")
    print(f"{label}: {rows} rows, {words} equal words",flush=True)

def compare_page(fixture):
    import itertools
    binary = out / f"scene-{fixture.stem}.loomb"
    expected = subprocess.check_output([swift,"page",fixture,binary]).splitlines()
    actual = subprocess.check_output([rust,"page",binary]).splitlines()
    for row,(a,b) in enumerate(itertools.zip_longest(expected,actual)):
        if a != b:
            for k,(x,y) in enumerate(itertools.zip_longest((a or b"").split(),(b or b"").split())):
                if x != y:
                    sys.exit(f"{fixture.stem} row {row}, word {k}, Swift {x}, Rust {y}")
            sys.exit(f"{fixture.stem} row {row} differs")
    print(f"{fixture.stem}: {len(expected)} rows, {sum(len(x.split()) for x in expected)} equal words",flush=True)

def benchmark():
    mismatches = []
    for case in ["100", "1000", "model"]:
        results = {swift: [], rust: []}
        checks = {swift: set(), rust: set()}
        for iteration in range(5):
            for exe in ([swift, rust] if iteration % 2 == 0 else [rust, swift]):
                with subprocess.Popen([exe, case], stdout=subprocess.PIPE) as p:
                    values = p.stdout.read().split()
                    _, status, usage = os.wait4(p.pid, 0)
                    p.returncode = os.waitstatus_to_exitcode(status)
                    if p.returncode:
                        sys.exit(f"{exe} failed")
                checks[exe].add(values[-1])
                times = list(map(int, values[:-1]))
                results[exe].append((statistics.median(times), max(times), usage.ru_maxrss))
        if len(checks[swift] | checks[rust]) != 1:
            mismatches.append((case, checks))
        for exe, runs in results.items():
            print(case, exe.name, runs, "medians", list(map(statistics.median, zip(*runs))), flush=True)

    if mismatches:
        sys.exit(f"benchmark checksum mismatch {mismatches}")

if not args.reuse_reference:
    build_reference()
elif not swift.is_file():
    sys.exit(f"Missing {swift}. Run --suite {args.suite} without --reuse-reference first.")
cargo("loom-scene-3d", "--example", "scene_compare")
if not args.bench_only:
    if args.suite != "page":
        compare()
    if args.suite in ("all","page"):
        for fixture in sorted((crate / "tests/fixtures").glob("*.loom")):
            compare_page(fixture)
if args.bench or args.bench_only:
    benchmark()
