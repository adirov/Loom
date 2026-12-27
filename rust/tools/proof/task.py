import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

GOALS = ("fix spacing", "Field INSET", "truncation", "target size", "contrast", "clip", "overlap", "overflow", "align")
LIMITS = {key: 1e9 for key in ("cpuMs", "firstFrameMs", "frameMs", "hitches", "memoryMB", "prepareMs")}


def run(program, args, folder):
    done = subprocess.run([str(program), "task", *args], cwd=folder, capture_output=True, timeout=120)
    return done.returncode, done.stdout.decode(), done.stderr.decode()


def in_order(output):
    """Swift prints dictionaries with a new order of keys in every process: put the known ones in one order."""
    code, out, err = output
    field = r'(?:\\"(?:line|column|text|message)\\": (?:\d+|\\"(?:[^"\\]|\\\\\\.|\\\\\\\\|\\[^"])*?\\"))'

    def fields(match):
        return "[[" + ", ".join(sorted(re.findall(field, match[0]))) + "]]"

    out = re.sub(rf"\[\[{field}(?:, {field})*\]\]", fields, out)
    index = r"UserInfo=\{(NSJSONSerializationErrorIndex=\d+), (NSDebugDescription=.*?\.)\}"
    return code, *(re.sub(index, r"UserInfo={\2, \1}", text) for text in (out, err))


def copy(root, folder):
    """The documents with everything beside them. Their own budgets measure time, so every copy gets one without limits."""
    names = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True).stdout.decode().split("\0")
    places = {os.path.dirname(name) for name in names if name.endswith(".loom")}
    for name in names:
        file = root / name
        if os.path.dirname(name) in places and not name.endswith((".swift", ".rs")) and file.is_file() and file.stat().st_size < 1 << 20:
            (folder / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(file, folder / name)
    screens = sorted(name for name in names if name.endswith(".loom") and not name.endswith((".test.loom", ".mock.loom")))
    for name in screens:
        (folder / name).with_suffix(".budget.json").write_text(json.dumps(LIMITS))
    return screens


def boxed(source):
    """Every text in a box of one size, so that the layout doesn't depend on how wide its letters are."""
    out, start = [], 0
    for found in re.finditer(r"\bText\(", source):
        if found.start() < start:
            continue
        depth, at, quoted = 1, found.end(), False
        while depth and at < len(source):
            char = source[at]
            if char == "\\" and quoted:
                at += 1
            elif char == '"':
                quoted = not quoted
            elif not quoted:
                depth += (char == "(") - (char == ")")
            at += 1
        out.append(source[start:at] + ".frame(width: 60, height: 16)")
        start = at
    return "".join(out) + source[start:]


PAGES = {
    "page.loom": 'VStack(spacing: 7) {\n    Text("Hello").id("t")\n    Text("World")\n}\n',
    "two.loom": 'VStack(spacing: 7) {\n    HStack(spacing: 13) {\n        Rect().width(20).height(20)\n        Rect().width(20).height(20)\n    }.id("row")\n    Rect().width(40).height(20)\n}\n',
    "wide.loom": 'VStack {\n    Rect().frame(width: 900, height: 20).id("wide")\n    Rect().width(900).height(20)\n}\n',
    "clip.loom": 'ZStack {\n    VStack {\n        Rect().frame(width: 50, height: 20).offset(x: 40).id("in")\n        Rect().width(50).height(20).offset(x: 40)\n    }.frame(width: 100, height: 100).clip().id("box")\n}\n',
    "scrolled.loom": 'ScrollView {\n    VStack(spacing: 5) {\n        for i in range(9) { Rect().frame(width: 50, height: 190).id("row-\\(i)") }\n        Rect().frame(width: 700, height: 20).id("wide")\n    }\n}.id("scroll")\n',
    "lazy.loom": 'ScrollView {\n    List(spacing: 3) {\n        for i in range(200) key i { HStack(spacing: 6) { Rect().width(9).height(39) }.frame(height: 39).id("row-\\(i)") }\n    }\n}.fillWidth().fillHeight().id("scroll")\n',
    "posed.loom": 'VStack(spacing: 10) {\n    Rect().width(30).height(300).rotation(90).id("turned")\n    Rect().width(300).height(30).scale(2).id("large")\n    Rect().width(30).height(30).offset(x: 390).id("moved")\n    HStack { Button("x") { emit("x") }.width(20).height(20) }.scale(2)\n}\n',
    "hidden.loom": 'VStack(spacing: 10) {\n    HStack(spacing: 7) { Rect().width(9).height(9) }.opacity(0)\n    HStack(spacing: 9) { Rect().width(9).height(9) }.hidden(true)\n    Button("x") { emit("x") }.width(9).height(9).disabled(true)\n    Toggle(value: true).frame(width: 10, height: 10)\n    ZStack { Rect().width(50).height(50) Rect().width(50).height(50) }\n}\n',
    "field.loom": 'state name = ""\nVStack(alignment: .leading) { TextField(text: $name).width(330).height(30).id("name") }.width(400)\n',
    "over.loom": 'VStack(spacing: -10) { Rect().width(50).height(50).id("a") Rect().width(50).height(50).id("b") }\n',
    "align.loom": 'VStack(spacing: 4, alignment: .leading) {\n    Rect().width(80).height(20).id("a")\n    Rect().width(80).height(20).padding(leading: 9).offset(x: 9).id("b")\n}\n',
    "colors.loom": 'VStack {\n    Text("Pale").foreground("#EEEEEE").id("pale")\n    Text("Title").font("largeTitle").foreground("#888888")\n    Text("Small").foreground("#888888")\n}.background("#FFFFFF")\n',
    "small.loom": 'HStack {\n    Button("x") { emit("x") }.width(10).height(10).id("x")\n    Rect().width(12).height(40).onTap { emit("y") }\n}\n',
    "state.loom": 'state open = true\nVStack(spacing: 9) {\n    if open { Rect().width(20).height(20).id("a") }\n    Rect().width(20).height(20)\n}.id("list")\n',
    "state.test.loom": 'test "shown" { expect(element("a").visible) }\ntest "hidden" { set(open: false) expect(!element("a").exists) }\n',
    "failing.loom": 'VStack(spacing: 9) {\n    Rect().width(20).height(20).id("a")\n    Rect().width(20).height(20)\n}\n',
    "failing.test.loom": 'test "no" { expect(element("a").frame.y == 1) }\ntest "tap" { tap("b") }\n',
    "empty.loom": "",
    "broken.loom": 'VStack(spacing: 7) {\n    Text("Hello"\n',
    "unknown.loom": "VStack(spacing: gap) { Text(\"a\") }\n",
    "secret.loom": 'meta sensitive = true\nVStack(spacing: 7) { Text("a") Text("b") }\n',
    "mocked.loom": 'state rows = []\nVStack(spacing: 5) {\n    for row in rows key row { Rect().width(20).height(10) }\n}\n',
    "mocked.mock.json": '{"state": {"rows": [1, 2, 3]}}',
    "badmock.loom": 'VStack(spacing: 5) { Rect().width(2).height(2) }\n',
    "badmock.mock.json": '{"state": {"missing": 1}}',
    "nomock.loom": 'VStack(spacing: 5) { Rect().width(2).height(2) }\n',
    "nomock.mock.json": "{",
    "badbudget.loom": 'VStack(spacing: 5) { Rect().width(2).height(2) }\n',
    "badbudget.budget.json": '{"speed": 1}',
    "bad name.loom": 'Text("a")\n',
    "plain.txt": 'Text("a")\n',
    "parts.loom": 'component Part() { VStack(spacing: 5) { Rect().width(9).height(9) Rect().width(9).height(9) } }\n',
    "imports.loom": 'import "./parts.loom"\nVStack(spacing: 7) {\n    Part()\n    Part()\n}\n',
    "inner.loom": 'component Part() { VStack(spacing: 5) { Rect().width(9).height(9) Rect().width(9).height(9) } }\nHStack(spacing: 7) {\n    Part()\n    Part()\n}\n',
}


def variants(*edits):
    return ["--variants", json.dumps([{"edits": list(group)} for group in edits])]


def edit(op, element, **fields):
    return dict(op=op, element=element, **fields)


def calls():
    spacing = ["page.loom", "spacing", "3"]
    yield from ([], ["page.loom"], ["page.loom", "spacing"], [*spacing, "4"], ["nowhere.loom", "spacing", "3"], [".", "spacing", "3"])
    for goal in ("", "faster", "spacing and align", "SPACING", "Überlappung", "größer spacing"):
        yield ["page.loom", goal, "3"]
    for budget in ("0", "1", "12", "13", "-1", "x", "", "1.5", "+3", "1000001", "99999999999999999999"):
        yield ["page.loom", "spacing", budget]
        yield [*spacing, "--tokens", budget]
    for tokens in ("255", "256", "300", "64000", "64001"):
        yield ["two.loom", "spacing", "3", "--tokens", tokens]
    yield ["page.loom", "spacing " * 200, "3", "--tokens", "256"]
    for extra in (["--element"], ["--element", "t"], ["--element", ""], ["--element", "none"], ["--element", "--json"], ["--dark"], ["--trust", "app"],
                  ["--profile", "."], ["--tokens"], ["--tokens", "300", "--tokens", "400"], ["--repo", "nowhere"], ["--repo"], ["-x"]):
        yield [*spacing, *extra]
    yield ["two.loom", "spacing", "5", "--element", "row"]
    yield ["two.loom", "spacing", "5", "--element", "@0"]
    for text in ("", "[", "x", "[]", "[]x", "[1", "[1 2]", "[,]", "[1,,2]", "[null]", "[1]", "[false]", '["a"]', "[[]]", "{}", "null", "1.5", '"a"', "true", "[tru]", "[nulx]", "é",
                 "[\n  }", '[{"edits"', '[{"edits" 1}]', "[{'a':1}]", "[{1:2}]", '[{"a"}]', '[{"x":[]}]', '[{"edits":[]}]', '[{"edits":3}]', '[{"edits":null}]', '[{"edits":[null]}]',
                 '[{"edits":[1]}]', '[{"edits":[{"op":1}]}]', '[{"edits":[{"op":null}]}]', '[{"edits":[{"op":[]}]}]', '[{"edits":[{"old":"a"}]}]', '[{"edits":[{"op":"a",}]}]',
                 '[{"edits":[{"op":"\\q"}]}]', '[{"edits":[{"op":"a\nb"}]}]', "[" * 600):
        yield [*spacing, "--variants", text]
    group = [edit("set", "@1:1", parameter="spacing", value="8")]
    yield [*spacing, *variants(*[group] * 13)]
    yield [*spacing, *variants(*[group] * 12)]
    yield [*spacing, *variants(group, group)]
    for value in ("8", "9", "nope", "'", '"a/b"', "(", "-1"):
        yield [*spacing, *variants([edit("set", "@1:1", parameter="spacing", value=value)])]
    for op in (edit("unknown", "t"), edit("removeModifier", "t", modifier="id"), edit("removeModifier", "t", modifier="frame"), edit("set", "", parameter="spacing", value="8"),
               edit("set", "missing", parameter="spacing", value="8"), dict(op="restore"), dict(op="set"), edit("removeModifier", "@9:9", modifier="frame")):
        yield [*spacing, *variants([op])]
        yield [*spacing, "--element", "t", *variants([op], group)]
    yield ["state.loom", "spacing", "4", *variants([edit("set", "list", parameter="spacing", value="11")], [edit("removeModifier", "a", modifier="height")])]
    yield ["page.loom", "spacing", "2", *variants([edit("removeModifier", "t", modifier="id")])]


def main():
    parser = argparse.ArgumentParser(description="Compare the task command of the Swift and the Rust tools byte for byte.")
    parser.add_argument("swift", type=Path)
    parser.add_argument("rust", type=Path)
    parser.add_argument("diff", type=Path)
    parser.add_argument("--jobs", type=int, default=3)
    options = parser.parse_args()
    programs = [options.swift.resolve(), options.rust.resolve()]
    root = Path(__file__).resolve().parents[3]
    with tempfile.TemporaryDirectory() as tmp, options.diff.open("w") as log:
        folder = Path(tmp).resolve()
        screens = copy(root, folder)
        boxes = folder / "boxed"
        shutil.copytree(folder, boxes)
        for name in screens:
            (boxes / name).write_text(boxed((folder / name).read_text()))
        own = folder / "own"
        own.mkdir()
        for name, text in PAGES.items():
            (own / name).write_text(text)
            if name.endswith(".loom") and name.count(".") == 1 and name.replace(".loom", ".budget.json") not in PAGES:
                (own / name).with_suffix(".budget.json").write_text(json.dumps(LIMITS))
        cases = [("documents", folder, [name, goal, "4"]) for name in screens for goal in GOALS]
        cases += [("documents with boxed texts", boxes, [name, goal, "4"]) for name in screens for goal in GOALS if goal != "truncation"]
        cases += [("pages", own, [name, goal, "6"]) for name in PAGES if not name.endswith(".json") for goal in GOALS]
        cases += [("arguments", own, call) for call in calls()]
        cases += [("json", own, [*call, "--json"]) for call in calls()]

        def compare(case):
            return case, [run(program, case[2], case[1]) for program in programs]

        total, equal = Counter(), Counter()
        with ThreadPoolExecutor(options.jobs) as pool:
            for (kind, _, args), outputs in pool.map(compare, cases):
                total[kind] += 1
                if in_order(outputs[0]) == in_order(outputs[1]):
                    equal[kind] += 1
                else:
                    log.write(json.dumps(dict(kind=kind, args=args, swift=outputs[0], rust=outputs[1])) + "\n")
    for kind, count in total.items():
        print(f"{equal[kind]}/{count} equal, {kind}")
    raise SystemExit(equal != total)


if __name__ == "__main__":
    main()
