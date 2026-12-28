#!/usr/bin/env python3
"""Byte-for-byte proof for the rest of the Rust screen resolver (rust/tools/src/overrides/{resolver,checks,module_overrides}.rs).

The real Swift LoomScreenResolver (Sources/LoomUI/Portable/ScreenResolver.swift) runs with the real Loom compiler and the real
LoomLibraries/LoomScreenContract, built by SwiftPM as the executable target `resolverdump` (rust/tools/proof/resolver/main.swift)
in a scratch copy of the repository (this script adds the target and Sources/ResolverDump to the copy). The same seeded scripts run through
rust/tools/examples/resolver_dump.rs. A script is a fresh override folder and a list of steps: configuration (trust, signatures,
versioning, locked screens, skins, the prelude lookup), signed writes, tampering, resolve / validate / refusals / version problems /
components / baseline text / the .loomb refusals; plus stand-alone checks of the library violation (sync and async actions, sensitive
functions, every trust) and of the screen contract. Every line carries the answer, the record, every file of the folder with its
SHA-256, and the lookup log. The outputs are compared.

Not covered: a sensitive function in a source that is compiled (the Swift compiler refuses it while compiling, the Rust compiler does
not know sensitivity: the Rust resolver refuses it in the violation check, with another message).

Usage: python3 rust/tools/proof/resolver.py --work <empty scratch directory> [--seeds N] [--seed N]
Needs: the repository copy at --repo (default: this one) with the Rust bridge built (Scripts/build-rust.sh) and swift on the PATH.
"""

import argparse
import random
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
TARGET = """package.targets.append(.executableTarget(name: "resolverdump", dependencies: ["LoomCore", "LoomCompiler", "LoomTools", "LoomUI"], path: "Sources/ResolverDump"))
package.products.append(.executable(name: "resolverdump", targets: ["resolverdump"]))
"""

BUNDLED = ['state query = ""\nText("served")', 'meta width = 320\nstate query = ""\nstate n = 1\nText("served")',
           'meta sensitive = true\nstate query = ""\nText("served")', 'state query = ""\nstate n = 1\nVStack { Text("a") Text("b") }']
CANDIDATES = ['state query = ""\nText("changed")', 'state query = ""\nstate n = 2\nText("changed")', 'Text("changed")', 'Text(', 'import events\nstate query = ""\nText("a").onTap { events.send("x") }',
              'import lab\nstate query = ""\nText("a").onTap { await lab.ask("x") }', 'import lab\nstate query = ""\nText(lab.peek())', 'import lab\nstate query = ""\nText("a").onTap { lab.root() }',
              'state query = ""\nstate n = 1\nVStack { Text("c") }', 'meta sensitive = true\nstate query = ""\nText("x")', 'import journal\nstate query = ""\nText("a").onTap { journal.print("x") }']
COMPONENTS = ['let pad = 20', 'let pad = 8\nlet gap = 2', '']
SKINS = ['state query = ""\nVStack { Text("styled") }', 'Text("styled")', 'meta width = 320\nstate query = ""\nstate n = 1\nText("s")', 'state query = ""\nstate n = 1\nVStack { Text("a") Text("b") }']
REQUESTS = ['', 'bigger', 'make it red\nand bigger', 'é😀']
STATES = ['state a = 1', 'state a = "x"', 'state a = [1, 2]', 'state a = true', 'state a = 1.5', 'state b = 2', 'state a = null', '']
LAB = ['lab.pay(1)', 'lab.root()', 'lab.secret()', 'lab.peek()', 'await lab.ask("x")', 'await lab.askpay("x")', 'events.send("x")', 'journal.print("x")']


def h(text):
    return text.encode("utf-8").hex()


def line(kind, **fields):
    parts = [kind]
    for key, value in fields.items():
        parts.append(f"{key}={'-' if value is None else h(str(value)) if not isinstance(value, bool) else h('true' if value else 'false')}")
    return " ".join(parts)


def cfg_step(rng):
    options = [
        {"trust": rng.choice(["user", "app"])}, {"grants": rng.choice([True, False])}, {"require": rng.choice([True, False])}, {"key": rng.choice([True, False])},
        {"versioning": rng.choice([True, False])}, {"screen": rng.choice(["1", "2"])}, {"locked": rng.choice(["", "news", "chat", "news,chat"])},
        {"lookup": rng.choice(BUNDLED[:2] + ["Text("])}, {"nolookup": "x"}, {"prelude": rng.choice(["let pad = 8", "let x = 1"])},
        {"skin": rng.choice([True, True, False]), "skin_replacement": rng.choice(SKINS), "skin_failed": rng.random() < 0.2, "skin_locked": rng.random() < 0.2,
         "skin_protected": rng.choice(["", "news", "chat"]), "skin_protectedPrelude": rng.random() < 0.5, "skin_official": rng.random() < 0.5},
    ]
    return line("cfg", **rng.choice(options))


def step(rng):
    ident = rng.choice(["news", "news", "news", "chat", "../x", "components"])
    roll = rng.random()
    if roll < 0.25:
        return line("write", id=ident, source=rng.choice(CANDIDATES), request=rng.choice(REQUESTS), base=rng.choice([None, rng.choice(BUNDLED)]))
    if roll < 0.40:
        return line("resolve", id=ident, bundled=rng.choice(BUNDLED))
    if roll < 0.50:
        return cfg_step(rng)
    if roll < 0.56:
        return line("validate", id=ident, source=rng.choice(CANDIDATES), bundled=rng.choice(BUNDLED))
    if roll < 0.60:
        return line("active", id=ident)
    if roll < 0.64:
        return line("problem", id=ident)
    if roll < 0.70:
        return line("refusal", id=ident, bundled=rng.choice(BUNDLED))
    if roll < 0.75:
        return line("components", source=rng.choice(COMPONENTS + [None]))
    if roll < 0.78:
        return line("binary", id=ident)
    if roll < 0.82:
        return line("raw", name=rng.choice(["news.loomb", "news.loom", "news.loom.record", "components.loom"]), hex=rng.choice(["01", h("Text(\"x\")"), h("state query = \"\"\nText(\"raw\")"), "ff"]))
    if roll < 0.87:
        return line("remove", name=rng.choice(["news.loom.sig", "news.loom.record", "news.loom", "news.loomb", "components.loom.sig", "news.loom.record.sig"]))
    if roll < 0.90:
        return line("removeOverride", id=ident)
    if roll < 0.93:
        name = rng.choice(["bundled/news.loom", "bundled/other.loom"])
        return line("baseline", id="news", file=name, text=rng.choice(BUNDLED))
    return line("resolve", id="news", bundled=rng.choice(BUNDLED))


def script(rng):
    out = ["script", cfg_step(rng), cfg_step(rng)]
    out.append(line("cfg", versioning=rng.random() < 0.6, screen="1"))
    for _ in range(rng.randrange(8, 26)):
        out.append(step(rng))
    return out


def violation_script(rng, count):
    out = ["script"]
    for _ in range(count):
        calls = [rng.choice(LAB) for _ in range(rng.randrange(1, 4))]
        awaited = [c for c in calls if c.startswith("await")]
        plain = [c for c in calls if not c.startswith("await") and c not in ("lab.peek()", "lab.secret()")]
        pure = [c for c in calls if c in ("lab.peek()", "lab.secret()")]
        body = "\n".join(plain + awaited)
        head = f'Text({pure[0]})' if pure else 'Text("a")'
        imports = "import lab\nimport events\nimport journal\n"
        source = f'{imports}state query = ""\n{head}.onTap {{ {body} }}' if body else f'{imports}state query = ""\n{head}'
        out.append(line("violation", source=source, trust=rng.choice(["app", "user", "untrusted"]), refuse=rng.choice([True, False])))
    return out


def contract_script(rng, count):
    out = ["script"]

    def page():
        text = "\n".join(rng.sample(STATES[:-1], rng.randrange(0, 3)))
        meta = rng.choice(["", "", "meta contractVersion = 2\n"])
        ident = rng.choice(["", ".id(\"a\")", ".id(\"b\")"])
        return f'{meta}{text}\nText("x"){ident}'
    for _ in range(count):
        out.append(line("contract", a=page(), b=page()))
    return out


def run(command, **kwargs):
    print("+", " ".join(map(str, command)), flush=True)
    return subprocess.run(command, check=True, **kwargs)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--work", required=True)
    parser.add_argument("--seeds", type=int, default=300)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--repo", default=str(ROOT))
    arguments = parser.parse_args()
    repo, work = Path(arguments.repo), Path(arguments.work)
    work.mkdir(parents=True, exist_ok=True)
    package = repo / "Package.swift"
    text = package.read_text()
    if "resolverdump" not in text:
        marker = "if portableOnly {\n    for target in package.targets where"
        package.write_text(text.replace(marker, TARGET + marker, 1))
    (repo / "Sources/ResolverDump").mkdir(exist_ok=True)
    (repo / "Sources/ResolverDump/main.swift").write_text((Path(__file__).parent / "resolver/main.swift").read_text())
    scripts = []
    for index in range(arguments.seeds):
        scripts += script(random.Random(arguments.seed * 100003 + index))
    for index in range(8):
        scripts += violation_script(random.Random(arguments.seed * 7919 + index), 60)
    for index in range(4):
        scripts += contract_script(random.Random(arguments.seed * 104729 + index), 60)
    (work / "scripts.txt").write_text("\n".join(scripts) + "\n")
    for name in ("swift", "rust"):
        (work / name).mkdir(exist_ok=True)
    run(["swift", "build", "--scratch-path", str(work / "swift-build"), "--product", "resolverdump", "-j", "6"], cwd=repo)
    run(["cargo", "build", "--release", "-p", "loom-tools", "--example", "resolver_dump"], cwd=repo / "rust")
    swift_out = work / "swift.out"
    rust_out = work / "rust.out"
    with open(swift_out, "w") as out:
        run([str(work / "swift-build/debug/resolverdump"), str(work / "scripts.txt"), str(work / "swift")], stdout=out)
    with open(rust_out, "w") as out:
        run([str(repo / "rust/target/release/examples/resolver_dump"), str(work / "scripts.txt"), str(work / "rust")], stdout=out)
    a, b = swift_out.read_text().splitlines(), rust_out.read_text().splitlines()
    differences = [(i, x, y) for i, (x, y) in enumerate(zip(a, b)) if x != y] + ([(len(a), "", "")] if len(a) != len(b) else [])
    print(f"lines: swift {len(a)}, rust {len(b)}; differences: {len(differences)}")
    for i, x, y in differences[:10]:
        print(f"--- line {i}\nswift: {x[:600]}\nrust:  {y[:600]}")
    sys.exit(1 if differences else 0)


if __name__ == "__main__":
    main()
