import json
from pathlib import Path
import re
import subprocess
import tempfile

from bench import CASES, comparison, difference, documents, pages, plain

DURATION = re.compile(r'(?<="durationMs" : )[-+.\de]+')
STRING = r'(?:[^"\\]|\\.)*'
SYSTEM = [re.compile(r"[^\n]*(?:Error Domain=NSCocoaErrorDomain|\(os error \d+\)).*", re.DOTALL), re.compile(rf'"{STRING}(?:Error Domain=NSCocoaErrorDomain|\(os error \d+\)){STRING}"')]
RECORDED = re.compile(r'(?<=^Recorded )\d+(?= entries)|(?<=^{"entries":)\d+')

LIBRARY = [("price", ["item"], 0, "pure"), ("buy", ["item", "count"], 1, "action"), ("stock", ["item"], 0, "source"), ("load", ["item"], 0, "async")]
SHOP = '''import shop
import format
state item = "tea"
state other = "milk"
state left = 0 from shop.stock(item)
state right = 0 from shop.stock(other)
state chained = 0 from shop.stock(format.double(left ?? 0))
state secret = ""
state done = ""
state big = 1.5
VStack {
    Text(format.double(left ?? 0))
    Text(format.bytes(right ?? 0))
    Text(shop.price(item))
    TextField("Password", text: $secret).secure().id("field")
    TextField("Note", text: $done).onChange { big = 7 }.id("note")
    Button("buy") { shop.buy(item, 2); item = "coffee"; secret = "abcdef"; done = "x abcdef y"; emit("bought", item, done) }.id("buy")
    Button("load") { done = await shop.load(item); emit("loaded", done); big = big * 3 }.id("load")
    Button("wait") { after(0.1) { big = 0.1 + 0.2 } }.id("wait")
}
on bought(name, text) { emit("outer", text); done = text }
on reply(first, second) { big = first }
'''
SHOP_MOCK = {"libraries": {
    "shop.stock": {"byArgument": {"tea": {"value": 5, "publish": [{"value": 7, "delayMs": 500}, {"value": 7, "delayMs": 600}, {"value": 1e300, "delayMs": 700}]}, "milk": 2048, "coffee": 3, "5.0": "five"}},
    "shop.price": {"byArgument": {"tea": "1\u20ac", "coffee": "2/\u20ac \"\n"}},
    "shop.buy": {"reply": {"handler": "reply", "args": [4, 5, 6], "delayMs": 10}, "replies": [{"handler": "nobody", "args": [1]}, {"handler": "$event"}]},
    "shop.load": {"sequence": [{"value": "loaded", "delayMs": 20}, {"error": "gone"}]}},
    "scenarios": {
        "buy": {"actions": [{"tap": "buy"}, {"advance": 100}]}, "load": {"actions": [{"tap": "load"}, {"advance": 20}, {"advance": 1}]},
        "publish": {"actions": [{"advance": 1000}]}, "wait": {"actions": [{"tap": "wait"}, {"advance": 100}]},
        "type": {"actions": [{"type": ["field", "hidden"]}, {"type": ["note", "a hidden b"]}, {"set": {"done": "hidden", "big": 2}}, {"handle": {"name": "reply", "args": [1, "hidden", 3]}}]},
        "short": {"actions": [{"type": ["field", "ab"]}, {"set": {"done": "an ab"}}, {"set": {"done": "ab"}}, {"set": {"secret": ""}}, {"set": {"done": "ab"}}]},
        "call": {"actions": [{"tap": "buy"}, {"expectCall": "shop.buy"}]}, "event": {"actions": [{"tap": "buy"}, {"expectEvent": "outer"}]},
        "none": {"actions": [{"tap": "nothing"}]}, "unknown": {"actions": [{"dance": 1}]}, "handler": {"actions": [{"handle": "nobody"}]},
        "expect": {"actions": [{"expect": "big == 2"}]}, "start": {"state": {"item": "coffee", "secret": "coffee"}}}}
WORK = '''import format
state count = 0
state names = [3, 1]
state people = [["name": "a", "age": 1], ["name": "b", "age": 2]]
state one = ["r": [1, 2]]
state text = ""
state empty = nil
VStack {
    Text(format.double(count)).onTap { count += 1 }.id("title")
    for i in range(3) key i { Text(format.double(i + count)) }
    for person in people key person.name { Text(person.name).id("person-\\(person.name)").onTap { people[0].age = 9; emit("person", person) } }
    Button("a") { every(0.01) { count += 1 } }.id("every")
    Button("b") { after(0.02) { count = 5 } after(0.01) { count = 6 } }.id("two")
    Button("c") { names[1] = 5; names.append(6); names.remove(at: 0); one.k = nil; one.r = names; count = 1.0 }.id("lists")
    Button("d") { count = 1; count = 1; count = 2; if count > 1 { emit("a", count) } emit("change", [1, [2.5]], ["z": 1, "B": 2, "a": 1 / 0, "a10": 1, "a9": 2], []) }.id("many")
    Button("e") { emit("again", 3) }.id("again")
    Button("f") { text = "a/b\u00e9\U0001f600\u2028\\"" }.id("letters")
}
on key(name) { text = text + name }
on again(left) { if left > 0 { emit("again", left - 1) } else { emit("end") } }
'''
WORK_MOCK = {"scenarios": {
    "every": {"actions": [{"tap": "every"}, {"advance": 50}]}, "sixty": {"actions": [{"tap": "every"}, {"advance": 60}]}, "two": {"actions": [{"tap": "two"}, {"advance": 100}]},
    "steps": {"actions": [{"tap": "two"}, {"advance": 10}, {"advance": 10}]}, "long": {"actions": [{"tap": "every"}, {"advance": 40000}]},
    **{name: {"actions": [{"tap": name}]} for name in ["title", "lists", "many", "again", "letters", "person-b"]},
    "keys": {"actions": [{"key": "a"}, {"key": "up"}, {"key": "shift+down"}, {"key": "escape"}, {"set": {"count": 3}}]}}}


def prepare(root):
    pages(root)
    functions = [dict(name=f"shop.{name}", parameters=parameters, optional=optional, kind=kind, access="public", summary="S.") for name, parameters, optional, kind in LIBRARY]
    (root / "store.json").write_text(json.dumps(dict(name="shop", summary="Shop.", functions=functions)))
    for name, page, mock in [("store", SHOP, SHOP_MOCK), ("work", WORK, WORK_MOCK)]:
        (root / f"{name}.loom").write_text(page, encoding="utf-8")
        (root / f"{name}.mock.json").write_text(json.dumps(mock))
    wrong = [case for case in CASES if "--runs" not in case and "--fixture" not in case and not any("@" in word for word in case) and case != ["."]]
    more = [["page.loom", "--scenario"], ["page.loom", "--scenario", "none"], ["page.loom", "--top", "3"], ["other.loom", "--scenario", "none"], ["page.loom", "--journal", "again.json"],
            ["folder/scene.loom"], ["folder/wrong.loom"], ["folder/broken.loom"], ["shop.loom", "--library", "shop.json"]]
    more += [[page, "--scenario", name] for page, mock in [("page.loom", json.loads((root / "page.mock.json").read_text())), ("work.loom", WORK_MOCK)] for name in ["default", *mock["scenarios"]]]
    more += [["store.loom", "--library", "store.json", "--scenario", name, *trust] for trust in [[], ["--trust", "user"], ["--trust", "untrusted"]] for name in ["default", *SHOP_MOCK["scenarios"]]]
    return [*wrong, *more]


def said(data, text):
    return SYSTEM[not text].sub('"E"', plain(data))


def answer(program, args, root, output):
    if output:
        output.unlink(missing_ok=True)
    done = subprocess.run([program, "run", *args], cwd=root, capture_output=True, timeout=600)
    journal = DURATION.sub("0", said(output.read_bytes(), False)) if output and output.exists() else None
    return done.returncode, said(done.stdout, "--json" not in args), said(done.stderr, True), journal


def entries(journal):
    return [{key: value for key, value in entry.items() if key != "sequence"} for entry in json.loads(journal)["entries"]] if journal else []


def once(entries):
    asked, kept = set(), []
    for entry in entries:
        text = json.dumps(entry)
        if entry["kind"] != "call" or "value" not in entry or text not in asked:
            kept.append(entry)
        asked.add(text)
    return kept


def main():
    options, select = comparison()
    repository = Path(__file__).resolve().parents[3]
    total = equal = similar = recorded = more = fewer = 0
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve()
        journal = ["--journal", "out.json"]
        work = [[*case, *extra] for case in prepare(root) for extra in [journal, [*journal, "--json"]]]
        work += [["page.loom", *extra] for extra in [[], ["--json"], ["--journal"], ["--journal", "absent/out.json"], ["--journal", "folder/../out.json"], ["--journal", "empty"], ["--journal", str(root / "out.json")]]]
        for files in documents(repository):
            for file in files:
                mock = Path(file).with_suffix(".mock.json")
                names = list(json.loads(mock.read_text(encoding="utf-8")).get("scenarios", {})) if mock.exists() else []
                work += [[file, "--scenario", name, *journal] for name in ["default", *names]]
        for args in select(work):
            output = root / "out.json" if "--journal" in args else None
            swift, rust = [answer(program, args, root, output) for program in (options.swift, options.rust)]
            total += 1
            left, right = entries(swift[3]), entries(rust[3])
            again = swift[3] != rust[3] and once(left) == once(right)
            if again:
                counts = [RECORDED.search(side[1]) for side in (swift, rust)]
                again = not all(counts) or [int(count[0]) for count in counts] == [len(left), len(right)]
            if again:
                swift, rust = [(side[0], RECORDED.sub("N", side[1]), side[2], None) for side in (swift, rust)]
            found = [f"{name}: {difference(a, b)}" for name, a, b in zip(["exit", "stdout", "stderr"], swift, rust) if a != b]
            if swift[3] != rust[3]:
                found.append(f"journal: {difference(swift[3], rust[3]) if swift[3] and rust[3] else [swift[3] is None, rust[3] is None]}")
            if found:
                print([Path(arg).name for arg in args], *found, sep="\n  ", flush=True)
            else:
                equal += not again
                similar += again
                recorded += len(left)
                more += max(0, len(right) - len(left))
                fewer += max(0, len(left) - len(right))
    print(f"{equal}/{total} equal run transcripts, {similar} more that only differ in how often a pure function is asked again ({more} calls more, {fewer} fewer); {recorded} entries of Swift compared")
    raise SystemExit(equal + similar != total)


if __name__ == "__main__":
    main()
