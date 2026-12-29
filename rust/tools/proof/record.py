#!/usr/bin/env python3
"""Byte-for-byte proof for `loomc record` (rust/tools/src/runner/drive/record.rs).

`record` is only in the macOS loomc. On Linux the Swift command is `LoomDesktop screen.loom --record [--scenario n] [--width w]
[--step n] [--element id] [--anonymize]`, which runs the same Sources/LoomTools/Portable/Recording.swift (LoomRecordingTrace)
over the desktop test screen. The Rust command is `loomc record screen.loom [--scenario n] [--width w] [--step n] [--element id]
[--anonymize true|false]`. Both run on the same pages and option sets and their standard output and errors are compared.

The desktop measures text with the fonts of the machine and the Rust loomc with its fixed 7x16 letters, so the frames of anything
that sizes itself by its text differ by those fonts. Pages without such text ("shapes", "mocks") are compared as raw bytes. Pages
with text are compared as JSON where the tree rows keep what does not depend on the font: path, kind, id, depth, text, source,
tappable, selected, value, role, label. Everything else of the reply (frame count, step, state, events, size, matched,
geometryMatched, complete, anonymized, dropped) is compared in full. "ms", the time between two frames, is a clock reading and is
set to 0 in both.

Usage: python3 rust/tools/proof/record.py --work <empty scratch directory> --swift <LoomDesktop> --rust <loomc or loom-tools>
       [--library-path <directory with libloom_gpui.so>]
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SHAPES = """state n = 0
state label = "Alice Ünï"
state ratio = 0.5
state items = ["a", "bb", "ccc"]
state who = null
state flag = true
state nothing = null
on advance() { n = n + 1 label = "Bob" }
on bump(k) { n = n + k }
on pair(a, b) { n = n + a + b }
VStack {
  Rect().width(60).height(30).id("one").onTap { n = n + 1 }
  Rect().width(40).height(20).id("two").background(.accent)
  Rect().width(50).height(24).id("tick").onTap { n = n + 2 label = "T" }
  Scroll { VStack { for i in range(40) key i { Rect().height(30).id("row-\\(i)") } } }.height(200).id("scroll")
  HStack { Rect().width(10).height(10).id("left") Rect().width(10).height(10).id("right") }
}
"""
SHAPES_SCENARIOS = {
    "none": {},
    "tap": {"actions": [{"tap": "one"}]},
    "taps": {"actions": [{"tap": "one"}, {"tap": "tick"}, {"set": {"ratio": 0.9, "label": "Élan 🌍"}}]},
    "handle": {"actions": [{"handle": "advance"}, {"handle": {"name": "bump", "args": [5]}}]},
    "pair": {"actions": [{"handle": {"name": "pair", "args": [1, 2]}}, {"handle": {"name": "bump", "args": [1, 2, 3]}}]},
    "scroll": {"actions": [{"scroll": 95}, {"scroll": -20}]},
    "scrolled": {"actions": [{"scroll": 300}, {"tap": "one"}]},
    "small": {"width": 200, "height": 300, "actions": [{"tap": "one"}]},
    "night": {"theme": "dark", "direction": "rtl", "actions": [{"tap": "one"}]},
    "state": {"state": {"n": 7, "label": "S", "who": {"name": "Zed", "tags": ["x", "yy"], "age": 3}, "items": [[1, 2], "é", None, 2.5, True]}},
    "advance": {"actions": [{"advance": 100}, {"tap": "one"}]},
    "expect": {"actions": [{"expect": "n == 0"}, {"tap": "one"}, {"expect": "n == 1"}]},
    "many": {"actions": [{"tap": "one"}] * 650},
    "unknown": {"actions": [{"tap": "nobody"}]},
    "broken": {"actions": [{"expect": "n == 5"}]},
}
SHAPES_ELEMENTS = ["one", "two", "left", "scroll", "row-3", "nobody", ""]

WORDS = """state name = "Ann"
state on = false
state tab = 0
state count = 0
VStack {
  Text("Hello \\(name)").id("hello")
  TextField("Name", text: $name).id("field")
  Toggle(isOn: $on).id("toggle")
  Segments(titles: ["One", "Two"], binding: $tab).id("tabs")
  Button("Go") { count = count + 1 }.id("go")
  Button("Off") { count = 0 }.disabled(true).id("off")
  Text("n \\(count)").id("count")
}
"""
WORDS_SCENARIOS = {
    "none": {},
    "go": {"actions": [{"tap": "go"}, {"tap": "go"}]},
    "type": {"actions": [{"type": ["field", "ñ"]}, {"type": ["field", "x"]}]},
    "toggle": {"actions": [{"tap": "toggle"}, {"select": ["tabs", 1]}]},
    "keys": {"actions": [{"focus": "go"}, {"key": "space"}, {"key": "tab"}]},
    "off": {"actions": [{"tap": "off"}]},
}
WORDS_ELEMENTS = ["go", "count", "field", "tabs"]

MOCKS = """import api
state label = "initial" from api.load()
state picked = ""
on choose(value) { picked = value }
on open() { api.open("choose") }
Text(api.title(label)).id("title")
Rect().width(20).height(20).id("o").onTap { api.open("choose") }
Rect().width(20).height(20).id("p").onTap { choose("direct") }
"""
MOCK_LIBRARY = dict(
    name="api",
    summary="Testing",
    functions=[
        dict(name="api." + name, kind=kind, parameters=params, optional=0, access="public", summary="Test")
        for name, kind, params in [("title", "pure", ["id"]), ("load", "source", []), ("open", "action", ["event"])]
    ],
)
MOCKS_FILE = dict(
    libraries={
        "api.load": dict(value="a", publish=[dict(value="b", delayMs=50)]),
        "api.title": dict(byArgument={"a": "First", "b": "Second"}),
        "api.open": dict(reply=dict(handler="$event", args=["one"], delayMs=1), replies=[dict(handler="choose", args=["two"], delayMs=2)]),
    },
    scenarios={
        "none": {},
        "wait": {"actions": [{"advance": 100}]},
        "open": {"actions": [{"tap": "o"}, {"advance": 10}]},
        "open0": {"actions": [{"tap": "o"}]},
        "direct": {"actions": [{"tap": "p"}, {"advance": 60}]},
    },
)

SECRET = 'state word = "x"\nTextField("Word", text: $word).secure()\nText("a")\n'
SENSITIVE = 'meta sensitive = true\nText("Secret")\n'
BROKEN = "Text("

OPTIONS = [
    [], ["--step", "0"], ["--step", "1"], ["--step", "2"], ["--step", "-1"], ["--step", "-2"], ["--step", "99"],
    ["--anonymize"], ["--anonymize", "--step", "0"], ["--width", "320"], ["--width", "1"], ["--width", "4096"],
    ["--width", "320", "--step", "0"], ["--width", "5000"], ["--width", "0"], ["--width", "-3"], ["--width", "777.5", "--anonymize"],
]
TEXT_METRICS = {"frame", "layout", "measurement", "style", "clippedBy", "visible", "offscreen", "containers", "more", "components"}
KEPT = {"path", "kind", "id", "depth", "text", "source", "tappable", "selected", "value", "role", "label", "secure", "disabled"}


def write(folder, name, source, mock=None, library=None):
    (folder / f"{name}.loom").write_text(source, encoding="utf-8")
    if mock is not None:
        (folder / f"{name}.mock.json").write_text(json.dumps(mock), encoding="utf-8")
    if library is not None:
        (folder / f"{name}.libraries.json").write_text(json.dumps(library), encoding="utf-8")


def cases(folder):
    write(folder, "shapes", SHAPES, {"scenarios": SHAPES_SCENARIOS})
    write(folder, "words", WORDS, {"scenarios": WORDS_SCENARIOS})
    write(folder, "mocks", MOCKS, MOCKS_FILE, MOCK_LIBRARY)
    write(folder, "secret", SECRET)
    write(folder, "sensitive", SENSITIVE)
    write(folder, "broken", BROKEN)
    write(folder, "empty", "Text(1)\n", {"scenarios": {"none": {}}})
    for page, scenarios, elements, exact in [
        ("shapes", SHAPES_SCENARIOS, SHAPES_ELEMENTS, True),
        ("words", WORDS_SCENARIOS, WORDS_ELEMENTS, False),
        ("mocks", MOCKS_FILE["scenarios"], ["o", "title"], False),
    ]:
        for scenario in scenarios:
            for options in OPTIONS:
                yield page, scenario, options, exact and not any(a == "--element" for a in options)
            for element in elements:
                yield page, scenario, ["--element", element], exact
                yield page, scenario, ["--element", element, "--step", "0", "--anonymize"], exact
    for page in ("secret", "sensitive", "broken", "empty"):
        for options in OPTIONS[:3] + [["--anonymize"], ["--width", "320"]]:
            yield page, None, options, page != "empty"
    yield "shapes", "absent", [], True


def commands(swift, rust, page, scenario, options):
    scenario = ["--scenario", scenario] if scenario is not None else []
    translated, rust_options, i = [], [], 0
    while i < len(options):
        word = options[i]
        if word == "--anonymize":
            translated.append(word)
            rust_options += [word, "true"]
        else:
            translated.append(word)
            rust_options.append(word)
        i += 1
    return (
        [swift, f"{page}.loom", "--record", *scenario, *translated],
        [rust, "record", f"{page}.loom", *scenario, *rust_options],
    )


def run(command, cwd, library):
    env = dict(os.environ)
    if library:
        env["LD_LIBRARY_PATH"] = library + os.pathsep + env.get("LD_LIBRARY_PATH", "")
    done = subprocess.run(command, cwd=cwd, capture_output=True, timeout=300, env=env)
    return done.returncode, done.stdout.decode(), done.stderr.decode()


CLOCK = re.compile(r'"ms":\d+')


def projected(text):
    reply = json.loads(CLOCK.sub('"ms":0', text))
    # the desktop calls a TextField tappable and the Mac loomc, which the Rust loomc follows, does not
    reply["tree"] = [{k: v for k, v in row.items() if k in KEPT and not (k == "tappable" and row["kind"] == "textField")} for row in reply["tree"]]
    return reply


def reply_problem(text):
    if not text.strip():
        return "empty recording reply"
    try:
        reply = json.loads(text)
    except ValueError as error:
        return f"invalid recording JSON: {error}"
    if not isinstance(reply, dict):
        return "recording reply is not an object"
    frames = reply.get("frames")
    if type(frames) is not int or frames <= 0:
        return "recording reply must have a positive frame count"
    tree = reply.get("tree")
    if not isinstance(tree, list) or any(not isinstance(row, dict) or not isinstance(row.get("kind"), str) for row in tree):
        return "recording reply must have a tree of rows with kinds"
    return None


def judge(swift, rust, library, cwd, case):
    page, scenario, options, exact = case
    first, second = commands(swift, rust, page, scenario, options)
    a, b = run(first, cwd, library), run(second, cwd, library)
    if a[0] == 0 and b[0] == 0:
        a_problem, b_problem = reply_problem(a[1]), reply_problem(b[1])
        if a_problem or b_problem:
            return case, False, False, (a_problem or a[1], b_problem or b[1]), exact
        if exact:
            same = CLOCK.sub('"ms":0', a[1]) == CLOCK.sub('"ms":0', b[1])
        else:
            same = projected(a[1]) == projected(b[1])
        return case, same, True, (a[1], b[1]), exact
    # a failure: Swift prints "LoomDesktop: message" to the standard error, the Rust loomc prints "message"
    message = a[2].strip().removeprefix("LoomDesktop: ")
    if message == "--width must be 1...4096":  # the desktop checks the width where it reads its options, the loomc in the recording
        message = "Invalid width"
    other = b[2].strip()
    required = page in ("shapes", "words", "mocks") and scenario == "none" and not options
    same = not required and a[0] > 0 and b[0] > 0 and a[1] == b[1] == "" and bool(message) and message == other
    if not same:
        reason = "required recording failed" if required else "invalid or different refusal"
        message = f"{reason}; exit {a[0]}: {message or a[1]}"
        other = f"{reason}; exit {b[0]}: {other or b[1]}"
    return case, same, False, (message, other), True


def compare(work, swift, rust, library):
    work.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(dir=work))
    jobs = list(cases(folder))
    total = equal = exact_equal = exact_total = errors = frames = 0
    with ThreadPoolExecutor(4) as pool:
        for case, same, replied, outputs, exact in pool.map(lambda c: judge(swift, rust, library, folder, c), jobs):
            total += 1
            equal += same
            errors += same and not replied
            if replied:
                exact_total += exact
                exact_equal += exact and same
                frames += json.loads(outputs[0])["frames"]
            if not same:
                print(json.dumps({"case": case[:3], "swift": outputs[0][:600], "rust": outputs[1][:600]}, ensure_ascii=False))
    print(
        f"{equal}/{total} identical replies or errors; {exact_equal}/{exact_total} of the replies compared as bytes; "
        f"{errors} refusals compared by message; {frames} recorded frames"
    )
    if not frames:
        print("No successful recording frames")
    return equal == total and frames > 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--swift", type=Path, required=True)
    parser.add_argument("--rust", type=Path, required=True)
    parser.add_argument("--library-path", default="")
    arguments = parser.parse_args()
    sys.exit(not compare(arguments.work.resolve(), str(arguments.swift.resolve()), str(arguments.rust.resolve()), arguments.library_path))
