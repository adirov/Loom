#!/usr/bin/env python3
"""Byte-for-byte proof for the Rust reconciliation of screen overrides (rust/tools/src/overrides/{policy,watcher_policy,reconciler,module_catalog}.rs).

The real Swift files (OverrideReconciliationPolicy, OverrideReconciler, OverrideWatcherPolicy, ModuleCatalog, and the record, merge,
signing and file-rule files they sit on) are built with swiftc. Only what lies outside them is stubbed (reconcile/stub_head.swift):
the Loom compiler (a source with BROKEN does not compile; the state is its `state NAME` lines), SHA-256, the file reader, and the
screen resolver, whose methods are cut from the real ScreenResolver.swift and ModuleOverrides.swift.

The same seeded scripts (random folders, build and ABI changes, edits, conflicts, locks, junk files, redo marks) run through Swift
and through rust/tools/examples/reconcile_dump.rs and catalog_dump.rs, on a fixed clock (step N is at 1700000000 + 10N). Each step
prints the answers, every file in the override folder (bytes, signatures included) and every record; the outputs are compared.

Usage: python3 rust/tools/proof/reconcile.py --work <empty scratch directory> [--seeds N]
"""

import argparse
import random
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PORTABLE = ROOT / "Sources/LoomUI/Portable"
HERE = Path(__file__).resolve().parent / "reconcile"
CARGO = ROOT / "rust"

REAL = ["OverrideRecord", "OverrideHistory", "OverrideStorageDecoders", "OverrideMerge", "OverrideSigning", "OverrideFileRules", "OverrideReconciliationPolicy",
        "OverrideReconciler", "OverrideWatcherPolicy", "ModuleCatalog"]


def hexs(text):
    return text.encode("utf-8").hex()


def swift_sources(work):
    directory = work / "swift"
    directory.mkdir(parents=True, exist_ok=True)
    for name in REAL:
        text = (PORTABLE / f"{name}.swift").read_text()
        text = "\n".join(line for line in text.splitlines() if line.strip() != "import LoomCore") + "\n"
        (directory / f"{name}.swift").write_text(text)
    screen_id = (ROOT / "Sources/LoomCore/ScreenIDModel.swift").read_text()
    (directory / "ScreenIDModel.swift").write_text(screen_id)
    resolver = (PORTABLE / "ScreenResolver.swift").read_text()
    modules = (PORTABLE / "ModuleOverrides.swift").read_text()

    def between(text, start, end):
        a = text.index(start)
        return text[a:text.index(end, a)]

    locked = between(resolver, "    public func isLocked(", "    public var basePrelude")
    rest = between(resolver, "    public static func signatureURL", "    public func compile(_ source: String)")
    rest = re.sub(r"    public func skinRefusal.*?(?=    public func writeOverride\(id: String, binary)", "", rest, flags=re.S)
    rest = rest.replace("let now = Date()", "let now = Date(timeIntervalSince1970: Clock.now)")
    tail = between(resolver, "    func readSource", "    public func resolve(id: String, bundled source: String)")
    body = HERE.joinpath("stub_resolver_head.swift").read_text() + locked + rest + tail + "}\n"
    # LoomOverrideReconciler and the policy use `LoomScreenResolver.isValidScreenId` and `.rejection`, all inside the cut.
    storage = (PORTABLE / "OverrideStorage.swift").read_text()
    inits = storage[:storage.index("public struct LoomOverrideHistoryStore")]
    (directory / "StorageInits.swift").write_text(inits)
    stub = HERE.joinpath("stub_head.swift").read_text() + "\n" + HERE.joinpath("sha.part").read_text() + body
    (directory / "Stub.swift").write_text(stub)
    binary = directory / "reconcile_swift"
    files = sorted(str(p) for p in directory.glob("*.swift")) + [str(HERE / "main.swift")]
    files = [f for f in files if not f.endswith("/main.swift")] + [str(HERE / "main.swift")]
    subprocess.run(["swiftc", "-O", "-swift-version", "5", "-o", str(binary), *files], check=True)
    return binary


def rust_examples(work):
    subprocess.run(["cargo", "build", "--release", "-p", "loom-tools", "--example", "reconcile_dump", "--example", "catalog_dump", "-j", "6"],
                   cwd=CARGO, check=True)
    target = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=CARGO, check=True,
                            capture_output=True, text=True)
    import json
    directory = Path(json.loads(target.stdout)["target_directory"]) / "release/examples"
    return directory / "reconcile_dump", directory / "catalog_dump"


# ---------------------------------------------------------------- scripts

TEMPLATE = ["state on = false", "state n = 0", "VStack {", '    Text("title")', '    Text("one")', '    Text("two")', '    Text("three")',
            '    Text("four")', '    Text("five")', '    Text("six")', "    Toggle(value: on)", "}"]
WORDS = ["alpha", "beta", "gamma", "delta", "title", "Title", "my title", "fixed"]
IDS = ["s", "t", "m.x", "auth.l", "u-1", "a_b"]


def mutate(rng, text):
    lines = text.split("\n")
    for _ in range(rng.choice([1, 1, 1, 2, 3])):
        kind = rng.random()
        index = rng.randrange(len(lines))
        if kind < 0.45:
            lines[index] = f'    Text("{rng.choice(WORDS)}")'
        elif kind < 0.65:
            lines.insert(index, f'    Text("{rng.choice(WORDS)}")')
        elif kind < 0.8 and len(lines) > 4:
            del lines[index]
        elif kind < 0.9:
            lines[index] = lines[index] + " "
        else:
            lines.insert(index, "state extra = 1")
    if rng.random() < 0.08:
        lines.append("BROKEN")
    if rng.random() < 0.05 and len(lines) > 2:
        lines = [line for line in lines if not line.startswith("state n")]
    return "\n".join(lines)


def reconcile_script(seed):
    rng = random.Random(seed)
    bases = {}
    old = {}
    out = []
    ids = rng.sample(IDS, rng.randint(2, 4))

    def emit(*fields):
        out.append("\t".join(fields))

    def base(id_):
        if id_ in bases:
            old.setdefault(id_, []).append(bases[id_])
        text = mutate(rng, bases.get(id_, "\n".join(TEMPLATE)))
        bases[id_] = text
        emit("base", hexs(id_), hexs(text))

    for id_ in ids:
        emit("base", hexs(id_), hexs("\n".join(TEMPLATE)))
        bases[id_] = "\n".join(TEMPLATE)
    build = 100
    for _ in range(rng.randint(25, 45)):
        r = rng.random()
        id_ = rng.choice(ids + ["ghost"])
        if r < 0.22:
            current = bases.get(id_)
            source = mutate(rng, current or "\n".join(TEMPLATE))
            pick = rng.random()
            if pick < 0.75 and current is not None:
                given = hexs(current)
            elif pick < 0.88 and old.get(id_):
                given = hexs(rng.choice(old[id_]))
            else:
                given = "-"
            emit("write", hexs(id_), hexs(source), hexs(rng.choice(["", "rename", "make it red", "x" * 3000])), given)
        elif r < 0.30:
            base(id_)
        elif r < 0.34:
            if id_ in bases:
                old.setdefault(id_, []).append(bases[id_])
                del bases[id_]
            emit("base", hexs(id_), "-")
        elif r < 0.42:
            build += rng.choice([0, 1, 1, 2])
            abi = rng.choice(["a", "b"]) * 64
            emit("version", hexs(str(build)), hexs(abi), str(rng.choice([0, 0, 3, 7])), "0" if rng.random() < 0.06 else "1")
        elif r < 0.46:
            emit("served", hexs(id_), "-" if rng.random() < 0.4 else hexs("c" * 64))
        elif r < 0.52:
            emit("recon_all", "-" if rng.random() < 0.6 else ",".join(rng.sample(ids, rng.randint(1, len(ids)))))
        elif r < 0.64:
            emit("recon", hexs(id_))
        elif r < 0.70:
            emit("stale", "-" if rng.random() < 0.6 else ",".join(rng.sample(ids, rng.randint(1, len(ids)))))
        elif r < 0.74:
            emit("redo", hexs(id_))
        elif r < 0.78:
            emit("fail", hexs(id_), hexs(rng.choice(["", "no title", "y" * 1500])))
        elif r < 0.82:
            emit("retry", hexs(id_))
        elif r < 0.85:
            emit("prev", hexs(id_))
        elif r < 0.88:
            emit("lock", "-" if rng.random() < 0.4 else hexs(rng.choice(["auth.", "s", "m."])))
        elif r < 0.93:
            name = rng.choice(["components.loom", "x.default.loom", "bad id.loom", ".hid.loom", "e.loomb", "s.loom", "t.loom.record",
                               "m.x.loom.sig", "a_b.loom.record.sig", "s.loom.record", "u-1.loom"])
            data = rng.choice([b"hello", b"\xff\xfe\xfd", b"state on = 0\n", b"", b"{}"])
            emit("raw", hexs(name), data.hex())
        elif r < 0.95:
            emit("del", hexs(rng.choice([f"{i}.loom" for i in ids] + [f"{i}.loom.record" for i in ids] + [f"{i}.loom.sig" for i in ids])))
        elif r < 0.98:
            names = rng.sample(["a.loom", "components.loom", "b.loom.record", "c.loom.sig", ".h.loom", "d.default.loom", "e.loomb", "f.txt"],
                               rng.randint(0, 4))
            emit("snapshot", ";".join(f"{hexs(n)}={rng.choice([b'one', b'two', b'']).hex()}" for n in names))
        else:
            emit("reload")
    emit("recon_all", "-")
    emit("stale", "-")
    return "\n".join(out) + "\n"


NEWLINES = ["\n", "\r", "\u000b", "\u000c", "\u0085", "\u2028", "\u2029", "\r\n"]
SPACES = [" ", "\t", "\u00a0", "\u2003", "\u3000", "  "]


def catalog_source(rng, names):
    lines = []
    for _ in range(rng.randint(0, 5)):
        r = rng.random()
        pad = rng.choice(SPACES) * rng.randint(0, 2)
        if r < 0.5:
            lines.append(f'{pad}import "./{rng.choice(names)}.loom"')
        elif r < 0.65:
            lines.append(f'{pad}meta {rng.choice(SPACES)}sensitive{rng.choice(["=", " = ", "="])}{rng.choice(["true", "false", ""])}')
        elif r < 0.75:
            lines.append(f'{pad}\u0301import "./{rng.choice(names)}.loom"')
        elif r < 0.85:
            lines.append(f'Text("é import \\"./{rng.choice(names)}.loom\\"")')
        else:
            lines.append(rng.choice(["Spacer()", "state x = 1", "import ui"]))
    separator = rng.choice(NEWLINES)
    return separator.join(lines)


def catalog_script(seed):
    rng = random.Random(seed * 7919 + 1)
    names = ["news", "row", "safe", "late", "vault", "x1", "x2", "x3"]
    out = []
    files = {}

    def emit(*fields):
        out.append("\t".join(fields))

    def put(path):
        text = catalog_source(rng, names)
        raw = text.encode("utf-8")
        if rng.random() < 0.05:
            raw += b"\xff"
        files[path] = raw
        emit("put", hexs(path), raw.hex())

    for name in rng.sample(names, rng.randint(3, 7)):
        put(f"d1/{name}.loom")
    for _ in range(rng.randint(0, 2)):
        put(f"d2/{rng.choice(names)}.loom")
    for _ in range(rng.randint(10, 22)):
        r = rng.random()
        if r < 0.3:
            screens = rng.sample(sorted(p for p in files if p.endswith(".loom")), rng.randint(1, min(4, len(files))))
            pairs = {}
            for path in screens:
                pairs[Path(path).stem] = path
            emit("update", ";".join(f"{k}={v}" for k, v in pairs.items()), ",".join(rng.sample(names, rng.randint(0, 2))))
        elif r < 0.5:
            put(rng.choice([f"d1/{rng.choice(names)}.loom", f"d2/{rng.choice(names)}.loom", f"d1/{rng.choice(names)}.test.loom",
                            f"d1/{rng.choice(names)}.default.loom", "d1/.hidden.loom", "d1/bad id.loom"]))
        elif r < 0.6:
            emit("del", hexs(rng.choice(sorted(files)))) if files else None
        elif r < 0.7:
            emit("locked", "-" if rng.random() < 0.5 else rng.choice(["news", "x", "late"]))
        elif r < 0.9:
            text = "\n".join(catalog_source(rng, names) for _ in range(2)).encode("utf-8")
            emit("text", text.hex())
        else:
            emit("query")
    emit("query")
    return "\n".join(out) + "\n"


def sweep_script():
    """Every BMP character as a separator and as the space before `import`, as in `testEveryNewlineAndSpaceSeparatesDeclarations`."""
    out = []
    for value in range(0x10000):
        if 0xD800 <= value <= 0xDFFF:
            continue
        c = chr(value)
        for text in (f'Text("é"){c}import "./a.loom"{c}import "./b.loom"', f'Spacer()\n{c}{c}import "./a.loom"',
                     f"Spacer(){c}  meta  sensitive=true{c}Spacer()", f"Spacer()\n{c}meta sensitive = true", f'Spacer(){c}\u0301import "./a.loom"'):
            out.append("text\t" + text.encode("utf-8").hex())
    return "\n".join(out) + "\n"


def run(command, name, work):
    out = work / "out"
    out.mkdir(exist_ok=True)
    result = subprocess.run(command, capture_output=True, text=True, errors="replace")
    (out / name).write_text(result.stdout)
    if result.returncode != 0:
        print(f"{name}: exit {result.returncode}\n{result.stderr[-2000:]}")
    return result.stdout


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", required=True)
    parser.add_argument("--seeds", type=int, default=150)
    args = parser.parse_args()
    work = Path(args.work).resolve()
    work.mkdir(parents=True, exist_ok=True)
    swift = swift_sources(work)
    reconcile_rust, catalog_rust = rust_examples(work)
    scripts = work / "scripts"
    scripts.mkdir(exist_ok=True)
    differences = 0
    steps = 0
    lines = 0
    cases = [("reconcile", seed) for seed in range(args.seeds)] + [("catalog", seed) for seed in range(args.seeds)] + [("catalog", "sweep")]
    for kind, seed in cases:
        name = f"{kind}-{seed}"
        script = scripts / f"{name}.txt"
        script.write_text(sweep_script() if seed == "sweep" else (reconcile_script(seed) if kind == "reconcile" else catalog_script(seed)))
        steps += script.read_text().count("\n")
        folders = {}
        for side in ("swift", "rust"):
            folder = work / "folders" / f"{side}-{name}"
            folders[side] = folder
            folder.mkdir(parents=True, exist_ok=True)
        swift_out = run([str(swift), kind, str(script), str(folders["swift"])], f"{name}.swift", work)
        rust_out = run([str(reconcile_rust if kind == "reconcile" else catalog_rust), str(script), str(folders["rust"])], f"{name}.rust", work)
        lines += swift_out.count("\n")
        if swift_out != rust_out or not swift_out:
            differences += 1
            a, b = swift_out.splitlines(), rust_out.splitlines()
            for index in range(max(len(a), len(b))):
                if index >= len(a) or index >= len(b) or a[index] != b[index]:
                    print(f"DIFF {name} line {index}:\n  swift: {a[index][:300] if index < len(a) else '<end>'}\n  rust:  {b[index][:300] if index < len(b) else '<end>'}")
                    break
    print(f"cases {len(cases)}  steps {steps}  output lines {lines}  differences {differences}")
    sys.exit(1 if differences else 0)


if __name__ == "__main__":
    main()
