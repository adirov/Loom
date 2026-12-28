import argparse
import gzip
import json
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile
from unittest.mock import patch

from check_random_pages import fixture, prepare_steps
from picture_catalog import picture_key
from pixels import page
from replay import prepare
from sample_pictures import landscape

WORDS = ["Loom", "Привет", "مرحبا", "שלום", "東京", "é🙂"]
COLORS = ["accent", "#f25c54", "#2eab85", "#6648ca", "#ffc94780"]


def decorate(seed, source, scenario):
    rng = random.Random(seed)
    first, second = rng.sample(["Loom", "Привет", "مرحبا", "שלום", "東京", "สวัสดี", "é🙂"], 2)
    small, large = rng.randrange(10, 15), rng.randrange(16, 24)
    size = rng.choice([16, 21, 32, 38])
    duration = rng.choice([0.2, 0.3, 0.4])
    card = f'''    HStack(spacing: {rng.randrange(2, 10)}) {{
        Image("landscape").frame(width: {size}, height: {size})
        Text("{first}").font(size: {small})
        if shown {{
            ZStack {{
                Text("{second}").font(size: {large})
            }}.transition("fade/{duration}/linear|fade/{duration}/linear")
        }}
    }}.frame(width: {rng.randrange(100, 230)}, height: {rng.randrange(28, 54)})
        .background("{rng.choice(["#7559c8", "#336699", "#eaa456"])}")
        .cornerRadius({rng.randrange(1, 16)})
        .border("#35dd99", width: {rng.choice([0.5, 1, 2, 3])})
        .clip()
        .shadow(radius: {rng.randrange(1, 6)})
        .opacity({rng.choice([0.4, 0.75, 1])})
'''
    header, children = source.split("    HStack {", 1)
    source = header.replace("state rows", "state shown = true\nstate rows", 1) + card + "    HStack {" + children
    actions = list(scenario["actions"])
    actions[2:2] = [{"advance": 400}, {"set": {"shown": False}}, {"advance": 75},
                    {"set": {"shown": True}}, {"advance": 50}, {"set": {"shown": False}},
                    {"advance": 100}, {"advance": 400}]
    return source, dict(scenario, direction="rtl" if seed & 1 else "ltr",
                        theme="dark" if seed & 2 else "light", actions=actions)


def controls(seed, rng):
    width = rng.randrange(120, 241)
    pause = {"advance": rng.randrange(30, 141)}
    if seed <= 324:
        initial, typed = rng.sample(WORDS, 2)
        source = f'''state draft = "{initial}"
TextField("Name", text: $draft).id("edit").font(size: {rng.randrange(12, 21)})
    .frame(width: {width}, height: 32).disabled(locked)
'''
        actions = [{"type": ["edit", " " + typed]}, pause, {"set": {"draft": ""}}, {"type": ["edit", typed]}]
    elif seed <= 348:
        first, second = rng.sample(WORDS, 2)
        source = f'''state open = false
ZStack {{
    Rect().fill(.accent).frame(width: {width}, height: 76).id("row").onMenu {{ open = true }}
    if open {{
        VStack(spacing: {rng.randrange(2, 10)}) {{
            Text("{first}").padding(6).id("pick").onTap {{ open = false }}
            Text("{second}").padding(6).color(.secondary)
        }}.frame(width: {width - 16}).background(.card)
    }}
}}
'''
        return source, [{"menu": "row"}, pause, {"tap": "pick"}]
    elif seed <= 372:
        source = f'''state level = {rng.randrange(-99, 100) / 100}
Slider(value: $level, min: -1, max: 1).frame(width: {width}, height: 32).disabled(locked)
'''
        actions = [{"set": {"level": -1}}, {"set": {"level": 0}}, {"set": {"level": 1}}, pause]
    elif seed <= 396:
        source = f'''state enabled = {rng.choice(["true", "false"])}
Toggle(isOn: $enabled).id("switch").tint("{rng.choice(["accent", "#31ae63", "#cf5178"])}")
    .frame(width: {rng.randrange(36, 61)}, height: {rng.randrange(20, 33)}).disabled(locked)
'''
        actions = [{"tap": "switch"}, pause, {"tap": "switch"}, {"advance": 500}]
    else:
        titles = rng.sample(WORDS, rng.randrange(2, 5))
        source = f'''state tab = 0
Segments(titles: {json.dumps(titles, ensure_ascii=False)}, binding: $tab).id("tabs")
    .frame(width: {width}, height: 40).disabled(locked)
'''
        actions = [{"select": ["tabs", len(titles) - 1]}, pause, {"select": ["tabs", 0]}, {"advance": 400}]
    return "state locked = false\n" + source, actions + [{"set": {"locked": True}}]


def moving_rows(rng):
    rows = list(range(rng.randrange(3, 6)))
    rng.shuffle(rows)
    added = rows.copy()
    added.insert(rng.randrange(len(rows)), len(rows))
    leaving = rng.choice(rows)
    removed = [i for i in added if i != leaving]
    moved = removed.copy()
    a, b = rng.sample(range(len(moved)), 2)
    moved[a], moved[b] = moved[b], moved[a]
    source = f'''state rows = {rows}
ScrollView {{
    List(spacing: {rng.randrange(4)}) {{
        for i in rows key i {{
            Text("Row \\(i)").frame(width: {rng.randrange(80, 201)}, height: {rng.randrange(17, 22)})
                .background(i % 2 == 0 ? "card" : "surface")
                .animation(duration: 0.2, curve: "linear").transition(.fade)
        }}
    }}
}}.frame(width: 220, height: 144)
'''
    actions = [{"advance": 300}]
    for changed in (added, removed, moved):
        actions.extend([{"set": {"rows": changed}}, {"advance": rng.randrange(25, 176)}, {"advance": 250}])
    return source, actions


def artwork(seed, rng):
    width, height = rng.randrange(60, 101), rng.randrange(32, 57)
    if seed <= 444:
        kind = ["linear", "radial", "conic"][(seed - 421) // 8]
        colors = rng.sample(COLORS, 3)
        middle = rng.randrange(1, 10) / 10
        angle = f", angle: {rng.randrange(-180, 181)}" if kind == "linear" else ""
        return (f'Rect().gradient(type: "{kind}", colors: {json.dumps(colors)}, stops: [0, {middle}, 1]{angle})'
                f'.frame(width: {width}, height: {height})\n'), []
    if 517 <= seed <= 540:
        first, second = rng.sample(COLORS, 2)
        source = f'''state ink = "{first}"
Image("duck").tint(ink).frame(width: {width}, height: {width})
'''
        return source, [{"set": {"ink": second}}]
    if seed >= 541:
        first, second, third = rng.sample(WORDS, 3)
        source = f'''Text {{
    Span("{first} ").bold().color(.accent)
    Span("{second}").font(size: {rng.randrange(11, 19)})
    Span("\\n")
    Span("{third}").italic().color(.secondary)
}}.font(size: {rng.randrange(12, 21)}).lineLimit(3).frame(width: {width + 60}, height: 100)
'''
        return source, []
    box = f'Rect().fill(.accent).frame(width: {width}, height: {height})'
    if seed <= 468:
        start, end = 0, rng.choice([-1, 1]) * rng.randrange(10, 161)
        effect = ".rotation(amount)"
    elif seed <= 492:
        start, end = 1, rng.choice([0.375, 0.6, 1.25, 1.5])
        effect = rng.choice([".scale(amount)", ".scale(x: amount, y: 1)"])
    else:
        left, top = rng.randrange(3, width // 3), rng.randrange(3, height // 3)
        edge = f"M0 0 H{width} V{height} H0 Z"
        hole = f"M{left} {top} H{width - left} L{width // 2} {height - top} Z"
        return f'{box}.mask(path: "{edge} {hole}", fillRule: "evenOdd")\n', []
    source = f'''state amount = {start}
ZStack {{
    {box}{effect}.animation(duration: 0.2, curve: "linear")
}}.fillWidth().fillHeight()
'''
    return source, [{"advance": 300}, {"set": {"amount": end}}, {"advance": rng.randrange(25, 176)}, {"advance": 250}]


def pictures(root):
    for scale in (1, 2):
        duck = gzip.decompress((Path(__file__).with_name("samples") / f"duck-{scale}x.lpib.gz").read_bytes())
        for mode in ("day", "night"):
            folder = root / "bundles/0" / str(scale) / mode
            folder.mkdir(parents=True)
            (folder / picture_key(dict(name="landscape"))).write_bytes(landscape("landscape", mode, scale))
            (folder / picture_key(dict(name="duck"))).write_bytes(duck)


def replay(swift, native, source, scenario, libraries=None, fault=False, scales=(1, 2)):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        path = root / "page.loom"
        path.write_text(source, encoding="utf-8")
        path.with_suffix(".mock.json").write_text(json.dumps(scenario))
        if libraries:
            path.with_suffix(".libraries.json").write_bytes(libraries)
        bundle = root / "0"
        steps = prepare_steps(swift, path, bundle, scenario["actions"])
        row = dict(page=str(path), bundle=str(bundle), recorded=True)
        folder = root / "projection/0"
        folder.mkdir(parents=True)
        prepare(swift, row, folder, root / "telegram/profile")
        if fault:
            actions = [{"set": {"changed": True}}, *scenario["actions"][1:]]
            (bundle / "page.mock.json").write_text(json.dumps(dict(scenario, actions=actions)))
        result = page(row, swift, native, 120, root, scales=scales, count_pixels=True)
        differences = []
        for scale in scales:
            frame = result.get(str(scale), result)
            captures = [frame] + [frame[key] for key in ("whiteHost", "original") if key in frame]
            if (any(c.get("steps") != steps or c.get("unboundMedia") for c in captures)
                    or (frame["status"] == "equal" and not any(c["nonuniformFrames"] for c in captures))
                    or frame["status"] not in ("equal", "different")):
                raise ValueError(f"{scale}x capture: {frame}")
            for d in frame.get("differences", []):
                difference = dict(d, scale=scale)
                if "host" in frame:
                    difference["host"] = frame["host"]
                differences.append(difference)
        return sorted(differences, key=lambda d: (d["step"], d["scale"]))


def check_fault(swift, native):
    source = '''state changed = false
ZStack {
    Rect().fill("#111111").frame(width: 32, height: 24)
    Rect().fill(changed ? "#cc3300" : "#00cc99").frame(width: 8, height: 6)
}'''
    scenario = dict(width=32, height=24, actions=[
        {"set": {"changed": False}}, {"advance": 200}, {"set": {"changed": False}}])
    found = replay(swift, native, source, scenario, fault=True)
    if [(d["step"], d["scale"], d["pixels"]) for d in found] != [
            (step, scale, 48 * scale * scale) for step in (1, 2) for scale in (1, 2)]:
        raise ValueError(f"expected a changed 8×6 rectangle at steps 1 and 2: {found}")


def shorter(items):
    size = len(items)
    while size:
        for i in range(0, len(items), size):
            yield items[:i] + items[i + size:]
        size = (size + 1) // 2 if size > 1 else 0


def smaller(source, scenario):
    actions = scenario["actions"]
    for reduced in shorter(actions):
        yield source, dict(scenario, actions=reduced)
    lines = source.splitlines(keepends=True)
    if not actions:
        for titles in re.finditer(r'Segments\(titles: (\[[^\]]*\]), binding: \$(\w+)\)', source):
            yield "Segments()\n", scenario
            selection = re.search(rf"^state {titles[2]} = (\d+)$", source, re.MULTILINE)
            if selection:
                for values in ("[]", '[""]', titles[1]):
                    yield f"Segments(titles: {values}, selected: {selection[1]})\n", scenario
            states = "".join(s for s in lines if s.startswith("state "))
            yield states + titles[0] + "\n", scenario
    stack = []
    spans = []
    for i, line in enumerate(lines):
        text = line.strip()
        if text.endswith("{"):
            stack.append(i)
        elif text.startswith("}"):
            end = i + 1
            while end < len(lines) and lines[end].lstrip().startswith("."):
                end += 1
            spans.append((stack.pop(), end, i))
        elif not text.startswith(("state ", "import ", "on ")):
            spans.append((i, i + 1, None))
    for start, end, close in sorted(spans, key=lambda span: span[0] - span[1]):
        if close is not None and lines[start].lstrip().startswith(("VStack", "HStack", "ZStack", "if ")):
            yield "".join(lines[:start] + lines[start + 1:close] + lines[end:]), scenario
        yield "".join(lines[:start] + lines[end:]), scenario
    modifiers = r"frame|transition|font|id|disabled|animation|scale|rotation|mask|tint|gradient|lineLimit|bold|italic|color"
    for match in re.finditer(rf'(?<=\S)\.(?:{modifiers})\([^()]*\)', source):
        yield source[:match.start()] + source[match.end():], scenario
    for match in re.finditer(r'\.onTap \{[^{}]*\}', source):
        yield source[:match.start()] + source[match.end():], scenario
    for label in re.finditer(r'(?:Text|Span)\("([^"\\]+)"\)', source):
        for value in shorter(label[1]):
            if value:
                yield source[:label.start(1)] + value + source[label.end(1):], scenario
    for match in re.finditer(r'titles: (\[[^\]]*\])', source):
        for reduced in shorter(json.loads(match[1])):
            yield source[:match.start(1)] + json.dumps(reduced) + source[match.end(1):], scenario
    rows = re.search(r"state rows = (\[[^\]]*\])", source)
    if rows:
        for reduced in shorter(json.loads(rows[1])):
            yield source[:rows.start(1)] + json.dumps(reduced) + source[rows.end(1):], scenario
    for i, action in enumerate(actions):
        for reduced in shorter(action.get("set", {}).get("rows", [])):
            event = {"set": {"rows": reduced}}
            yield source, dict(scenario, actions=actions[:i] + [event] + actions[i + 1:])


def trim(source, scenario):
    if "api.note(" not in source:
        source = re.sub(r"^(import api|on received\(\).*)\n", "", source, flags=re.MULTILINE)
        scenario = {k: v for k, v in scenario.items() if k != "libraries"}
    for name in re.findall(r"^state (\w+)", source, re.MULTILINE):
        if len(re.findall(rf"\b{name}\b", source)) == 1 and not any(
                name in a.get("set", {}) for a in scenario["actions"]):
            source = re.sub(rf"^state {name} = .*\n", "", source, flags=re.MULTILINE)
    return source, scenario


def minimize(source, scenario, target, replay):
    scenario = dict(scenario, actions=scenario["actions"][:target["step"]])
    seen = set()

    def colors(d):
        return d.get("commonRGBA", [d["swiftRGBA"], d["rustRGBA"]])

    def reproduce(body, case):
        key = body, json.dumps(case)
        if key in seen:
            return None
        seen.add(key)
        for d in replay(body, case):
            if (d["step"] == len(case["actions"]) and d["scale"] == target["scale"]
                    and d.get("host") == target.get("host") and colors(d) == colors(target)):
                return d

    result = reproduce(source, scenario)
    if not result:
        raise ValueError(f"first difference did not repeat: {target}")
    while True:
        for candidate, case in smaller(source, scenario):
            body, case = trim(candidate, case)
            if not body.strip():
                continue
            try:
                difference = reproduce(body, case)
            except (subprocess.CalledProcessError, ValueError):
                continue
            if difference:
                source, scenario, result = body, case, difference
                break
        else:
            return source, scenario, result


def examples(source, scenario, target, replay):
    def reduce(body, case, difference):
        scale = difference["scale"]
        return minimize(body, case, difference, lambda s, c: replay(s, c, (scale,)))

    if target["step"] == 0 and scenario.get("width", 0) > 16:
        opening = dict(scenario, actions=[])
        labels = []
        for label in re.finditer(r'Text\("([^"\\]+)"\)', source):
            without = source[:label.start(1)] + source[label.end(1):]
            try:
                if not replay(without, opening, (target["scale"],)):
                    labels.append(label[0])
            except (subprocess.CalledProcessError, ValueError):
                continue
        opening.pop("libraries", None)
        for width in range(16, min(33, opening["width"])):
            narrow = dict(opening, width=width)
            for label in labels:
                try:
                    differences = replay(label, narrow, (target["scale"],))
                except (subprocess.CalledProcessError, ValueError):
                    continue
                if differences:
                    yield reduce(label, narrow, differences[0])
                    return

    example = reduce(source, scenario, target)
    yield example
    if not example[0].strip().startswith("Segments("):
        return
    remaining = re.sub(r"^    Segments\(.*\n", "", source, flags=re.MULTILINE)
    if remaining == source:
        return
    actions = [a for a in scenario["actions"] if "select" not in a]
    case = dict(scenario, actions=actions)
    if differences := replay(remaining, case, (1, 2)):
        yield reduce(remaining, case, differences[0])


def group_key(source, actions):
    structure = re.findall(r'[A-Za-z_]\w*|[{}]', re.sub(r'"[^"]*"', '', source))
    events = [next(iter(action["set"])) if "set" in action else next(iter(action)) for action in actions]
    return tuple(structure), tuple(events)


def sample(generator, seed):
    if 301 <= seed <= 600:
        rng = random.Random(seed)
        if seed <= 420:
            source, actions = controls(seed, rng)
        elif seed <= 564:
            source, actions = artwork(seed, rng)
        else:
            source, actions = moving_rows(rng)
        scenario = dict(width=256, height=144, theme="dark" if seed & 2 else "light",
                        direction="rtl" if seed & 1 else "ltr", actions=actions)
        return source, scenario, None
    with tempfile.TemporaryDirectory() as temp:
        path, scenario = fixture(generator, Path(temp) / "source", seed)
        source, scenario = decorate(seed, path.read_text(encoding="utf-8"), scenario)
        return source, scenario, path.with_suffix(".libraries.json").read_bytes()


def check(generator, swift, native, seed, groups):
    source, scenario, libraries = sample(generator, seed)

    def draw(body, case, scales):
        return replay(swift, native, body, case, libraries if "import api" in body else None, scales=scales)

    differences = draw(source, scenario, (1, 2))
    for difference in differences:
        print(json.dumps(dict(seed=seed, **difference)), flush=True)
    if not differences:
        return True

    for body, case, first in examples(source, scenario, differences[0], draw):
        key = group_key(body, case["actions"])
        group = groups.setdefault(key, dict(seeds=[]))
        group["seeds"].append(seed)
        example = dict(seed=seed, page=body, scenario=case, difference=first)
        if "import api" in body:
            example["libraries"] = json.loads(libraries)
        if "example" not in group or len(json.dumps(example)) < len(json.dumps(group["example"])):
            group["example"] = example
    return False


def main():
    parser = argparse.ArgumentParser()
    for name in ("generator", "swift", "native"):
        parser.add_argument(name, type=Path)
    parser.add_argument("first", type=int, nargs="?")
    parser.add_argument("last", type=int, nargs="?")
    args = parser.parse_args()
    if args.first is None:
        args.first, args.last = 1, 300
    elif args.last is None:
        args.last = args.first
    if not 0 <= args.first <= args.last < 2**64:
        parser.error("expected an inclusive range of unsigned 64-bit seeds")
    generator, swift, native = (path.resolve(strict=True) for path in (args.generator, args.swift, args.native))
    with tempfile.TemporaryDirectory() as temp, patch.dict(
            "os.environ", LOOM_PROOF_PICTURE_CATALOG=temp, LOOM_PROOF_ACTIVE="1"):
        pictures(Path(temp))
        check_fault(swift, native)
        same = errors = 0
        groups = {}
        seeds = range(args.first, args.last + 1)
        for seed in seeds:
            try:
                same += check(generator, swift, native, seed, groups)
            except (ValueError, subprocess.SubprocessError) as exc:
                detail = getattr(exc, "stderr", None)
                print(json.dumps(dict(seed=seed, error=detail.decode(errors="replace") if detail else str(exc))), flush=True)
                errors += 1
        for group in groups.values():
            print(json.dumps(group, ensure_ascii=False))
        print(f"{same} of {len(seeds)} pages match, {len(groups)} groups, {errors} unavailable", file=sys.stderr)
        return int(same != len(seeds))


if __name__ == "__main__":
    raise SystemExit(main())
