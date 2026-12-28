import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from command_replies import budget_command_reply

parser = argparse.ArgumentParser(description="Compare `loomc tool loom_tree|loom_why|loom_query|loom_budget` of the Rust build with the Rust commands `tree`, `query` and `budget` (already proven against Swift by proof/tree.py, query.py and budget.py) on the screens of the repository: stdout, stderr and the exit status. The Swift loomc of Linux has none of these four tools and none of these commands (they are macOS-only), so the macOS commands are the reference behind them.")
parser.add_argument("out", type=Path, help="directory for the screens of the run and the two answers")
parser.add_argument("--swift", type=Path, help="the Swift loomc: its answers to the other tools are not compared, it is only checked that it still refuses these four on this host")
parser.add_argument("--rust", type=Path, required=True, help="the Rust loomc (loom-tools)")
parser.add_argument("--sources", nargs="*", default=["Tests/Fixtures", "Devkit/desktop/demo", "Devkit/desktop/fixtures"], help="folders of the repository whose .loom files become screens")
parser.add_argument("--limit", type=int, default=0, help="use only the first N screens")
parser.add_argument("--show", type=int, default=6, help="differences to print")
args = parser.parse_args()
repo = Path(__file__).resolve().parents[3]
out = args.out.resolve()
root = out / "repo"
folder = root / "packages/Proof/Sources/Proof/Loom"
overrides = root / "overrides"
if root.exists():
    shutil.rmtree(root)
folder.mkdir(parents=True)
overrides.mkdir(exist_ok=True)
for source in args.sources:
    for path in sorted((repo / source).glob("*.loom")):
        if re.fullmatch(r"[A-Za-z0-9_.-]+", path.stem) and not path.stem.endswith((".test", ".mock")):
            for sibling in path.parent.glob(path.stem + ".*"):
                if sibling.suffix in (".loom", ".json", ".loomb"):
                    shutil.copy(sibling, folder / sibling.name)
# the screens the host lists: library modules are not screens of a tool
listed = subprocess.run([args.rust, "tool", "loom_list_screens", "{}", "--repo", str(root), "--overrides", str(overrides)], capture_output=True, check=True)
screens = sorted(item["id"] for item in json.loads(listed.stdout)["screens"])
if args.limit:
    screens = screens[: args.limit]

# a changed copy of some screens as overrides, so that loom_diff has two versions to compare
changed = []
for id in screens[::7]:
    text = (folder / f"{id}.loom").read_text(errors="replace")
    new = re.sub(r"\.padding\((\d+)\)", lambda m: f".padding({int(m.group(1)) + 9})", text, count=1)
    if new == text:
        new = re.sub(r'Text\("([^"\\]+)"', lambda m: f'Text("{m.group(1)} and some longer words"', text, count=1)
    if new != text:
        (overrides / f"{id}.loom").write_text(new)
        changed.append(id)

def element_edits(id):
    """Structural edits on the first elements of the screen that have an id of their own."""
    shown = subprocess.run([args.rust, "tool", "loom_tree", json.dumps({"screen": id}), "--repo", str(root), "--overrides", str(overrides)], capture_output=True)
    try:
        found = [r["id"] for r in json.loads(shown.stdout)["elements"] if r.get("id") and not r["id"].startswith(("@", "vstack@", "text@"))]
    except (ValueError, KeyError):
        return []
    edits = []
    for element in found[:2]:
        edits += [{"op": "addModifier", "element": element, "value": "padding(3)"}, {"op": "wrap", "element": element, "container": "HStack"}]
    return edits


CALLS = []
for id in screens:
    CALLS += [
        ("loom_tree", {"screen": id}),
        ("loom_tree", {"screen": id, "tokens": 300}),
        ("loom_tree", {"screen": id, "element": "@0"}),
        ("loom_tree", {"screen": id, "element": "nothing"}),
        ("loom_why", {"screen": id, "element": "@0", "question": "why this position"}),
        ("loom_why", {"screen": id, "element": "@1", "question": "is the text truncated"}),
        ("loom_why", {"screen": id, "element": "@1", "question": "what color"}),
        ("loom_why", {"screen": id, "element": "@1", "question": "why"}),
        ("loom_query", {"screen": id, "selector": "kind=text"}),
        ("loom_query", {"screen": id, "selector": "kind=text and truncated"}),
        ("loom_query", {"screen": id, "selector": "kind=button", "tokens": 400}),
        ("loom_budget", {"screen": id}),
    ]
for id in screens:
    CALLS += [
        ("loom_diff", {"id": id, "version": 0}),
        ("loom_diff", {"id": id, "version": 0, "to": 0}),
        ("loom_diff", {"id": id, "version": 0, "points": 2, "color": 3}),
        *[("loom_ast", {"id": id, "edits": [edit]}) for edit in element_edits(id)],
        ("loom_task", {"screen": id, "goal": "truncation", "budget": 2}),
        ("loom_task", {"screen": id, "goal": "overflow", "budget": 1, "tokens": 500}),
    ]
CALLS += [
    ("loom_diff", {"id": screens[0], "version": 5}),
    ("loom_ast", {"id": screens[0], "edits": [{"old": "a", "new": "b"}]}),
    ("loom_task", {"screen": screens[0], "goal": "truncation", "budget": 0}),
    ("loom_tree", {}),
    ("loom_tree", {"screen": "nope"}),
    ("loom_query", {"screen": screens[0]}),
    ("loom_why", {"screen": screens[0], "element": "@0"}),
]


def rows(id, folder_args):
    out, err, code = run(["tree", id, "--tokens", "64000", "--width", "400", "--json"], folder_args)
    return json.loads(out)["elements"] if code == 0 else None


def diff_reference(call):
    """loomc diff of the two trees: version 0 is the bundled file, the current version the override."""
    id = call["id"]
    if call.get("version") != 0 or call.get("to", 0) != 0 and "to" in call:
        return None
    before = rows(id, [])
    if before is None:
        return None
    after = before
    if "to" not in call and id in changed:
        # the override lives outside the repo: tree takes it by path
        after = json.loads(run(["tree", str(overrides / f"{id}.loom"), "--tokens", "64000", "--width", "400", "--json"])[0] or "null")
        after = after and after["elements"]
        if after is None:
            return None
    pair = []
    for n, value in enumerate((before, after)):
        path = out / f"rows{n}.json"
        path.write_text(json.dumps(value))
        pair.append(str(path))
    flags = []
    for key, flag in (("points", "--points"), ("color", "--color")):
        if key in call:
            flags += [flag, str(call[key])]
    answer, err, code = run(["diff", *pair, *flags, "--json"])
    return answer, err, code


def command(name, call):
    """The equivalent `loomc` command line, and a function that turns its answer into the tool answer."""
    screen = str(overrides / f"{call['screen']}.loom") if call.get("screen") in changed else call.get("screen")
    if name == "loom_budget":
        return ["budget", screen]
    if name == "loom_query":
        return ["query", screen, call["selector"]] + (["--tokens", str(call["tokens"])] if "tokens" in call else [])
    line = ["tree", screen]
    for key in ("element", "question", "tokens"):
        if key in call:
            line += [f"--{key}", str(call[key])]
    return line


def run(argv, extra=()):
    done = subprocess.run([args.rust, *argv, "--repo", str(root), *extra], capture_output=True, timeout=300)
    return done.stdout.decode("utf-8", "replace"), done.stderr.decode("utf-8", "replace"), done.returncode


def tool(name, call):
    argv = ["tool", name, json.dumps(call)]
    if name != "loom_ast":
        return run(argv, ["--overrides", str(overrides)])
    with tempfile.TemporaryDirectory(dir=out) as isolated:
        if call["id"] in changed:
            shutil.copy2(overrides / f"{call['id']}.loom", isolated)
        return run(argv, ["--overrides", isolated])


def reference(name, call):
    if name == "loom_diff":
        got = diff_reference(call)
        if got is None:
            return None
        value = json.loads(got[0])
        return json.dumps({"changes": value["changes"], "ok": True}), got[1], 0
    if name == "loom_ast":
        out_, err, code = run(["ast", str(overrides / f"{call['id']}.loom") if call["id"] in changed else call["id"], json.dumps(call["edits"]), "--json"])
        value = json.loads(out_)
        if code == 0:
            # the tool answers the check report of the edit, whose diff is the command's diff
            return json.dumps({"diff": value["diff"], "ok": True}), err, 0
        return json.dumps({"error": value.get("error"), "ok": False}), err, 1
    if name == "loom_task":
        goal = call["goal"]
        line = ["task", str(overrides / f"{call['screen']}.loom") if call["screen"] in changed else call["screen"], goal, str(call["budget"]), "--json"] + (["--tokens", str(call["tokens"])] if "tokens" in call else [])
        out_, err, code = run(line)
        value = json.loads(out_)
        value["ok"] = "error" not in value
        return json.dumps(value), err, 0 if value["ok"] else 1
    if "screen" not in call or call["screen"] not in screens or (name == "loom_query" and "selector" not in call) or (name == "loom_why" and not {"element", "question"} <= call.keys()):
        # argument errors are the tool's own: the commands have no such words
        return None
    out, err, code = run([*command(name, call), "--json"])
    try:
        value = json.loads(out)
    except ValueError:
        return out, err, code
    if name == "loom_budget":
        value, code = budget_command_reply(value, code)
    if code == 0 or "error" in value:
        value["ok"] = "error" not in value
    return json.dumps(value, indent=2), err, 0 if value["ok"] else 1


def normal(name, text):
    # loom_budget reports wall-clock samples: the measured values and the samples are compared for presence only.
    try:
        value = json.loads(text)
    except ValueError:
        return text
    if name == "loom_budget" and isinstance(value.get("measured"), dict):
        value["measured"] = {k: 0 for k in value["measured"]}
    return json.dumps(value, indent=2)


def canonical(text):
    try:
        return json.dumps(json.loads(text), indent=2)
    except ValueError:
        return text


differ = []
checked = 0
for name, call in CALLS:
    a = tool(name, call)
    if name == "loom_ast" and a[2] == 0 and "diff" in json.loads(a[0]):
        # the tool answers the check report of the edit: its diff is compared with the command's, the rest of the report is the tool's own
        a = (json.dumps({"diff": json.loads(a[0])["diff"], "ok": True}), a[1], 0)
    b = reference(name, call)
    if b is None:
        # argument errors: only that the tool refuses with a one-line error and exit status 1
        ok = a[2] == 1 and json.loads(a[0]).get("ok") is False and a[1] == ""
        b = a
    else:
        checked += 1
        ok = (normal(name, canonical(a[0])), a[1], a[2]) == (normal(name, canonical(b[0])), b[1], b[2])
    if not ok:
        differ.append((name, call, a, b))
print(f"{len(screens)} screens, {len(CALLS)} calls ({checked} against a command): {len(differ)} differ")
kinds = {}
for name, *_ in differ:
    kinds[name] = kinds.get(name, 0) + 1
print("differing by tool:", kinds)
for name, call, a, b in differ[: args.show]:
    print("call   ", name, json.dumps(call))
    print("tool   ", a[2], a[0][:300].replace("\n", " "), a[1][:200])
    print("command", b[2], b[0][:300].replace("\n", " "), b[1][:200])
if args.swift:
    refused = 0
    for name in ("loom_tree", "loom_why", "loom_query", "loom_budget"):
        done = subprocess.run([args.swift, "tool", name, json.dumps({"screen": screens[0]}), "--repo", str(root)], capture_output=True)
        refused += "unknown tool" in done.stdout.decode() and done.returncode == 1
    print(f"Swift loomc of this host refuses {refused} of the 4 tools")
sys.exit(1 if differ else 0)
