import argparse
from collections import Counter, defaultdict
from dataclasses import dataclass
import json
import os
from pathlib import Path
import subprocess
import tempfile

from corpus import DEMO, ROOT, local
from replay import host_environment


LOOKS = (("light", "ltr"), ("dark", "ltr"), ("light", "rtl"))
COLUMNS = [f"{direction if direction == 'rtl' else theme} {scale}x"
           for theme, direction in LOOKS for scale in (1, 2)]


def screens(swift, root):
    generated = root / "generated"
    pages, other = [], []
    for path in local(swift, root):
        if path.parent.parent == generated / "gallery":
            pages.append(("gallery/" + path.parent.name, path, "default"))
            continue
        if path.suffix != ".loom" or path.parent == generated and path.name.startswith("fuzz-"):
            continue
        name = ("layout/" + path.stem if path.parent == generated
                else path.relative_to(ROOT).with_suffix("").as_posix())
        mock = any(path.with_suffix(suffix).is_file() for suffix in (".mock.json", ".mock.loom"))
        demo = DEMO in path.parents or path.parent == ROOT / "Devkit/desktop/demo"
        target = pages if mock or demo else other
        target.append((name, path, "default"))
    return sorted(pages), sorted(other)


def inputs(swift, root):
    pages, other = screens(swift, root)
    named = []
    for name, path, _ in pages:
        mock = path.with_suffix(".mock.json")
        if mock.exists():
            scenarios = json.loads(mock.read_bytes()).get("scenarios", {})
            for scenario in sorted(scenarios.keys() - {"default"}):
                named.append((f"{name}@{scenario}", path, scenario))
    return {"Gallery, benchmarks and demos": pages, "Named opens before actions": named,
            "Other tracked inputs, including modules": other}


def prepare(swift, source, bundle):
    subprocess.run([swift, "prepare", source, bundle], check=True, capture_output=True, timeout=120)
    plan = bundle / "script.json"
    data = json.loads(plan.read_bytes())
    data["scripts"] = [dict(name="open", scenario="software", steps=[])]
    plan.write_text(json.dumps(data))
    (bundle / "steps").write_text("1")


def configure(bundle, theme, direction, scenario="default"):
    loom = bundle / "page.mock.loom"
    if loom.exists():
        original = bundle / "original.mock.loom"
        if not original.exists():
            original.write_bytes(loom.read_bytes())
        extra = f'\nscenario "software" {{ theme("{theme}") direction("{direction}") }}'
        loom.write_bytes(original.read_bytes() + extra.encode())
        return
    mock = bundle / "page.mock.json"
    data = json.loads(mock.read_bytes()) if mock.exists() else {}
    variants = data.setdefault("scenarios", {})
    overrides = variants[scenario] if scenario != "default" else {}
    variants["software"] = dict(overrides, theme=theme, direction=direction)
    mock.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")


@dataclass(frozen=True)
class Drawn:
    width: int
    height: int
    changed: int
    peak: int
    x: int
    y: int
    swift: str
    rust: str


def compare(native, bundle, scale, theme, env, events):
    command = [native, bundle, bundle / "hosts", str(scale), theme, bundle / "frame"]
    line = subprocess.run(command, input=events, capture_output=True, check=True, env=env, timeout=120)
    *numbers, swift, rust = line.stdout.decode().split()
    return Drawn(*map(int, numbers), swift, rust)


def failure(error, stage, bundle):
    if isinstance(error, subprocess.TimeoutExpired):
        return stage + " timed out"
    lines = error.stderr.decode(errors="replace").strip().splitlines()
    if error.returncode < 0 or not lines:
        return f"{stage} exit {error.returncode}"
    message = lines[-1].replace(str(bundle), "bundle").replace(str(ROOT) + os.sep, "")
    if stage == "Rust" and message.startswith(("paint:", "resources:", "scene:")):
        return message
    return stage + " " + message[:160]


def measure(swift, native, source, bundle, bench=False, scenario="default"):
    try:
        prepare(swift, source, bundle)
        env = host_environment(swift, bundle, bundle)
        env["LOOM_HOST_EFFECTS"] = "0"
    except subprocess.SubprocessError as error:
        return [failure(error, "prepare", bundle)] * len(COLUMNS)
    if bench:
        env["LOOM_PROOF_BENCH_PICTURES"] = "1"
    hosts = bundle / "hosts"
    results = []
    for theme, direction in LOOKS:
        configure(bundle, theme, direction, scenario)
        hosts.write_bytes(b"")
        try:
            events = subprocess.run([swift, "project", bundle, hosts], capture_output=True,
                                    check=True, env=env, timeout=120).stdout
        except subprocess.SubprocessError as error:
            results.extend([failure(error, "project", bundle)] * 2)
            continue
        for scale in (1, 2):
            hosts.write_bytes(b"")
            stage = "Swift"
            try:
                with (bundle / "frame").open("wb") as out:
                    subprocess.run([swift, "pixels", bundle, str(scale), hosts], stdout=out,
                                   stderr=subprocess.PIPE, check=True, env=env, timeout=120)
                stage = "Rust"
                results.append(compare(native, bundle, scale, theme, env, events))
            except subprocess.SubprocessError as error:
                results.append(failure(error, stage, bundle))
    return results


def control(swift, native, root):
    source = root / "red.loom"
    source.write_text('''ZStack(alignment: .topLeading) {
    Rect().frame(width: 32, height: 12).background("#ff0000")
}.frame(width: 32, height: 24)''')
    source.with_suffix(".mock.json").write_text('{"width":32,"height":24}')
    bundle = root / "control"
    results = measure(swift, native, source, bundle)
    for result, scale in zip(results, (1, 2) * len(LOOKS), strict=True):
        if not isinstance(result, Drawn) or (result.width, result.height, result.changed, result.peak) != (
                32 * scale, 24 * scale, 0, 0):
            raise ValueError(f"red over black control failed: {result}")
    frame = bundle / "frame"
    data = bytearray(frame.read_bytes())
    half = 64 * 24
    if data[20:] != b"\xff\x00\x00\xff" * half + b"\x00\x00\x00\xff" * half:
        raise ValueError("expected red over the top half of an opaque black host")
    data[20:24] = bytes([251, 3, 5, 255])
    data[-1] = 155
    frame.write_bytes(data)
    projection = bundle / "projection"
    projection.touch()
    events = subprocess.check_output([swift, "project", bundle, projection], timeout=120)
    changed = compare(native, bundle, 2, "light", os.environ, events)
    if changed != Drawn(64, 48, 2, 100, 63, 47, "0000009b", "000000ff"):
        raise ValueError(f"two-pixel control failed: {changed}")


def report(rows):
    stopped = defaultdict(set)
    missing = defaultdict(set)
    reasons = {}
    counts = Counter()
    worst = []
    total = changed = maximum = drawn = 0
    for page, results in rows.items():
        for column, result in zip(COLUMNS, results, strict=True):
            if isinstance(result, str):
                reason = result
                if result.startswith("resources: picture ") and result.endswith(": Resource"):
                    name = result.removeprefix("resources: picture ").removesuffix(": Resource")
                    missing[page].add(name)
                    reason = "resources: missing picture"
                reasons[result] = reason
                counts[reason] += 1
                stopped[reason].add(page)
                continue
            drawn += 1
            total += result.width * result.height
            changed += result.changed
            maximum = max(maximum, result.peak)
            if result.changed:
                worst.append((page, column, result))
    worst.sort(key=lambda row: -row[2].changed)
    different = list(dict.fromkeys(row[0] for row in worst))
    print("Different pages", ", ".join(different) or "none")
    coverage = [sum(isinstance(item, Drawn) for item in results) for results in rows.values()]
    print(f"\n{len(rows)} pages, {coverage.count(len(COLUMNS))} drawn in every configuration, "
          f"{coverage.count(0)} never drawn, {sum(0 < n < len(COLUMNS) for n in coverage)} partial.")
    print(f"{drawn}/{len(rows) * len(COLUMNS)} frames drawn, ", end="")
    if drawn:
        print(f"{len(worst)} different, {changed}/{total} pixels changed, "
              f"largest channel difference {maximum}.\n")
    else:
        print("no pixels compared.\n")
    ordered = sorted(counts, key=lambda why: (-len(stopped[why]), -counts[why], why))
    labels = {why: f"R{i}" for i, why in enumerate(ordered, 1)}
    if ordered:
        print("| ID | First stop | Pages | Frames |\n|---|---|---:|---:|")
        for reason in ordered:
            text = reason.replace("|", r"\|")
            print(f"| {labels[reason]} | {text} | {len(stopped[reason])} | {counts[reason]} |")
    if missing:
        print("\nMissing pictures by page\n")
        for page, names in sorted(missing.items()):
            print(f"- {page} — {', '.join(sorted(names))}")
    if worst:
        print("\n| Page | Look | Changed | Max | Peak (x,y) | Swift RGBA | Rust RGBA |")
        print("|---|---|---:|---:|---|---|---|")
        for page, column, result in worst[:10]:
            print(f"| {page} | {column} | {result.changed} | {result.peak} | "
                  f"{result.x},{result.y} | {result.swift} | {result.rust} |")
    print("\nChanged pixels / largest channel difference\n")
    print("| Page | " + " | ".join(COLUMNS) + " |")
    print("|---|" + "---:|" * len(COLUMNS))
    for page in [*different, *sorted(rows.keys() - set(different))]:
        fields = [labels[reasons[r]] if isinstance(r, str) else f"{r.changed}/{r.peak}" for r in rows[page]]
        print(f"| {page} | " + " | ".join(fields) + " |")


def main():
    parser = argparse.ArgumentParser(description="Compare opening frames with the desktop Swift recorder. "
                                     "Both sides draw without backdrop effects.")
    parser.add_argument("swift", type=Path, help="loom-runtime-record built with LOOM_PIXEL_PROOF=1")
    parser.add_argument("native", type=Path, help="loom-proof-software built by native/build.py")
    args = parser.parse_args()
    os.environ.update(TZ="UTC", LC_ALL="C", SWIFT_DETERMINISTIC_HASHING="1",
                      LOOM_PROOF_DRAWING_HOSTS="1", LOOM_CAPTURE_RETAIN_RESOURCES="1")
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        control(args.swift, args.native, root)
        for title, cases in inputs(args.swift, root).items():
            rows = {}
            for name, source, scenario in cases:
                with tempfile.TemporaryDirectory(dir=root) as scratch:
                    rows[name] = measure(args.swift, args.native, source, Path(scratch),
                                         name.startswith("layout/"), scenario)
            print(f"\n## {title}\n")
            report(rows)


if __name__ == "__main__":
    main()
