import argparse
import base64
from collections import Counter
import itertools
import json
import os
from pathlib import Path
import random
import struct
import subprocess
import sys
from corpus import documents, fixtures, root, sources, operations, sprite_programs

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bridge"))
import swift_bridge

crate = Path(__file__).resolve().parent
exe = ".exe" if os.name == "nt" else ""


def reference(out):
    base = "4def79d1f1058af0f3d139b44c582764a3a59552"
    paths = ["Sources/LoomCore/ShaderProgram", "Sources/LoomCompiler/ShaderLanguage"]
    names = subprocess.check_output(["git", "ls-tree", "-r", "--name-only", base, "--", *paths], cwd=root)
    files = [name for name in names.decode("utf-8").splitlines() if name.endswith(".swift")]
    if len(files) != 12:
        raise ValueError(f"missing Swift sources at {base}")
    code = ["@testable import LoomCore"]
    for name in files:
        code.append(subprocess.check_output(["git", "show", f"{base}:{name}"], cwd=root).decode("utf-8"))
    path = out / "Programs.swift"
    path.write_text("\n".join(code), encoding="utf-8")
    return path


def build(out, scratch, tools):
    linker = ["-use-ld=lld"] if sys.platform == "linux" else []
    target = out / "target"
    archive = swift_bridge.library(target)
    if tools:
        products = tools.resolve()
        suffix = "-tool"
    else:
        env = dict(os.environ, LOOM_PORTABLE="1", LOOM_RUST_LIBRARY=str(target / "release"))
        cmd = ["swift", "build", "-c", "release", "--build-system", "native", "--disable-automatic-resolution",
               "-j", "6", "-Xswiftc", "-enable-testing", "--scratch-path", scratch, "--target", "LoomCompiler"]
        if linker:
            cmd += ["-Xswiftc", *linker]
        subprocess.run(cmd, cwd=root, env=env, check=True)
        path = subprocess.check_output(cmd + ["--show-bin-path"], cwd=root, env=env)
        products = Path(path.decode().strip())
        suffix = ""
    code = "\n".join((crate / file).read_text(encoding="utf-8") for file in ["reference.swift", "checks.swift"]) + "\n" + fixtures()
    (out / "main.swift").write_text(code, encoding="utf-8")
    modules = ["LoomCompiler", "LoomCore", "LoomCoreAnimation", "LoomGeometry", "LoomGame", "LoomSIMD",
               "LoomPortableSIMD", "LoomWireBytes", "LoomTiledImport", "LoomBridge"]
    objects = []
    for name in modules:
        folder = products / (name + suffix + ".build")
        outputs = json.loads((folder / "output-file-map.json").read_text(encoding="utf-8"))
        objects.extend(p for entry in outputs.values() if "object" in entry
                       if (p := folder / Path(entry["object"]).name).is_file())
    response = out / "swift.rsp"
    response.write_text("".join(f'"{p.as_posix()}"\n' for p in objects), encoding="utf-8")
    if os.name == "nt":
        archive += ["-lbcrypt", "-Xlinker", "/STACK:16777216"]
    for name, extra in [("swift", [reference(out)]), ("switched", ["-D", "SWITCH"])]:
        subprocess.run(["swiftc", "-O", *linker, "-wmo", "-package-name", "loom", "-I", products / ("Modules" + suffix),
                        *swift_bridge.include(target), out / "main.swift", *extra, "@" + str(response),
                        *archive, "-o", out / (name + exe)], cwd=root, check=True)
    subprocess.run(["cargo", "build", "--release", "-j", "6", "--target-dir", target, "--example", "compare"], cwd=crate, check=True)


def corpus(swift):
    records = subprocess.check_output([swift, "corpus"], cwd=root).splitlines()
    for line in records:
        tag, data = line.split()
        yield tag.decode(), base64.b64decode(data)
    for item, data in sources(swift, list(documents())):
        if data:
            yield "document", data


def marked(programs):
    for p in programs[:200]:
        for word in (b"fill", b"kind"):
            text = bytes([len(word)]) + word
            if text in p:
                yield "mark", p.replace(text, bytes([len(word) + 3]) + b"\xef\xbb\xbf" + word, 1)


def damaged(programs):
    rng = random.Random(0x54ADE)
    ordered = sorted(set(programs), key=lambda b: (len(b), b))
    for p in ordered[:4]:
        for n in range(len(p)):
            for byte in range(256):
                if byte != p[n]:
                    yield "byte", p[:n] + bytes([byte]) + p[n+1:]
    for p in ordered[:12] + ordered[len(ordered)//2:len(ordered)//2+2] + ordered[-1:]:
        for n in range(len(p)):
            yield "cut", p[:n]
    for _ in range(6000):
        b = bytearray(rng.choice(ordered))
        for _ in range(rng.randint(1, 5)):
            b[rng.randrange(len(b))] ^= rng.randint(1, 255)
        yield "random damage", bytes(b)


def compare(swift, rust, cases):
    counts = Counter()
    accepted = Counter()
    start = 0
    valid = []
    while batch := list(itertools.islice(cases, 1024)):
        left = subprocess.check_output([swift, "decode"], input=b"".join(base64.b64encode(p) + b"\n" for _, p in batch))
        right = subprocess.check_output([rust, "decode"], input=b"".join(p.hex().encode() + b"\n" for _, p in batch))
        for i, ((tag, data), a, b) in enumerate(zip(batch, left.splitlines(), right.splitlines(), strict=True)):
            counts[tag] += 1
            if not a.startswith(b"!"):
                work, encoded = a.split()
                canonical = base64.b64decode(encoded)
                if tag in ("test", "random", "document") and data != canonical:
                    raise ValueError(f"noncanonical {tag} {start+i}")
                if tag in ("test", "random", "document"):
                    valid.append((data, struct.unpack("d", struct.pack("Q", int(work)))[0]))
                a = work + b" " + canonical.hex().encode()
                accepted[tag] += 1
            if a != b:
                pos = next((k for k, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                around = slice(max(0, pos-30), pos+80)
                raise ValueError(f"{tag} {start+i} {data[:100].hex()} at output byte {pos}: "
                                 f"Swift {a[around]!r}, Rust {b[around]!r}")
        start += len(batch)
    print("Decode, validation, work and bytes", sum(counts.values()), dict(counts), "accepted", dict(accepted))
    if counts["random"] != 3200 or accepted["random"] < 2353 or accepted["test"] < 272 or accepted["document"] < 175:
        raise ValueError("missing shader fixtures")
    return valid


def compiled(swift, items):
    programs = []
    for item, data in sources(swift, items):
        if not data:
            raise ValueError(f"could not compile {item}")
        programs.append(data)
    return programs


def undefined(word):
    return word.isdigit() and 0x7f800000 < int(word) & 0x7fffffff <= 0x7fffffff and int(word) < 1 << 32


def same(a, b):
    return a == b or (undefined(a) and undefined(b))


def run_pair(swift, rust, args, programs):
    left = subprocess.check_output([swift, *args], input=b"".join(base64.b64encode(p) + b"\n" for p in programs))
    right = subprocess.check_output([rust, *args], input=b"".join(p.hex().encode() + b"\n" for p in programs))
    return zip(left.splitlines(), right.splitlines(), strict=True)


def check_cpu(swift, rust, programs, rounds):
    results = 0
    words = 0
    for i, (left, right) in enumerate(run_pair(swift, rust, ["cpu", str(rounds)], programs)):
        if left != right:
            for k, (a, b) in enumerate(zip(left.split(), right.split(), strict=True)):
                if not same(a, b):
                    raise ValueError(f"CPU program {i} word {k}, Swift {a!r}, Rust {b!r}, {programs[i][:100].hex()}")
        if left.startswith(b"!"):
            raise ValueError(f"Unexpected CPU error {i} {left!r}")
        results += 1
        words += len(left.split()) - 2
    if results != len(programs) or not results:
        raise ValueError("missing CPU results")
    print("CPU", results, "programs,", rounds, "rounds,", words, "component bit patterns", flush=True)


def check_placed(swift, rust):
    programs = compiled(swift, sprite_programs())
    lines = 0
    for i, (left, right) in enumerate(run_pair(swift, rust, ["placed"], programs)):
        if left != right:
            raise ValueError(f"Placed sprite result {i}, Swift {left!r}, Rust {right!r}")
        lines += 1
    if lines < 5 * 67 * 35:
        raise ValueError("missing placed sprite pixels")
    print("Dense and sparse placed sprites", lines - 5, "pixels, 5 coverage and allocation checks", flush=True)


def floats(swift):
    template, = compiled(swift, [("float", "s", "LOOM_FILL(s) { return half4(1.25); }")])
    marker = struct.pack("<d", 1.25)
    if template.count(marker) != 1:
        raise ValueError("missing float in stored program")
    rng = random.Random(0xA710)
    bits = [0, 0x80000000, 1, 0x80000001, 0x7f7fffff, 0xff7fffff, 0x800000, 0x7fffff, 0x4b800000, 0x4b800001]
    for n in range(-45, 39):
        value, = struct.unpack("<I", struct.pack("<f", 10. ** n))
        bits.extend([value-1, value, value+1])
    while len(bits) < 4096:
        x = rng.getrandbits(32)
        if (x & 0x7f800000) != 0x7f800000:
            bits.append(x)
    for x in bits:
        f, = struct.unpack("<f", struct.pack("<I", x))
        yield template.replace(marker, struct.pack("<d", f))


def check_memory(swift, rust):
    rows = subprocess.check_output([swift, "memory"], cwd=root).splitlines()
    inputs = []
    for row in rows:
        data = base64.b64decode(row.split(b" ", 1)[0])
        for i, value in enumerate((float("nan"), float("inf"), float("-inf"))):
            marker, = struct.unpack("<f", struct.pack("<I", 0x7f100001 + i))
            data = data.replace(b"\x04" + struct.pack("<d", value), b"\x04" + struct.pack("<d", marker))
        inputs.append(data.hex().encode() + b"\n")
    results = subprocess.check_output([rust, "memory"], input=b"".join(inputs)).splitlines()
    words = 0
    for i, (left, right) in enumerate(zip(rows, results, strict=True)):
        expected, actual = left.split(b" ", 3), right.split(b" ", 3)
        for name, a, b in zip(("bytes", "Metal", "WGSL"), expected[:3], actual[:3], strict=True):
            if base64.b64decode(a) != bytes.fromhex(b.decode()):
                raise ValueError(f"in-memory shader {i} {name}")
        for j, (a, b) in enumerate(zip(expected[3].split(), actual[3].split(), strict=True)):
            if not same(a, b):
                raise ValueError(f"in-memory shader {i} word {j} Swift {a!r}, Rust {b!r}")
        words += len(expected[3].split()) - 2
    if len(rows) != 847:
        raise ValueError("unexpected nonfinite literal corpus")
    print(len(rows), "typed programs with nonfinite literals, matched bytes and source pairs,", words, "component bit patterns", flush=True)


def check_limits(swift, rust):
    records = subprocess.check_output([swift, "limits"], cwd=root).splitlines()
    programs = [base64.b64decode(line.split()[1]) for line in records]
    expected = [line.split()[0] == b"accepted" for line in records]
    if expected != [False, True, False, True, False, True]:
        raise ValueError("unexpected Swift limits")
    for i, (p, (a, b)) in enumerate(zip(programs, run_pair(swift, rust, ["decode", "--bundled"], programs), strict=True)):
        work, canonical = a.split()
        if base64.b64decode(canonical) != p or b != work + b" " + p.hex().encode():
            raise ValueError(f"bundled program {i}")
    for i, (ok, (a, b)) in enumerate(zip(expected, run_pair(swift, rust, ["cpu", "4", "--bundled"], programs), strict=True)):
        if a != b or a.startswith(b"!") == ok:
            raise ValueError(f"CPU limit {i} Swift {a[:80]!r}, Rust {b[:80]!r}")
    print("Bundled programs", len(programs), "matched at CPU limits", flush=True)
    check_gpu(swift, rust, programs, bundled=True)


def check_gpu(swift, rust, programs, bundled=False):
    sizes = Counter()
    for start in range(0, len(programs), 128):
        batch = programs[start:start+128]
        pairs = run_pair(swift, rust, ["gpu"] + (["--bundled"] if bundled else []), batch)
        for i, (data, (a, b)) in enumerate(zip(batch, pairs, strict=True)):
            for target, x, y in zip(("Metal", "WGSL"), a.split(), b.split(), strict=True):
                left = base64.b64decode(x, validate=True)
                right = bytes.fromhex(y.decode())
                if left != right:
                    pos = next((j for j, (u, v) in enumerate(zip(left, right)) if u != v), min(len(left), len(right)))
                    around = slice(max(0, pos-35), pos+85)
                    raise ValueError(f"{target} shader {start+i} at byte {pos}, {data[:80].hex()}\n"
                                     f"Swift {left[around]!r}\nRust  {right[around]!r}")
                sizes[target] += len(left)
    print("Sources", len(programs), "pairs in bytes", dict(sizes), flush=True)


def through_bridge(swift, switched, cases, valid):
    def compare_answers(args, programs, numeric=False):
        count = 0
        for start in range(0, len(programs), 128):
            inputs = programs[start:start+128]
            data = b"".join(base64.b64encode(p) + b"\n" for p in inputs)
            def lines(driver):
                return subprocess.check_output([driver, *args], input=data, cwd=root).splitlines()
            left, right = lines(swift), lines(switched)
            if args[0] != "placed" and len(left) != len(inputs):
                raise ValueError(f"missing {args} answers at {start}")
            for a, b in zip(left, right, strict=True):
                if a != b and not (numeric and all(same(x, y) for x, y in zip(a.split(), b.split(), strict=True))):
                    raise ValueError(f"bridge {args} answer {count}: {a[:160]!r} != {b[:160]!r}")
                count += 1
        if not count:
            raise ValueError(f"missing bridge results for {args}")
        print("Swift through the bridge", *args, count, "answers", flush=True)

    for driver in (swift, switched):
        emitted = subprocess.check_output([driver, "edge"], cwd=root).splitlines()
        for suffix, output in zip(("metal", "wgsl"), emitted, strict=True):
            if base64.b64decode(output) != (crate / "tests/fixtures" / ("edge." + suffix)).read_bytes():
                raise ValueError(f"shared {suffix} fixture differs in {driver.name}")
    compare_answers(["decode"], [p for _, p in cases])
    compare_answers(["gpu"], [p for p, _ in valid])
    compare_answers(["cpu", "12"], [p for p, work in valid if work <= 1e6], numeric=True)
    compare_answers(["placed"], compiled(swift, sprite_programs()))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--scratch", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--tool-products", type=Path, help="existing release directory containing Modules-tool")
    mode.add_argument("--no-build", action="store_true")
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(exist_ok=True, parents=True)
    if not args.no_build:
        build(out, (args.scratch or out / "build").resolve(), args.tool_products)
    swift, rust = out / ("swift" + exe), out / "target/release/examples" / ("compare" + exe)
    edge = subprocess.check_output([swift, "edge"], cwd=root).splitlines()
    for suffix, reference in zip(("metal", "wgsl"), edge, strict=True):
        if base64.b64decode(reference) != (crate / "tests/fixtures" / ("edge." + suffix)).read_bytes():
            raise ValueError("shared emitter fixture changed in Swift")
    cases = list(corpus(swift))
    programs = [p for tag, p in cases if tag in ("test", "document", "random")]
    valid = compare(swift, rust, itertools.chain(cases, marked(programs), damaged(programs)))
    through_bridge(swift, out / ("switched" + exe), cases, valid)
    check_placed(swift, rust)
    check_limits(swift, rust)
    check_memory(swift, rust)
    probes = compiled(swift, list(operations()))
    condition = "abs(position.x) > 2"
    values = ["position.x", "sin(position.x)", "float(int(position.x))", f"{condition} ? position.x : 22.0"]
    partial = [("partial return", "s", f"LOOM_FILL(s) {{ if ({condition}) {{ return half4({e}); }} }}") for e in values]
    probes.extend(compiled(swift, partial))
    helpers = []
    for i in range(6):
        bound = 16 if i == 0 else 1024
        rhs = "1" if i == 0 else f"f{i-1}()"
        helpers.append(f"int f{i}() {{ return 0; for (int j=0; j<{bound}; j++) {{ int a={rhs}; }} }}")
    helpers.append("LOOM_FILL(s) { float4 v = float4(0); v[f5()] = position.x; return half4(v); }")
    probes.extend(compiled(swift, [("index cost", "s", "\n".join(helpers))]))
    check_cpu(swift, rust, probes, 148)
    check_cpu(swift, rust, [data for data, work in valid if work <= 1e6], 12)
    large = [data for data, work in valid if 1e6 < work < float("inf")]
    if large:
        check_cpu(swift, rust, large, 1)
    check_cpu(swift, rust, [data for data, work in valid if not work < float("inf")], 0)
    check_gpu(swift, rust, [data for data, _ in valid] + probes + list(floats(swift)))


if __name__ == "__main__":
    main()
