import argparse
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare `loomc tool` of the Swift build and of the Rust build on the editing family (loom_write_screen, loom_edit_screen, loom_revert_screen, loom_history, loom_undo, loom_redo, loom_goto and the history of components) on the same JSON sequences. Each sequence runs on its own copy of the same repository and overrides folder for each build. Compared: stdout, stderr, the exit status of every call, then every file left in the overrides folder, byte for byte. Masked, and nothing else: (1) the dates of the history, i.e. the `date` strings of loom_history and the numbers `created` and `date` inside the `.history` files, which are the time of the run; (2) `compileMs`, the time a dry run took to compile. loom_version and loom_pending_changes are not on the Swift loomc of Linux (it answers `unknown tool`): the Rust answers are checked against the answers the Swift sources give a host without versions, and that Swift still refuses them.")
parser.add_argument("out", type=Path, help="directory for the copies of the run")
parser.add_argument("--swift", type=Path, required=True, help="the Swift loomc")
parser.add_argument("--rust", type=Path, required=True, help="the Rust loomc (loom-tools)")
parser.add_argument("--show", type=int, default=6, help="differences to print")
args = parser.parse_args()
out = args.out.resolve()

CARD = 'state title = "Buy"\nText(title).id("price")\n'
HOME = 'state count = 1\nVStack {\n    Text("Hello").id("title").padding(8)\n    Button("Go") { count = count + 1 }\n}\n'
LINES = "".join(f'Text("line {n}")\n' for n in range(40))
BIG = 'state title = "Buy"\n' + LINES
LONG = 'state count = 1\nVStack {\n    // header\n    Text("Tea")\n        .id("title") // the title\n        .padding(8)\n        .font("big")\n    Button("Buy") { count = count + 1 }.id("buy")\n    HStack {\n        Text("a").id("a")\n        Text("b").id("b").padding(2).padding(3)\n    }\n}\n'
SCREENS = {"rich": LONG, "card": CARD, "home": HOME, "long": BIG, "plain": 'Text("Plain")\n'}


def edit(id, old, new, **more):
    return ("loom_edit_screen", {"id": id, "edits": [{"old": old, "new": new}], **more})


def write(id, source, **more):
    return ("loom_write_screen", {"id": id, "source": source, **more})


def ast(id, edits, **more):
    """loom_ast of the Rust build is what Swift answers to loom_edit_screen with the same arguments (Swift's loom_ast hands over to it)."""
    return ("loom_ast", {"id": id, "edits": edits, **more}, "loom_edit_screen")


def hook(function):
    return ("hook", function)


def break_version(number, source):
    def run(folder):
        path = folder / "card.loom.history"
        data = json.loads(path.read_text())
        for version in data["versions"]:
            if version["version"] == number:
                version["source"] = source
        path.write_text(json.dumps(data, separators=(",", ":"), sort_keys=True))
    return run


def corrupt(name, text):
    def run(folder):
        (folder / name).write_text(text)
    return run


def sequences():
    base = [
        write("card", 'state title = "Sell"\nText(title).id("price")\n', request="switch to sell"),
        edit("card", "Sell", "Swap", request="try swap"),
        ("loom_history", {"id": "card"}),
        ("loom_undo", {"id": "card"}),
        ("loom_undo", {"id": "card"}),
        ("loom_undo", {"id": "card"}),
        ("loom_redo", {"id": "card", "steps": 1}),
        ("loom_redo", {"id": "card", "steps": 7}),
        ("loom_redo", {"id": "card"}),
        ("loom_goto", {"id": "card", "version": 1}),
        ("loom_goto", {"id": "card", "version": 1}),
        ("loom_goto", {"id": "card", "version": 0}),
        ("loom_goto", {"id": "card", "version": 9}),
        ("loom_goto", {"id": "card"}),
        ("loom_goto", {"id": "card", "version": -1}),
        ("loom_goto", {"id": "card", "version": 0, "property": "padding"}),
        ("loom_undo", {"id": "card", "steps": True}),
        ("loom_undo", {"id": "card", "steps": 0}),
        ("loom_redo", {"id": "card", "steps": -1}),
        ("loom_redo", {"id": "card", "steps": 1.5}),
        ("loom_revert_screen", {"id": "card"}),
        ("loom_revert_screen", {"id": "card"}),
        ("loom_redo", {"id": "card", "steps": 2}),
        ("loom_history", {"id": "card"}),
        ("loom_read_screen", {"id": "card"}),
    ]
    yield "write, edit, history, undo, redo, goto, revert", {}, base
    yield "rejected writes keep the files", {}, [
        write("card", "Text(missing)\n"),
        write("card", "Text(\"No state\")\n"),
        write("card", ""),
        write("card", 'state title = "A"\nText(title)\n\n\n', request="x" * 5000),
        edit("card", "Nope", "x"),
        edit("card", "e", "x"),
        ("loom_edit_screen", {"id": "card", "edits": []}),
        ("loom_edit_screen", {"id": "card", "edits": [{"old": ""}]}),
        ("loom_edit_screen", {"id": "card"}),
        ("loom_edit_screen", {"id": "card", "edits": [{"op": "set", "element": "price", "parameter": "0", "value": "missing"}]}),
        ("loom_write_screen", {"id": "card"}),
        ("loom_write_screen", {"source": "Text(1)"}),
        write("nowhere", "Text(1)"),
        write("../card", "Text(1)"),
        write("components", "Text(1)"),
        ("loom_edit_screen", {"id": "card", "edits": [{"old": "Buy", "new": "Sell"}], "dry_run": True}),
        write("card", 'state title = "Z"\nText(title)', dry_run=True),
        ("loom_history", {"id": "card"}),
        ("loom_undo", {"id": "card"}),
        ("loom_revert_screen", {"id": "card"}),
        ("loom_history", {"id": "nowhere"}),
        ("loom_history", {"id": "../card"}),
        ("loom_history", {}),
        ("loom_undo", {}),
        ("loom_goto", {"id": "nowhere", "version": 0}),
    ]
    yield "request texts join and long ones are cut", {}, [
        edit("home", "Hello", "One", request="first"),
        edit("home", "One", "Two", request="second"),
        edit("home", "Two", "Three", request="third " * 900),
        edit("home", "Three", "Four", request="fourth " * 900),
        ("loom_history", {"id": "home"}),
        ("loom_goto", {"id": "home", "version": 2}),
        ("loom_goto", {"id": "home", "version": 4}),
        ("loom_read_screen", {"id": "home"}),
    ]
    yield "many versions: the oldest go", {}, [edit("long", f"line {n}", f"row {n}") for n in range(40)] + [
        ("loom_history", {"id": "long"}),
        ("loom_goto", {"id": "long", "version": 1}),
        ("loom_goto", {"id": "long", "version": 38}),
        ("loom_undo", {"id": "long", "steps": 100}),
        ("loom_revert_screen", {"id": "long"}),
        ("loom_redo", {"id": "long", "steps": 100}),
    ]
    yield "an override from before the history", {"card.loom": 'state title = "Old"\nText(title)\n'}, [
        ("loom_history", {"id": "card"}),
        edit("card", "Old", "New", request="newer"),
        ("loom_undo", {"id": "card"}),
        ("loom_undo", {"id": "card"}),
        ("loom_goto", {"id": "card", "version": 1}),
        ("loom_revert_screen", {"id": "card"}),
        ("loom_history", {"id": "card"}),
    ]
    yield "a screen with an override and a history of its own", {}, [
        write("plain", 'Text("A")\n', request="a"),
        write("plain", 'Text("B")\n', request="b"),
        hook(corrupt("plain.loom.history", "{not json")),
        ("loom_history", {"id": "plain"}),
        ("loom_undo", {"id": "plain"}),
        ("loom_goto", {"id": "plain", "version": 1}),
        ("loom_revert_screen", {"id": "plain"}),
        ("loom_history", {"id": "plain"}),
        write("plain", 'Text("C")\n', request="c"),
        ("loom_history", {"id": "plain"}),
    ]
    yield "a version that no longer compiles or fits", {}, [
        write("card", 'state title = "Sell"\nText(title)\n'),
        write("card", 'state title = "Swap"\nText(title)\n'),
        hook(break_version(1, "Text(\n")),
        ("loom_goto", {"id": "card", "version": 1}),
        ("loom_undo", {"id": "card"}),
        hook(break_version(1, 'Text("No state")\n')),
        ("loom_goto", {"id": "card", "version": 1}),
        ("loom_goto", {"id": "card", "version": 0}),
        ("loom_history", {"id": "card"}),
        ("loom_redo", {"id": "card"}),
    ]
    yield "history files that cannot be trusted", {}, [
        write("card", 'state title = "Sell"\nText(title)\n'),
        hook(corrupt("card.loom.history", '{"format":"loom-override-history-v1","id":"home","current":0,"created":0,"versions":[]}')),
        ("loom_history", {"id": "card"}),
        ("loom_undo", {"id": "card"}),
        ("loom_redo", {"id": "card"}),
        ("loom_revert_screen", {"id": "card"}),
        ("loom_history", {"id": "card"}),
        edit("card", "Buy", "Own", request="after the repair"),
        ("loom_history", {"id": "card"}),
    ]
    yield "structural edits install through loom_ast", {}, [
        ast("home", [{"op": "addModifier", "element": "title", "value": "padding(3)"}], request="more padding"),
        ast("home", [{"op": "wrap", "element": "title", "container": "HStack"}], request="wrap"),
        ast("home", [{"op": "set", "element": "title", "parameter": "0", "value": "\"Hi\""}]),
        ast("home", [{"op": "set", "element": "nothing", "parameter": "0", "value": "1"}]),
        ast("home", [{"op": "restore", "element": "title", "prior": "Text(\"x\")"}]),
        ast("home", []),
        ("loom_history", {"id": "home"}),
        ("loom_undo", {"id": "home", "steps": 2}),
        ("loom_redo", {"id": "home"}),
        ("loom_revert_screen", {"id": "home"}),
        ast("home", [{"op": "addModifier", "element": "title", "value": "padding(3)"}], dry_run=True),
        ast("card", [{"op": "set", "element": "price", "parameter": "0", "value": "title"}]),
    ]

    def goto(id, version, element, property=None):
        call = {"id": id, "version": version, "element": element}
        if property is not None:
            call["property"] = property
        return ("loom_goto", call)
    yield "restore an element or a property of an earlier version", {}, [
        edit("home", "padding(8)", "padding(16)", request="more padding"),
        edit("home", "Hello", "Cocoa", request="rename"),
        goto("home", 0, "title", "padding"),
        ("loom_history", {"id": "home"}),
        goto("home", 0, "title", "padding"),
        goto("home", 2, "title"),
        goto("home", 0, "title"),
        goto("home", 1, "title", "content"),
        goto("home", 0, "title", "font"),
        goto("home", 0, "nothing", "padding"),
        goto("home", 9, "title", "padding"),
        ("loom_goto", {"id": "home", "element": "title", "property": "padding"}),
        ("loom_goto", {"id": "home", "version": 0, "element": 3}),
        ("loom_read_screen", {"id": "home"}),
    ]
    yield "restore through comments, several modifiers and nesting", {}, [
        goto("rich", 0, "title", "padding"),
        write("rich", LONG.replace(".padding(8)", ".padding(20)").replace('"Tea"', '"Coffee"'), request="change"),
        goto("rich", 1, "title", "padding"),
        goto("rich", 1, "title", "id"),
        goto("rich", 1, "title", "font"),
        goto("rich", 1, "title"),
        goto("rich", 1, "title", "content"),
        write("rich", LONG.replace("        .padding(8)\n", "").replace("        .font(\"big\")\n", ""), request="drop"),
        goto("rich", 1, "title", "padding"),
        goto("rich", 1, "title", "font"),
        goto("rich", 1, "b", "padding"),
        goto("rich", 1, "a"),
        write("rich", LONG.replace('Text("b").id("b").padding(2).padding(3)', 'Text("b").id("b").padding(4)').replace('.id("title") // the title', '.id("title")'), request="more"),
        goto("rich", 1, "b", "padding"),
        goto("rich", 1, "title", "id"),
        goto("rich", 1, "@Text", "padding"),
        goto("rich", 1, "buy", "padding"),
        ("loom_history", {"id": "rich"}),
    ]
    yield "components: history, undo, goto and revert", {"components.loom": "let pageInset = 24\n"}, [
        ("loom_history", {"id": "components"}),
        ("loom_undo", {"id": "components"}),
        ("loom_redo", {"id": "components"}),
        ("loom_goto", {"id": "components", "version": 0}),
        ("loom_history", {"id": "components"}),
        ("loom_goto", {"id": "components", "version": 1}),
        ("loom_goto", {"id": "components", "version": 5}),
        ("loom_revert_components", {}),
        ("loom_read_components", {}),
        ("loom_redo", {"id": "components"}),
        ("loom_read_components", {}),
    ]


def to_text(data):
    return data.decode("utf-8", "replace")


def mask(text):
    text = re.sub(r'"date" : "[0-9T:Z-]+"', '"date" : DATE', text)
    text = re.sub(r'"compileMs" : [0-9.]+', '"compileMs" : TIME', text)
    return text


def mask_file(name, data):
    if name.endswith(".history"):
        data = re.sub(rb'"(created|date)":[0-9.eE+-]+', rb'"\1":DATE', data)
    return data


def run(program, root, name, call):
    done = subprocess.run([program, "tool", name, json.dumps(call), "--repo", str(root / "repo"), "--overrides", str(root / "ov")], capture_output=True, timeout=300)
    return to_text(done.stdout), to_text(done.stderr), done.returncode


def prepare(path, files):
    if path.exists():
        shutil.rmtree(path)
    folder = path / "repo/packages/Proof/Sources/Proof/Loom"
    folder.mkdir(parents=True)
    (path / "ov").mkdir()
    for id, text in SCREENS.items():
        (folder / f"{id}.loom").write_text(text)
    for name, text in files.items():
        (path / "ov" / name).write_text(text)


def tree(root):
    return {str(p.relative_to(root)): mask_file(p.name, p.read_bytes()) for p in sorted(root.rglob("*")) if p.is_file()}


differ = []
calls = files_checked = sequences_run = 0
for title, files, steps in sequences():
    sequences_run += 1
    roots = {"swift": out / "swift" / str(sequences_run), "rust": out / "rust" / str(sequences_run)}
    for root in roots.values():
        prepare(root, files)
    for step, (name, call, *swift_name) in enumerate(steps):
        if name == "hook":
            for root in roots.values():
                call(root / "ov")
            continue
        calls += 1
        a = run(args.swift, roots["swift"], swift_name[0] if swift_name else name, call)
        b = run(args.rust, roots["rust"], name, call)
        if (mask(a[0]), a[1], a[2]) != (mask(b[0]), b[1], b[2]):
            differ.append((title, step, name, call, a, b))
    left = {side: tree(root / "ov") for side, root in roots.items()}
    files_checked += len(left["swift"])
    if left["swift"] != left["rust"]:
        differ.append((title, -1, "files", {}, (str(sorted(left["swift"])), "", 0), (str(sorted(left["rust"])), "", 0)))
        for key in sorted(set(left["swift"]) | set(left["rust"])):
            if left["swift"].get(key) != left["rust"].get(key):
                differ.append((title, -1, "file " + key, {}, (repr(left["swift"].get(key))[:300], "", 0), (repr(left["rust"].get(key))[:300], "", 0)))

# loom_diff: the Swift loomc of Linux has no render, so the reference is the pair of commands `tree` and `diff` (proven against Swift on macOS by proof/tree.py and proof/diff.py) on the source of each version
def command(root, argv):
    done = subprocess.run([args.rust, *argv, "--repo", str(root / "repo")], capture_output=True, timeout=300)
    return to_text(done.stdout), to_text(done.stderr), done.returncode


diffs = 0
root = out / "rust" / "diff"
prepare(root, {})
sources = [
    HOME,
    HOME.replace("padding(8)", "padding(20)"),
    HOME.replace("Hello", "Hello there, this is a longer text").replace("padding(8)", "padding(20)"),
]
run(args.rust, root, "loom_write_screen", {"id": "home", "source": sources[1], "request": "pad"})
run(args.rust, root, "loom_write_screen", {"id": "home", "source": sources[2], "request": "text"})
rows_of = {}
for number, text in enumerate(sources):
    path = root / f"v{number}.loom"
    path.write_text(text)
    shown = command(root, ["tree", str(path), "--tokens", "64000", "--width", "400", "--json"])
    rows_of[number] = json.loads(shown[0])["elements"]
for before, after, extra in [(0, 1, {}), (0, 2, {}), (1, 2, {}), (2, 0, {}), (1, 1, {}), (0, 2, {"points": 2}), (0, 2, {"color": 3})]:
    pair = []
    for n, number in enumerate((before, after)):
        path = root / f"rows{n}.json"
        path.write_text(json.dumps(rows_of[number]))
        pair.append(str(path))
    flags = []
    for key, flag in (("points", "--points"), ("color", "--color")):
        if key in extra:
            flags += [flag, str(extra[key])]
    expected = json.loads(command(root, ["diff", *pair, *flags, "--json"])[0])["changes"]
    got = run(args.rust, root, "loom_diff", {"id": "home", "version": before, "to": after, **extra})
    calls += 1
    diffs += 1
    if json.loads(got[0]) != {"changes": expected, "ok": True} or got[1] or got[2] != 0:
        differ.append(("diff", 0, "loom_diff", {"version": before, "to": after, **extra}, got, (json.dumps(expected)[:300], "", 0)))
for call in [{"id": "home", "version": 9}, {"id": "home", "version": 0, "to": 9}, {"id": "home"}, {"id": "home", "version": 1.5}, {"id": "nowhere", "version": 0}]:
    calls += 1
    got = run(args.rust, root, "loom_diff", call)
    if json.loads(got[0]).get("ok") is not False or got[2] != 1 or got[1]:
        differ.append(("diff", 0, "loom_diff", call, got, ("an error", "", 1)))
print(f"loom_diff through the history: {diffs} answers equal to the commands tree and diff on the sources of the versions")

# loom_version and loom_pending_changes: the Swift loomc of Linux has neither, the sources give a host without versions these answers
for name, call, expected in [
    ("loom_version", {}, {"ok": True, "tracked": False}),
    ("loom_pending_changes", {}, {"changes": [], "ok": True}),
    ("loom_pending_changes", {"failed": "card", "reason": "x"}, {"error": "card has no change waiting to be redone", "ok": False}),
    ("loom_pending_changes", {"retry": "card"}, {"error": "card has no failed change to retry", "ok": False}),
]:
    root = out / "rust" / "pending"
    prepare(root, {})
    calls += 1
    a = run(args.rust, root, name, call)
    swift = run(args.swift, root, name, call)
    if json.loads(a[0]) != expected or a[1] or a[2] != (0 if expected["ok"] else 1) or "unknown tool" not in swift[0] or swift[2] != 1:
        differ.append(("pending", 0, name, call, a, swift))

print(f"{sequences_run} sequences, {calls} calls, {files_checked} files compared byte for byte: {len(differ)} differ")
for title, step, name, call, a, b in differ[: args.show]:
    print("sequence", title, "step", step, name, json.dumps(call)[:200])
    print("swift", a[2], a[0][:400].replace("\n", " "), a[1][:200])
    print("rust ", b[2], b[0][:400].replace("\n", " "), b[1][:200])
sys.exit(1 if differ else 0)
