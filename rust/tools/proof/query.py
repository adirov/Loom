import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
import tempfile

from bench import difference, documents, executable
import tree
import validate

ASKED = ["visible", "kind=text and truncated", "overlaps and kind!=text", "clipped", "text~e and width>=40", "parent=vstack and y>0 and x<200", "ancestor=scroll", "tappable and height<44", "color!=#000000", "offscreen=true", "component~ and path~.1"]
ODD = ["", "visible=true", "visible=false", "visible!=true", "visible~TR", "state.visible", "state.clipped", "state.id=a", "truncated=false", "overlaps", "overlaps!=true", "overlaps=text", "overlaps=box", "ancestor!=vstack", "ancestor=Outer", "parent=box", "parent!=vstack", "kind~STACK", 'kind!="text"',
       "x=0", "x=0.0", "x=0x10", "x=+9", "x=-0", "x=1e1", "x=.5", "x=5.", "x=1_0", "x=nan", "x=inf", "x=1e999", "x= 0 ", "x==0", "x>=0 and y>=0 and width>0 and height>0", "width<0", 'y<="100"', "height!=9", "width=>100", "x<>1", "x~1", "x!0",
       "color=#123456", "color=#123456FF", "color=#12345678", "color!=#000", "color!=#zz", "color", "color=", "color~FF", "color>1", "style.opacity=0.25", "style.opacity", "style.borderWidth=2.0", "style.borderWidth=2", "style.borderWidth~1.5", "style.cornerRadius!=4.5", "style.font~Bold", "style.fontFrom=default", "style.foregroundFrom~text", "style.", "style", "style.nothing=", "style.nothing!=", "state.",
       "id", "id=", "id!=", "id~a", 'id="', 'id=""', 'id=" and ', 'id=" and "', "id=same", "id=deep and component=Inner", 'text="a and b" and kind=text', 'text~"a and b', 'text~"a / B"', "text~É", "text~e\u0301", "text~🌍", "text~\u201d", "role", "role=header", "role~HEAD", "label~lab", "label=", "path=@0", "path~@0.0", "component=Inner", "component=", "component!=", "component~Inner",
       "hoverable", "hovered", "pressed=false", "focused", "selected", "selected=false", "disabled!=false", "secure", "secure and text=secret", " and ", "and", "visible and ", "visible and visible", " visible ", "\tvisible\t", "\nvisible", "visible\n", "visible\r\n", "\u3000visible\u2003", "\u200bvisible", "kind = text", "kind =text and  x > 5 ", "KIND=text", "kind=Text", "a=b", "x", "x=", "!=", "=", "~", "<", "kind!text", 'kind="text""', 'kind="te"xt"', "kind=\u0338text", "kind=text\u0301",
       " and ".join(["visible"] * 16), " and ".join(["visible"] * 17), "text~" + "a" * 2043, "text~" + "a" * 2044]
PAGES = ["words", "inks", "nested", "twice", "inputs", "texts"]
SHAPES = [["--tokens", "300"], ["--tokens", "-5"], ["--tokens", "64000", "--width", "320"]]
WRONG = [["clean.loom"], ["clean.loom", "visible", "visible"], ["clean.loom", "visible", "--tokens", "x"], ["clean.loom", "none", "--tokens", "x"], ["clean.loom", "none", "--tokens", "1.5"], ["clean.loom", "visible", "--tokens"], ["absent.loom", "none", "--tokens", "x"], ["clean.loom", "none", "--width", "x", "--tokens", "x"], ["clean.loom", "none", "--width", "0"],
         ["clean.loom", "none", "--scenario", "absent"], ["clean.loom", "visible", "--trust", "user"], ["clean.loom", "visible", "--inset", "3"], ["clean.loom", "visible", "--element", "a"], ["clean.loom", "visible", "--width", "0x100"], ["clean.loom", "visible", "--width", "nan"]]


def cases(made, repository):
    pages = {**validate.PAGES, **tree.PAGES}
    mocks = {**validate.MOCKS, **tree.MOCKS}
    for name, source in pages.items():
        (made / f"{name}.loom").write_text(source, encoding="utf-8")
    for name, mock in mocks.items():
        (made / f"{name}.mock.json").write_text(json.dumps(mock), encoding="utf-8")
    yield from WRONG
    yield from ([args[0], "visible", *args[1:]] for args in validate.WRONG if args)
    for name in PAGES:
        yield from ([f"{name}.loom", selector] for selector in ODD)
    files = [made / f"{name}.loom" for name in pages] + [Path(file) for group in documents(repository) for file in group]
    for file in files:
        for scenario in validate.scenarios(file):
            chosen = ["--scenario", scenario] if scenario else []
            yield from ([str(file), selector, *chosen] for selector in ASKED)
            yield from ([str(file), "visible", *shape, *chosen] for shape in SHAPES)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("swift", type=executable)
    parser.add_argument("rust", type=executable)
    parser.add_argument("--part", default="0/1")
    options = parser.parse_args()
    part, parts = map(int, options.part.split("/"))
    repository = Path(__file__).resolve().parents[3]
    total = equal = found = wrong = 0
    reasons = Counter()
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(2) as pool:
        made = Path(folder).resolve()

        def answer(program, args, command="query"):
            done = subprocess.run([program, command, *args], cwd=made, capture_output=True, timeout=300)
            return done.returncode, done.stdout.decode(), done.stderr.decode()

        def judge(args):
            swift, rust = [answer(program, args) for program in (options.swift, options.rust)]
            if swift == rust:
                return args, swift, rust, None
            if any(answer(options.swift, args) != swift for _ in range(3)):
                return args, swift, rust, "four runs of Swift differ"
            chosen = [word for at, word in enumerate(args) if {args[at - 1], word} & {"--scenario", "--width"}]
            rows = [answer(program, [args[0], *chosen, "--tokens", "64000", "--json"], "tree") for program in (options.swift, options.rust)]
            return args, swift, rust, "the rows differ in tree" if rows[0] != rows[1] else "different"

        work = [[*args, *flags] for args in cases(made, repository) for flags in ([], ["--json"])]
        for args, swift, rust, reason in pool.map(judge, work[part::parts]):
            total += 1
            equal += swift == rust
            wrong += swift[0] != 0
            found += swift[1].count('"kind":')
            if reason:
                reasons[reason] += 1
                print([Path(args[0]).name, *args[1:]], reason, *[f"{name}: {difference(a, b)}" for name, a, b in zip(["exit", "stdout", "stderr"], swift, rust) if a != b], sep="\n  ", flush=True)
    print(f"{equal}/{total} identical query transcripts, {dict(reasons)}; {wrong} errors and {found} elements found by Swift")
    raise SystemExit(reasons["different"] > 0)


if __name__ == "__main__":
    main()
