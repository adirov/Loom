import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def cases():
    yield 'Text("Welcome").id("title")', []
    yield 'Button("Go") { emit("go") }.id("go")', [{"press": "go"}]
    yield 'Button("Save") { emit("saved") }.id("go")', [{"press": {"role": "button", "text": "Save"}}]
    yield 'Text("Hello 🌍").id("title")', [{"waitFor": "title"}]
    yield 'Button("Go") { emit("go") }.id("go").disabled(true)', []
    yield '''state name = ""
state selected = 0
state flag = false
VStack {
    TextField("Name", text: $name).id("name")
    Segments(titles: ["One", "Two"], binding: $selected).id("tabs")
    Toggle(isOn: $flag).id("flag")
    Button("Save") { emit("saved", name) }.id("save")
}''', [{"type":["name","A"]},{"choose":["tabs",1]},{"toggle":"flag"},{"press":{"role":"button","text":"Save"}},{"waitFor":"name"}]
    yield r'''state ticks = 0
ScrollView {
    VStack {
        if ticks == 1 { Text("Ready").id("ready") }
        for it in [1,2,3,4,5,6,7,8,9,10] key it {
            Button("Row \(it)") { emit("select", it) }.frame(height: 100).id("item-\(it)")
        }
    }
}.id("list").grow().onAppear { after(0.15) { ticks = 1 } }''', [{"waitFor": "ready"}, {"scrollTo": "item-10"}, {"press": "item-10"}, {"scrollTo": "item-1"}, {"press": "item-1"}]
    yield r'''state items = [1, 2, 3]
ScrollView {
    List {
        for it in items key it {
            Text("Row \(it)").frame(height: 30).fillWidth().id("row-\(it)")
        }.onMove { emit("moved", from, to) }
    }
}.id("list").grow()''', [{"drag": ["row-1","row-2"]}]
    yield '''meta width = 300
meta height = 200
Scroll {
    VStack(spacing: 0) {
        Rect().width(80).height(120).id("one")
        Rect().width(120).height(200).id("two")
        Rect().width(80).height(120).id("three")
    }.id("content")
}.id("scroll")''', [{"scrollTo":"three"},{"scrollTo":"one"}]
    yield '''state page = false
VStack {
    if page { Text("Hello").id("read") }
    Button("Next") { page = !page }.id("next")
}''', [{"press":"next"},{"press":"next"}]


    yield 'VStack(spacing: 11) { Text("Hi") }', []
    yield 'VStack { Button("Small") { emit("x") }.frame(width: 18,height: 16).id("ok") }', []


def compare(desktop, rust, output):
    cli = Path(__file__).resolve().parents[3] / "tools/drive/drive.py"
    env = dict(os.environ, SWIFT_DETERMINISTIC_HASHING="1", LOOM_DESKTOP=str(desktop.resolve()))
    total = equal = 0
    with tempfile.TemporaryDirectory() as temp, output.open("w", encoding="utf-8") as log:
        path = Path(temp).resolve() / "page.loom"
        for i, (source, steps) in enumerate(cases()):
            path.write_text(source, encoding="utf-8")
            for flags in [[], ["--json"], ["--frames"], ["--frames", "--json"]]:
                args = [path, "--steps", json.dumps(steps), *flags]
                programs = [[sys.executable, "-B", cli], [rust,"drive"]]
                a,b = [subprocess.run(cmd + args, capture_output=True, env=env, timeout=100) for cmd in programs]
                total += 1
                if a.returncode == b.returncode and a.stdout == b.stdout and a.stderr == b.stderr:
                    equal += 1
                else:
                    log.write(json.dumps(dict(case=i, flags=flags, output=[[p.returncode,p.stdout.decode(),p.stderr.decode()] for p in [a,b]]))+"\n")
    print(f"{equal}/{total} equal drive transcripts")
    return equal == total


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("desktop", type=Path)
    parser.add_argument("rust", type=Path)
    parser.add_argument("output", type=Path)
    args=parser.parse_args()
    raise SystemExit(not compare(args.desktop,args.rust,args.output))
