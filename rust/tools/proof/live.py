import argparse
import os
import random
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

if __package__:
    from .command_replies import read_replies
else:
    from command_replies import read_replies

parser = argparse.ArgumentParser(description="Compare the Rust live-reload logic with LiveChange.swift and the real LoomLiveRegistry: seeded questions about file changes, and seeded scripts of file events.")
parser.add_argument("out", type=Path, help="directory for the build products and the answers")
parser.add_argument("--seed", type=int, default=4622)
parser.add_argument("--questions", type=int, default=20000, help="random LoomLiveChange questions")
parser.add_argument("--scripts", type=int, default=120, help="scripts of file events for the registry")
parser.add_argument("--steps", type=int, default=24, help="file events in each script")
parser.add_argument("--jobs", type=int, default=12, help="registry scripts in parallel")
parser.add_argument("--built", action="store_true", help="use the programs of an earlier run")
args = parser.parse_args()
if args.questions < 0 or args.scripts < 0 or not (args.questions or args.scripts):
    parser.error("use nonnegative counts and request at least one question or script")
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
here = Path(__file__).resolve().parent / "live"
repo = Path(__file__).resolve().parents[3]
rng = random.Random(args.seed)
swift_change = out / "swift-change"
swift_registry = out / "swift-livedump"
cargo_target = out / "target"
rust_change = cargo_target / "release/examples/live_change_dump"
rust_registry = cargo_target / "release/examples/live_dump"


def run(command, **options):
    subprocess.run(command, check=True, **options)


def build():
    swiftc = os.environ.get("SWIFTC", "swiftc")
    swift = os.environ.get("SWIFT", "swift")
    source = out / "change-source"
    source.mkdir(exist_ok=True)
    shutil.copy(here / "change.swift", source / "main.swift")
    run([swiftc, "-O", "-package-name", "loom", "-suppress-warnings", "-module-cache-path", out / "cache", source / "main.swift", repo / "Sources/LoomTools/Portable/LiveChange.swift", "-o", swift_change])
    # The registry is built inside a copy of the package with one more executable target, because it needs the
    # package-level members of LoomTools.
    package = out / "package"
    if package.exists():
        shutil.rmtree(package)
    package.mkdir()
    files = subprocess.run(["git", "-C", repo, "ls-files", "-z"], check=True, capture_output=True).stdout
    archive = subprocess.Popen(["tar", "-c", "--null", "-T", "-"], cwd=repo, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    extract = subprocess.Popen(["tar", "-x", "-C", package], stdin=archive.stdout)
    archive.stdin.write(files)
    archive.stdin.close()
    archive.stdout.close()
    extract.wait()
    archive.wait()
    (package / "Sources/LiveDump").mkdir()
    shutil.copy(here / "registry.swift", package / "Sources/LiveDump/main.swift")
    manifest = (package / "Package.swift").read_text()
    mark = "if portableOnly {\n    for target in package.targets where target.type == .test"
    assert mark in manifest
    manifest = manifest.replace(mark, 'package.targets.append(.executableTarget(name: "livedump", dependencies: ["LoomTools", "LoomCore", "LoomUI"], path: "Sources/LiveDump"))\n' + mark)
    (package / "Package.swift").write_text(manifest)
    environment = dict(os.environ, LOOM_PORTABLE="1")
    run(["bash", package / "Scripts/build-rust.sh"], env=environment)
    run([swift, "build", "--scratch-path", out / "swift-build", "--package-path", package, "--product", "livedump"], env=environment)
    shutil.copy(out / "swift-build/debug/livedump", swift_registry)
    run(["cargo", "build", "--release", "--locked", "--manifest-path", repo / "rust/tools/Cargo.toml", "--example", "live_change_dump", "--example", "live_dump"], env=dict(os.environ, CARGO_TARGET_DIR=str(cargo_target)))


def hexed(text):
    return text.encode("utf-8").hex() if text else "-"


# ---- the questions about one change -------------------------------------------------------------------------------

PARTS = ["root", "a", "b", ".build", "Resources", "families", "ru.lproj", "экран one", "x y", "one", "oneMore", "deep", "packages", "Sources"]
NAMES = ["screen", "a", "экран", "chat", "theme", "prelude", "libraries", "Localizable", "other", "parts", "a.b", "x"]
EXTENSIONS = [".loom", ".loom", ".loom", ".mock.loom", ".test.loom", ".mock.json", ".json", ".strings", "", ".LOOM", ".loom.orig", ".mock.loom.loom", ".test.loom.loom", ".loomb"]


def path():
    kind = rng.random()
    if kind < 0.04:
        return rng.choice(["", "/", "/.loom", "/a/.loom", "//a//b.loom", "/a/./b.loom", "/a/b.loom/", "/Localizable.strings", "/a/Localizable.strings", "/a/b/../c.loom"])
    parts = [rng.choice(PARTS) for _ in range(rng.randint(0, 4))]
    name = rng.choice(NAMES) + rng.choice(EXTENSIONS)
    if name.startswith("Localizable"):
        name = "Localizable.strings"
    return "/" + "/".join(parts + [name])


def qhex(text):
    return "x" + text.encode("utf-8").hex()


def question():
    shared = [path() for _ in range(4)]
    rules = [rng.choice(shared) if rng.random() < 0.75 else None for _ in range(3)]
    families = rng.choice(["/" + "/".join(rng.choice(PARTS) for _ in range(rng.randint(1, 2))) + "/", "/root/Resources/families/", "/root/Resources/families", None])
    pool = shared + [path() for _ in range(6)]
    if families:
        pool.append(families + rng.choice(NAMES) + ".loom")
        pool.append(families + "nested/" + rng.choice(NAMES) + rng.choice(EXTENSIONS))
    changes = rng.sample(pool, rng.randint(0, min(6, len(pool))))
    ids = [rng.choice(NAMES) for _ in range(rng.randint(0, 4))]
    known = set(rng.sample(NAMES, rng.randint(0, 5)))
    locations = []
    for name in ids:
        candidates = [p for p in pool if p.endswith(".loom")]
        locations.append(name + "\t" + (rng.choice(candidates) if candidates and rng.random() < 0.8 else path()))
    for change in changes:
        if rng.random() < 0.5:
            base = change.rsplit("/", 1)[-1]
            stem = base.rsplit(".", 1)[0] if "." in base[1:] else base
            locations.append(stem + "\t" + change)
    def field(value):
        return "~" if value is None else qhex(value)

    def items(values):
        values = list(values)
        return ",".join(qhex(v) for v in values) if values else "-"
    indexed = [p for p in pool if rng.random() < 0.5]
    dependents = set(rng.sample(NAMES, rng.randint(0, 3)))
    return " ".join([str(int(rng.random() < 0.2)), field(rules[0]), field(rules[1]), field(rules[2]), field(families), items(changes), items(indexed),
                     items(locations), qhex(rng.choice(pool)), items(known), items(dependents), str(int(rng.random() < 0.3))])


# ---- the scripts of file events -------------------------------------------------------------------------------------

DIR = "packages/App/Sources/App"
SCREENS = ["home", "chat", "list", "a.b"]
SUBSCRIPTIONS = SCREENS + [".source:" + s for s in SCREENS] + [".mocks", ".libraries", ".appearance", ".prelude"]
THEMES = ['{}', '{"colors": {"a": "#fff", "b": "#00112233"}}', '{"fonts": {"title": {"size": 20, "weight": "bold"}}}', '{"fonts": {"title": {"size": 20.5, "weight": "bold"}}, "colors": null}',
          '{"fonts": {"title": {"size": 20}}}', '[1]', '{', '', '{"colors": {"a": 1}}', '{"colors": {"a": "#fff"}, "extra": [1, 2]}', '{"fonts": null, "colors": {}}', '{"colors": "x"}']
LIBRARIES = ["standard", "x1", "x2"]
PRELUDES = ["", "// p1", "// p2"]


def screen_text(kind, k):
    if kind == "ok":
        return f'Text("{k}")'
    if kind == "fail":
        return "Text(FAIL)"
    if kind == "import":
        return 'import "./m.loom"\nText(v)'
    if kind == "sub":
        return 'import "./sub/n.loom"\nText(v)'
    if kind == "missing":
        return 'import "./missing.loom"\nText(v)'
    return 'import "../outside.loom"\nText(v)'


def script(steps):
    lines = []
    n = [0]

    def unique():
        n[0] += 1
        return f"s{n[0]}"

    def write(rel, text):
        lines.append(f"W {rel} {hexed(text)}")

    def source_for(sid):
        kind = rng.choice(["ok", "ok", "ok", "fail", "import", "import", "sub", "missing", "outside"])
        return screen_text(kind, unique())
    touched = []

    def mutate():
        op = rng.random()
        sid = rng.choice(SCREENS)
        if op < 0.30:
            rel = f"{DIR}/{sid}.loom"
            write(rel, source_for(sid))
        elif op < 0.38:
            rel = f"{DIR}/{sid}.loom"
            lines.append(f"D {rel}")
        elif op < 0.46:
            rel = f"{DIR}/{rng.choice(['m', 'sub/n'])}.loom"
            write(rel, rng.choice([f'let v = "{unique()}"', "let v = FAIL", 'let v = "module-same"']))
        elif op < 0.50:
            rel = f"{DIR}/{rng.choice(['m', 'sub/n'])}.loom"
            lines.append(f"D {rel}")
        elif op < 0.58:
            rel = f"{DIR}/{sid}.mock.{rng.choice(['json', 'loom'])}"
            write(rel, rng.choice(["{}", "Text(\"mock\")"]))
        elif op < 0.62:
            rel = f"{DIR}/{sid}.mock.{rng.choice(['json', 'loom'])}"
            lines.append(f"D {rel}")
        elif op < 0.68:
            rel = "theme.json"
            write(rel, rng.choice(THEMES))
        elif op < 0.70:
            rel = "theme.json"
            lines.append(f"D {rel}")
        elif op < 0.75:
            rel = "libraries.json"
            write(rel, rng.choice(LIBRARIES))
        elif op < 0.77:
            rel = "libraries.json"
            lines.append(f"D {rel}")
        elif op < 0.82:
            rel = "Resources/prelude.loom"
            write(rel, rng.choice(PRELUDES))
        elif op < 0.84:
            rel = "Resources/prelude.loom"
            lines.append(f"D {rel}")
        elif op < 0.87:
            rel = f"Resources/families/{rng.choice(['f', 'g'])}.loom"
            write(rel, "// family")
        elif op < 0.93:
            language = rng.choice(["en", "ru"])
            rel = f"Localizations/{language}.lproj/Localizable.strings"
            write(rel, "\n".join(f"{k}={rng.choice(['one', 'два', 'x=y', ''])}" for k in rng.sample(["k1", "k2", "k3"], rng.randint(0, 3))) + "\n")
        elif op < 0.96:
            rel = rng.choice(["packages/Other/Sources/O/home.loom", "packages/App/Sources/Dup/chat.loom", "packages/App/Sources/App/.hid.loom", "packages/App/Sources/App/x.test.loom", "packages/App/.build/z.loom"])
            if rng.random() < 0.7:
                write(rel, screen_text("ok", unique()))
            else:
                lines.append(f"D {rel}")
        else:
            rel = f"{DIR}/{sid}.loom"
            write(rel, 'Text("same")')
        touched.append(rel)

    initial = []
    for sid in SCREENS:
        if rng.random() < 0.7:
            initial.append(f"{DIR}/{sid}.loom")
            write(initial[-1], source_for(sid))
    write(f"{DIR}/m.loom", f'let v = "{unique()}"')
    write(f"{DIR}/sub/n.loom", f'let v = "{unique()}"')
    lines.append("E 1 " + " ".join(initial + [f"{DIR}/m.loom", f"{DIR}/sub/n.loom"]))
    for name in rng.sample(SUBSCRIPTIONS, rng.randint(2, 7)):
        lines.append(f"SUB {name}")
    registered = set()
    for sid in SCREENS:
        if rng.random() < 0.6:
            registered.add(sid)
            write(f"bundle/Loom/{sid}.loom", rng.choice([screen_text("ok", "same"), screen_text("ok", unique())]))
            lines.append(f"REG {sid} bundle/Loom/{sid}.loom")
    lines.append("DUMP start")
    for _ in range(steps):
        touched.clear()
        action = rng.random()
        if action < 0.10:
            sid = rng.choice(SCREENS)
            if sid not in registered:
                registered.add(sid)
                bundled = rng.choice([screen_text("ok", "same"), screen_text("ok", unique())])
                write(f"bundle/Loom/{sid}.loom", bundled)
                lines.append(f"REG {sid} bundle/Loom/{sid}.loom")
                lines.append(f"DUMP register {sid}")
                continue
        if action < 0.18:
            name = rng.choice(SUBSCRIPTIONS)
            lines.append(rng.choice([f"SUB {name}", f"UNSUB {name}"]))
            lines.append(f"DUMP subscription {name}")
            continue
        for _ in range(rng.choice([0, 1, 1, 1, 2, 3])):
            mutate()
        extra = rng.choice([[], [], [], [f"{DIR}/zzz.loom"], ["x.swift"], ["packages/App/.build/q.loom"], [f"{DIR}/{rng.choice(SCREENS)}.loom"]])
        rescan = int(rng.random() < 0.12)
        lines.append((f"E {rescan} " + " ".join(dict.fromkeys(touched + extra))).rstrip())
        lines.append(f"DUMP event {len(touched)} {rescan}")
    return "\n".join(lines).replace("E 1 \n", "E 1\n") + "\n"


def canonical(dump):
    """The Swift registry walks a Set of observed ids, so the order of the `.source:` notifications of one
    pass is not defined; runs of them are put in order before the two answers are compared."""
    lines = []
    for line in dump.split("\n"):
        if line.startswith(" order "):
            ids, run = [], []
            for id in line[len(" order "):].split(" "):
                if id.startswith(".source:"):
                    run.append(id)
                else:
                    ids += sorted(run) + [id]
                    run = []
            line = " order " + " ".join(ids + sorted(run))
        lines.append(line)
    return "\n".join(lines)


def complete_dump(text, dump):
    fields = "order notes compiles snaps prelude libraries paths mocks sources open strings".split()
    lines = iter(dump.split("\n"))
    commands = (line[5:] for line in text.splitlines() if line.startswith("DUMP "))
    for step, command in enumerate(commands, 1):
        if next(lines, None) != f"step {step} {command}":
            return False
        for field in fields:
            if not next(lines, "").startswith(f" {field} "):
                return False
    return list(lines) == [""]


def execute(index):
    text = script(args.steps)
    work = out / "scripts" / str(index)
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True)
    (work / "script.txt").write_text(text)
    answers = {}
    succeeded = True
    for name, program in (("swift", swift_registry), ("rust", rust_registry)):
        root = work / f"root-{name}"
        root.mkdir()
        done = subprocess.run([program, work / "script.txt", root], capture_output=True, text=True, timeout=600)
        if done.returncode:
            succeeded = False
            (work / f"{name}.err").write_text(f"exit {done.returncode}\n{done.stderr[-2000:]}")
        answers[name] = canonical(done.stdout)
        (work / f"{name}.txt").write_text(answers[name])
    return index, succeeded and answers["swift"] == answers["rust"] and complete_dump(text, answers["swift"])


if not args.built:
    build()
different = []
if args.questions > 0:
    asked = [question() for _ in range(args.questions)]
    questions = out / "questions.txt"
    questions.write_text("\n".join(asked) + "\n")
    for name, program in (("swift", swift_change), ("rust", rust_change)):
        with open(questions) as source, open(out / f"questions-{name}.txt", "w") as answer:
            subprocess.run([program], stdin=source, stdout=answer, check=True)
    swift_answers = read_replies(out, "questions-swift", asked)
    rust_answers = read_replies(out, "questions-rust", asked)
    different = [i for i, (a, b) in enumerate(zip(swift_answers, rust_answers)) if a != b]
    print(f"LiveChange: {len(asked)} questions, {len(swift_answers)} Swift answers, {len(rust_answers)} Rust answers, {len(different)} differences")
    for i in different[:5]:
        print("  question", asked[i], "\n  swift   ", swift_answers[i], "\n  rust    ", rust_answers[i])

with ThreadPoolExecutor(args.jobs) as pool:
    results = list(pool.map(execute, range(args.scripts)))
bad = [i for i, same in results if not same]
total = sum((out / "scripts" / str(i) / "swift.txt").read_text().count("step ") for i, _ in results)
print(f"LoomLiveRegistry: {len(results)} scripts, {total} steps, {len(bad)} differences" + (f" (scripts {bad[:10]})" if bad else ""))
sys.exit(1 if different or bad else 0)
