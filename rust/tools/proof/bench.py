import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

TIMES = ["openMs", "firstFrameMs", "settleMs", "updateMs", "scrollMs", "longestFrameMs"]
COUNTERS = ["megaInstructions", "megaCycles", "millijoules", "heapBlocks"]
MEASURED = re.compile(r'("(?:%s)" ?: ?)(?:null|[-+.\deE]+)' % "|".join([*TIMES, *COUNTERS, "megabytes", "layers", "leakedBlocksPerOpen"]))
COMMITS = re.compile(r'("maxCommitsInFrame" ?: ?)(?:null|\{[^}]*\})')
BACKEND = re.compile(r'("backend" ?: ?)"[a-z]+"')


def plain(data):
    text = MEASURED.sub(r"\1N", data.decode().replace("\\/private\\/var\\/", "\\/var\\/").replace("/private/var/", "/var/"))
    return BACKEND.sub(r"\1B", COMMITS.sub(r"\1N", text))


def difference(a, b):
    if not isinstance(a, str):
        return f"{a} {b}"
    start = max(next((i for i, pair in enumerate(zip(a, b)) if pair[0] != pair[1]), min(len(a), len(b))) - 60, 0)
    return f"{a[start:start + 220]!r}\n    {b[start:start + 220]!r}"


def problems(swift, rust):
    found = []
    if any(rust[key] is not None for key in ["leakedBlocksPerOpen", "maxCommitsInFrame"]):
        found.append("a count without a source")
    for name, runs in rust["screens"].items():
        for mine, theirs in zip(runs, swift["screens"].get(name, [])):
            if any(mine[key] is not None for key in COUNTERS):
                found.append(f"{name}: a counter without a source")
            if not 0 < mine["openMs"] <= mine["firstFrameMs"] <= mine["longestFrameMs"] or mine["settleMs"] <= 0:
                found.append(f"{name}: times out of order")
            found += [f"{name}: {key} {theirs[key]} {mine[key]}" for key in ["updateMs", "scrollMs"] if (mine[key] > 0) != (theirs[key] > 0)]
    return found


def documents(root):
    listed = subprocess.run(["git", "ls-files", "-z", "--", "*.loom"], cwd=root, capture_output=True, check=True).stdout
    groups = {}
    for name in os.fsdecode(listed).split("\0"):
        if name and not name.endswith((".test.loom", ".mock.loom")):
            groups.setdefault(str(Path(name).parent), []).append(str(root / name))
    for files in groups.values():
        for start in range(0, len(files), 8):
            yield files[start:start + 8]


def pages(root):
    (root / "page.loom").write_text('''state count = 1
state rows = [1, 2, 3, 4, 5, 6, 7, 8]
ScrollView {
    VStack {
        Text("Count \\(count)").id("title").onTap { count += 1 }
        for row in rows key row { Text("Row \\(row)").frame(height: 200).id("row-\\(row)") }
    }
}.grow()
''')
    (root / "page.mock.json").write_text(json.dumps(dict(state=dict(count=2), scenarios={
        "changes": dict(update=dict(count=9)), "tap": dict(actions=[dict(tap="title")]), "missing": dict(actions=[dict(tap="nothing")]),
        "slot": dict(state=dict(other=1)), "late": dict(update=dict(other=1)), "small": dict(width=200, height=300, theme="dark", direction="rtl"),
        "bottom": dict(actions=[dict(scroll=5000)])})))
    (root / "other.loom").write_text('state count = 0\nText("Other \\(count)")\n')
    (root / "other.mock.json").write_text('{"scenarios":{"tap":{"state":{"count":4}}}}')
    folder = root / "folder"
    for name, text, mock in [("b/second", "Text(1)", "{}"), ("first", "Text(2)", "{}"), ("bare", "Text(3)", None), ("wrong", "Text(4)", "["), ("broken", "Text(", "{}"), (".hidden", "Text(5)", "{}")]:
        file = folder / (name + ".loom")
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(text)
        if mock:
            file.with_suffix(".mock.json").write_text(mock)
    (folder / "scene.loom").write_text('state count = 0\nText(count)')
    (folder / "scene.mock.loom").write_text('scenario "default" { state(count: 3) }')
    (folder / "scene.test.loom").write_text('test "count" { expect(count == 3) }')
    (root / "empty").mkdir()
    (root / "twice.loom").write_text("Text(1)")
    (root / "twice.mock.json").write_text("{}")
    (root / "twice.mock.loom").write_text('scenario "default" { state(count: 3) }')
    (root / "blank.loom").write_text("")
    (root / "shop.loom").write_text('Text(shop.price(1)).id("price")')
    function = dict(name="shop.price", parameters=["item"], optional=0, kind="pure", access="app", summary="Price.")
    (root / "shop.json").write_text(json.dumps(dict(name="shop", summary="Shop.", functions=[function])))
    (root / "badge.loom").write_text('Badge(3)')
    (root / "prelude.loom").write_text('component Badge(value) { Text(value) }\n')
    host = root / "host"
    host.mkdir()
    (host / "profile.json").write_text(json.dumps(dict(name="Shop", libraries=["shop.json"], prelude="prelude.loom")))
    (host / "shop.json").write_text((root / "shop.json").read_text())
    (host / "prelude.loom").write_text((root / "prelude.loom").read_text())
    screens = root / "packages/Shop/Sources/Shop/Loom"
    screens.mkdir(parents=True)
    (screens / "named.loom").write_text('Text("Named")')


CASES = [[], ["--runs", "2"], ["page.loom"], ["page.loom", "--runs", "0"], ["page.loom", "--runs", "x"], ["page.loom", "--runs", "1.5"],
         ["page.loom", "--runs", "-1"], ["page.loom", "--runs"], ["page.loom", "--runs", "1", "--runs", "2"], ["page.loom", "--runs", "+1"],
         ["page.loom", "--scenario", "tap"], ["page.loom", "--unknown"], ["absent.loom"], ["absent.loom@tap"], ["page.loom", "absent.loom"],
         *[[f"page.loom@{name}"] for name in ["", "changes", "tap", "missing", "slot", "late", "small", "bottom", "unknown", "default", "tap@x", "@tap"]],
         ["page.loom", "page.loom@tap", "other.loom", "--runs", "3"], ["page.loom", "page.loom"], ["@page.loom@tap"],
         ["folder"], ["folder@tap"], ["folder", "page.loom@missing", "folder/bare.loom"], ["empty"], ["."], ["twice.loom"], ["blank.loom"], ["page.mock.json"],
         ["other.loom", "--fixture", "page.mock.json"], ["other.loom@tap", "--fixture", "other.mock.json"], ["page.loom@tap", "--fixture", "other.mock.json"],
         ["other.loom", "--fixture", "absent.mock.json"], ["other.loom", "--fixture", "folder/wrong.mock.json"], ["other.loom", "--fixture"],
         ["shop.loom"], ["shop.loom", "--library", "shop.json"], ["shop.loom", "--library", "absent.json"], ["shop.loom", "badge.loom", "--profile", "host"],
         ["page.loom", "--profile", "absent"], ["badge.loom"], ["badge.loom", "--prelude", "prelude.loom"], ["badge.loom", "--prelude", "absent.loom"],
         ["page.loom", "--trust", "user"], ["shop.loom", "--library", "shop.json", "--trust", "untrusted"], ["page.loom", "--trust", "all"],
         ["named", "--repo", "."], ["named"], ["named@tap", "--repo", "."]]


def executable(program: str) -> Path:
    found = shutil.which(program)
    if found is None:
        raise argparse.ArgumentTypeError(f"executable not found: {program}")
    return Path(found).absolute()


def comparison():
    parser = argparse.ArgumentParser()
    parser.add_argument("swift", type=executable)
    parser.add_argument("rust", type=executable)
    parser.add_argument("--part", default="0/1", metavar="INDEX/COUNT", help="compare one zero-based part of the cases")
    options = parser.parse_args()
    try:
        index, count = map(int, options.part.split("/"))
    except ValueError:
        parser.error("--part expects INDEX/COUNT")
    if not 0 <= index < count:
        parser.error("--part requires 0 <= INDEX < COUNT")

    def select(work):
        cases = work[index::count]
        if not cases:
            parser.error(f"--part {options.part} selects no cases")
        return cases

    return options, select


def main():
    options, select = comparison()
    repository = Path(__file__).resolve().parents[3]
    total = equal = screens = failed = 0
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        pages(root)
        work = [[*case, *extra] for case in CASES for extra in [[], ["--json"], ["--output", "out.json"], ["--output", "out.json", "--json"]]]
        work += [[*files, "--json"] for files in documents(repository)]
        for args in select(work):
            if "--runs" not in args:
                args = [*args, "--runs", "1"]
            answers = []
            for program in (options.swift, options.rust):
                (root / "out.json").unlink(missing_ok=True)
                done = subprocess.run([program, "bench", *args], cwd=root, capture_output=True, timeout=600)
                written = (root / "out.json").read_bytes() if (root / "out.json").exists() else b""
                answers.append((done.returncode, done.stdout, done.stderr, written))
            total += 1
            found = [f"{name}: {difference(a, b)}" for name, a, b in zip(["exit", "stdout", "stderr", "file"], *[(code, *map(plain, texts)) for code, *texts in answers]) if a != b]
            for index in (1, 3):
                if b'"schema"' in answers[0][index] and b'"schema"' in answers[1][index]:
                    swift, rust = [json.loads(answer[index]) for answer in answers]
                    found += problems(swift, rust)
                    screens += len(rust["screens"])
                    failed += len(rust["failed"])
            if found:
                print([Path(arg).name for arg in args], *found, sep="\n  ", flush=True)
            else:
                equal += 1
        done = subprocess.run([options.rust, "bench", "page.loom", "--snapshots", "shots"], cwd=root, capture_output=True, text=True)
        refused = (done.returncode, done.stdout) == (1, "") and "--snapshots" in done.stderr and not (root / "shots").exists()
    print(f"{equal}/{total} equal bench transcripts with {screens} measured and {failed} refused screens; --snapshots refused: {refused}")
    raise SystemExit(equal != total or not refused)


if __name__ == "__main__":
    main()
