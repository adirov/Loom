import json
from pathlib import Path
import re
import subprocess
import tempfile

from bench import comparison, difference, documents, pages, plain

PHASE = re.compile(r"^(\w+)  \S+ instructions  [\d.]+ ms  \d+ (?:layers|elements) \(\d+ flat\)  (\d+) evaluations  (?:[-+]\d+|n/a) KiB$", re.M)
TABLE = re.compile(r"^(\w+): (\d+) evaluations, \d+ function calls, [\d.]+ ms evaluating$", re.M)
ROW = re.compile(r"  [ \d.]{9}  [ \d.]{9}  [ \d]{7}  [ \d]{5}  \S")
SYSTEM = re.compile(r'Error Domain=NSCocoaErrorDomain Code=256 .*?Is a directory\\?"\}\}|Is a directory \(os error \d+\)')
HEADER = "      self ms   total ms    calls  evals  name"
MEASURED = ["milliseconds", "memoryDeltaBytes", "layers", "flatLayers", "evaluations", "renderPasses", "elementEvaluations", "dirtyCauses", "renderCauses", "instructions", "scrollDistance"]

OWN = {
    "work.loom": '''state count = 3
state names = ["b", "a", "c"]
func double(n) = n * 2
func recursiveSum(n) = n < 1 ? 0 : double(n) + recursiveSum(n - 1)
component Line(name, n) { Text("\\(name) \\(recursiveSum(n))") }
VStack {
    Text(str(names.map(n => n + "!")))
    Text(str(names.sortBy(n => n)))
    for name in names.filter(n => n != "c") key name { Line(name, count) }
    Text(names.any(n => n == "c") ? "with c" : "without")
}
''',
    "secret.loom": 'state word = "a"\nstate name = "b"\nVStack { TextField($word).secure() Text(name) }\n',
    "wide.loom": 'state on = false\nScrollView(.horizontal) { HStack { for i in range(20) key i { Text(str(i)).frame(width: 90, height: on ? 40 : 50) } } }\n',
    "limit.loom": "state count = 9223372036854775807\nstate items = [1]\nstate part = 0.5\nText(str(count))\n",
    "fixed.loom": 'Text("fixed")\n',
}
CASES = [[], ["page.loom"], ["page.loom", "other.loom"], ["absent.loom"], ["page.loom", "--unknown"], ["page.loom", "--runs", "1"],
         *[["page.loom", "--scenario", name] for name in ["default", "changes", "tap", "missing", "slot", "late", "small", "bottom", "unknown", ""]], ["page.loom", "--scenario"],
         *[["page.loom", "--top", top] for top in ["1", "3", "+2", "0", "-1", "x", "1.5", "99999999999999999999"]], ["page.loom", "--top"], ["page.loom@tap"],
         ["work.loom"], ["work.loom", "--top", "2"], ["secret.loom"], ["wide.loom"], ["limit.loom"], ["fixed.loom"],
         ["other.loom", "--scenario", "tap"], ["folder"], ["folder/bare.loom"], ["folder/wrong.loom"], ["folder/broken.loom"], ["folder/scene.loom"], ["empty"], ["."],
         ["twice.loom"], ["blank.loom"], ["page.mock.json"], ["shop.loom"], ["shop.loom", "--library", "shop.json"], ["shop.loom", "--library", "absent.json"],
         ["shop.loom", "--profile", "host"], ["page.loom", "--profile", "absent"], ["badge.loom"], ["badge.loom", "--prelude", "prelude.loom"], ["badge.loom", "--prelude", "absent.loom"],
         ["page.loom", "--trust", "user"], ["shop.loom", "--library", "shop.json", "--trust", "untrusted"], ["page.loom", "--trust", "all"],
         ["named", "--repo", "."], ["named"]]


def said(data):
    return SYSTEM.sub("E", plain(data))


def shape(data):
    text = said(data)
    lines = [line for line in PHASE.sub(r"\1", TABLE.sub(r"\1: table", text)).split("\n") if not line.startswith("instructions n/a: ")]
    return "\n".join(line for line in lines if line != HEADER and not ROW.match(line) and not re.match(r"  … \d+ more$", line))


def rows(data):
    return {place(row["name"], row.get("site")): row for table in data["functions"] for row in table["rows"]}


def place(name, site):
    return name if site is None else f'{name}  {site.get("file")}:{site["line"]}:{site["column"]}'


def outline(data):
    phases = [{key: value for key, value in phase.items() if key not in MEASURED} for phase in data["phases"]]
    tables = [dict(label=table["label"], keys=sorted(set(table) - {"rows"})) for table in data["functions"]]
    return {**data, "phases": phases, "functions": tables, "instrumentationAvailable": False}


def counts_match(phases, tables):
    return phases == tables and [name for name, _ in phases] == ["open", "update", "scroll"]


def problems(swift, rust, recursive=False):
    found = []
    first, second = outline(swift), outline(rust)
    found += [f"{key}: {first.get(key)} {second.get(key)}" for key in sorted({*first, *second}) if first.get(key) != second.get(key)]
    if any("instructions" in phase for phase in rust["phases"]):
        found.append("a counter without a source")
    for side, report in (("Swift", swift), ("Rust", rust)):
        phases = [(phase["name"], phase["evaluations"]) for phase in report["phases"]]
        tables = [(table["label"], table["evaluations"]) for table in report["functions"]]
        if not counts_match(phases, tables):
            found.append(f"{side}: expected matching open, update and scroll counts, got {phases} and {tables}")
        for table in report["functions"]:
            name, entries = table["label"], table["rows"]
            if table["evaluations"] != sum(row["evaluations"] for row in entries):
                found.append(f"{side} {name}: a table that leaves evaluations out")
            if recursive and name in ("open", "update"):
                if not any(row["name"] == "recursiveSum" and row["kind"] == "function" and row["calls"] > 0 for row in entries):
                    found.append(f"{side} {name}: missing recursiveSum calls")
    for phase, table in zip(rust["phases"], rust["functions"]):
        if phase["milliseconds"] < (1e-3 if phase["name"] == "open" else 0):
            found.append(f'{phase["name"]}: numbers that do not fit')
        if any(row["selfMs"] > row["totalMs"] + 1e-9 for row in table["rows"]):
            found.append(f'{phase["name"]}: own time above total time')
    return found


def main():
    options, select = comparison()
    repository = Path(__file__).resolve().parents[3]
    total = equal = measured = shared = ends = 0
    only = {"swift": {}, "rust": {}}
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        pages(root)
        for name, text in OWN.items():
            (root / name).write_text(text)
        work = [[*case, *extra] for case in CASES for extra in [[], ["--json"]]]
        work += [[file, "--json"] for files in documents(repository) for file in files]
        for args in select(work):
            answers = []
            for program in (options.swift, options.rust):
                done = subprocess.run([program, "profile", *args], cwd=root, capture_output=True, timeout=600)
                answers.append((done.returncode, done.stdout, done.stderr))
            total += 1
            both = answers[0][0] == answers[1][0] == 0
            recursive = args[:1] == ["work.loom"]
            if both and "--json" in args:
                swift, rust = [json.loads(answer[1]) for answer in answers]
                found = problems(swift, rust, recursive)
                mine, theirs = rows(rust), rows(swift)
                measured += 1
                for first, second in zip(swift["phases"], rust["phases"]):
                    first, second = first["scrollDistance"], second["scrollDistance"]
                    if (first > 0) != (second > 0):
                        found.append(f"scrolled {first} {second}")
                    ends += first != second
                shared += len(mine.keys() & theirs.keys())
                for side, names in (("swift", theirs.keys() - mine.keys()), ("rust", mine.keys() - theirs.keys())):
                    for name in names:
                        only[side].setdefault(name, []).append(Path(args[0]).name)
                found += [f"{name}: kind" for name in mine.keys() & theirs.keys() if mine[name]["kind"] != theirs[name]["kind"]]
            else:
                found = [f"{name}: {difference(a, b)}" for name, a, b in zip(["exit", "stdout", "stderr"], *[(code, shape(out), said(err)) for code, out, err in answers]) if a != b]
                if recursive and not both:
                    found.append("work.loom must produce a profile")
                if both:
                    for side, (_, out, _) in zip(("Swift", "Rust"), answers):
                        text = said(out)
                        if not counts_match(PHASE.findall(text), TABLE.findall(text)):
                            found.append(f"{side}: expected matching open, update and scroll counts")
            if found:
                print([Path(arg).name for arg in args], *found, sep="\n  ", flush=True)
            else:
                equal += 1
    for side, names in only.items():
        for name, files in sorted(names.items(), key=lambda item: -len(item[1])):
            print(f"only {side}: {name} ({len(files)}: {files[0]})")
    print(f"{equal}/{total} equal profile transcripts; {measured} reports, {ends} that end at another height, with {shared} rows of the same name and place, {len(only['swift'])} only in Swift, {len(only['rust'])} only in Rust")
    raise SystemExit(equal != total)


if __name__ == "__main__":
    main()
