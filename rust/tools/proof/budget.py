import json
from pathlib import Path
import re
import subprocess
import tempfile

from bench import CASES, comparison, difference, documents, pages
from compare_profile import SYSTEM

MEASURED = re.compile(r'(?<="measured":\{)[^}]*')
NUMBER = re.compile(r'(?<=":)[-+.\de]+')
OVER = re.compile(r'(?<=")(\w+) [\d.]+ > ')
VERDICT = re.compile(r'"(?:ok|passed)":(?:true|false),|"regressions":\[[^]]*\],')

NAMES = ["cpuMs", "firstFrameMs", "frameMs", "hitches", "memoryMB", "prepareMs"]
KEPT = {name: 1e9 for name in NAMES}
LIMITS = {
    "kept": KEPT,
    "passed": {**KEPT, "cpuMs": 0, "firstFrameMs": 0, "prepareMs": 0},
    "one": {**KEPT, "frameMs": 0},
    "small": {**KEPT, "cpuMs": 1e-5, "frameMs": 0.000123, "firstFrameMs": 5e-324},
    "digits": {**KEPT, "cpuMs": 123456789.123, "frameMs": 1e300, "memoryMB": 1e17, "prepareMs": 12345678901234567, "hitches": 10000000000000000.0},
    "costs": {**KEPT, "cost": dict(views=0, layers=1.5, blurs=0, workPerRow=2, workPerFrame=3)},
    "no-costs": {**KEPT, "cost": {}},
}
BROKEN = {
    "empty": "", "blank": " \n", "nothing": "{}", "list": "[]", "null": "null", "number": "5", "text": '"cpuMs"', "open": '{"cpuMs":5', "after": '{"cpuMs":5} 1',
    "comma": '{"cpuMs":5,}', "twice": '{"cpuMs":1e9,"cpuMs":1e9}', "cost-twice": '{"cost":{"views":1,"views":1}}', "costs-twice": '{"cost":{},"cost":{}}',
    "unknown": '{"seconds":5}', "case": '{"CPUMs":5}', "bool": '{"cpuMs":true}', "string": '{"cpuMs":"5"}', "nil": '{"cpuMs":null}', "nested": '{"cpuMs":{}}',
    "nested-number": '{"cpuMs":{"views":1}}', "nested-text": '{"cpuMs":{"views":"1"}}', "nested-list": '{"cpuMs":[1]}', "negative": '{"cpuMs":-1}',
    "huge": '{"cpuMs":1e400}', "hitch": '{"hitches":1.5}', "hitch-whole": '{"hitches":2.0}', "hitch-minus": '{"hitches":-1}', "cost-number": '{"cost":5}', "cost-text": '{"cost":"5"}',
    "cost-list": '{"cost":[]}', "cost-unknown": '{"cost":{"rows":1}}', "cost-negative": '{"cost":{"views":-1}}', "cost-bool": '{"cost":{"views":false}}', "cost-deep": '{"cost":{"views":{}}}',
    "mark": '\ufeff{"cpuMs":1e9,"firstFrameMs":1e9,"frameMs":1e9,"hitches":1e9,"memoryMB":1e9,"prepareMs":1e9}', "deep": '{"cpuMs":' + "[" * 9 + "]" * 9 + "}",
    "long": '{"cpuMs":5' + " " * 4096 + "}", "full": '{"cpuMs":1e9' + " " * 4000 + "}",
    "many": "{" + ",".join(f'"{index:x}":1' for index in range(512)) + "}", "fewer": "{" + ",".join(f'"{index:x}":[]' for index in range(500)) + "}",
}
KINDS = ["screen", "modal", "popover", "sheet", "Sheet", "window"]


def prepare(root):
    pages(root)
    tall = 'Scroll { VStack { for i in range(60) key i { Text(str(i)).frame(height: 40) } } }'
    made = {"sideways": "HScroll { HStack { for i in range(60) key i { Rect().width(40).height(40) } } }", "short": "Scroll { Text(1) }",
            "hidden": f'VStack {{ {tall}.height(90).hidden(true) }}', "below": f'VStack {{ Rect().height(3000) {tall}.height(90) }}', "beside": f'HStack {{ {tall}.height(90) Text(1) }}',
            "tinted": 'Text("a").color(.nonsense)', "sidecar": 'import shop\nText(shop.price(1))'}
    made |= {f"kind-{kind}": f'meta presentation = "{kind}"\nText(1)' for kind in KINDS} | {"kind-number": "meta presentation = 5\nText(1)"}
    made |= {name: tall for name in LIMITS} | {f"broken-{name}": "Text(1)" for name in BROKEN}
    for name, text in made.items():
        (root / f"{name}.loom").write_text(text + "\n", encoding="utf-8")
    for name, limits in LIMITS.items():
        (root / f"{name}.budget.json").write_text(json.dumps(limits))
    for name, text in BROKEN.items():
        (root / f"broken-{name}.budget.json").write_text(text, encoding="utf-8")
    (root / "wrong.loom").write_text("Text(1)")
    (root / "wrong.budget.json").mkdir()
    (root / "sidecar.libraries.json").write_text((root / "shop.json").read_text())
    (root / "other.budget.json").write_text("[")
    (root / "both.loom").write_text("Text(")
    (root / "both.budget.json").write_text("[")
    slots = [[f"page.loom", "--scenario", name] for name in ["default", "changes", "tap", "missing", "slot", "late", "small", "bottom", "unknown", ""]]
    wrong = [case for case in CASES if "--runs" not in case and "--fixture" not in case and not any("@" in word for word in case) and case != ["."] and case[:1] != ["folder"]]
    more = [["page.loom", "--scenario"], ["page.loom", "--scenario", "tap", "--scenario", "tap"], ["page.loom", "--trust", "app"], ["page.loom", "--runs", "3"], ["both.loom"], ["other.loom", "--scenario", "none"],
            ["absent.loom", "--prelude", "absent.loom"], ["page.loom", "other.loom", "--library", "absent.json"], ["folder/scene.loom"], ["folder/wrong.loom"], ["folder/broken.loom"], ["wrong.loom"], ["both.loom", "--scenario", "none"]]
    return [*wrong, *slots, *more, *[[f"{name}.loom"] for name in made]]


def said(data):
    return SYSTEM.sub("E", data.decode()).replace("\\/private\\/var\\/", "\\/var\\/").replace("/private/var/", "/var/")


def answer(program, args, root):
    done = subprocess.run([program, "budget", *args], cwd=root, capture_output=True, timeout=600)
    out = MEASURED.sub(lambda numbers: NUMBER.sub("N", numbers[0]), said(done.stdout))
    return done.returncode, OVER.sub(r"\1 N > ", out), said(done.stderr), done.stdout


def problems(code, text):
    report = json.loads(text)
    if "limits" not in report:
        return []
    limits, measured = report["limits"], report["measured"]
    over = [f"{name} {measured[name]:.3f} > {limits[name]:.3f}" if name in measured else f"{name} unavailable" for name in sorted(limits) if name not in measured or measured[name] > limits[name]]
    return [] if (report["regressions"], report["passed"], code) == (over, not over, int(bool(over))) else ["a verdict that does not fit the numbers"]


def main():
    options, select = comparison()
    repository = Path(__file__).resolve().parents[3]
    total = equal = 0
    ends = {0: 0, 1: 0}
    slower = []
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        work = [([*case, *extra], True) for case in prepare(root) for extra in [[], ["--json"]]]
        work += [([file], False) for files in documents(repository) for file in files]
        for args, sure in select(work):
            swift, rust = [answer(program, args, root) for program in (options.swift, options.rust)]
            total += 1
            found = problems(rust[0], rust[3]) if rust[1].startswith("{") else []
            if not sure and swift[0] != rust[0] and "{" == swift[1][:1] == rust[1][:1]:
                slower.append(f"{Path(args[0]).name}: Swift {json.loads(swift[3])['regressions']}, Rust {json.loads(rust[3])['regressions']}")
                swift, rust = [(None, VERDICT.sub("", side[1]), side[2]) for side in (swift, rust)]
            found += [f"{name}: {difference(a, b)}" for name, a, b in zip(["exit", "stdout", "stderr"], swift[:3], rust[:3]) if a != b]
            if found:
                print([Path(arg).name for arg in args], *found, sep="\n  ", flush=True)
            else:
                equal += 1
                if rust[0] is not None:
                    ends[rust[0]] += 1
    print(*slower, sep="\n")
    print(f"{equal}/{total} equal budget transcripts, {ends[0]} with exit code 0 and {ends[1]} with 1; {len(slower)} pages of the repository are over a limit in only one engine")
    raise SystemExit(equal != total)


if __name__ == "__main__":
    main()
