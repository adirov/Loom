import argparse
import base64
import gzip
import json
from pathlib import Path
import re
import shutil

from first_causes import page_name, projection_directory
from pixels import select_pages
from replay import prepare
from theme_names import packet


SLIDE_MOTION = Path(__file__).resolve().parents[2] / "Sources/LoomCore/SlideMotion.swift"
FRAMES_PER_SECOND = 60


def sample_state(source):
    if not re.search(r"^(?:[A-Z]\w+\s*[(\{]|if |for )", source, re.M):
        return {}
    if re.search(r"^(?:Spacer\(|(?:Group|[HVZ]Stack)\s*\{\s*\})", source, re.M):
        return {}
    defaults = dict(re.findall(r"^state (\w+) = (.+)$", source, re.M))
    samples = {
        "0": {"width": 128, "height": 64, "side": 72, "availableWidth": 240, "percent": 48},
        "[0, 0]": {"size": [160, 44]},
        '""': {"label": "Loom", "name": "Loom", "title": "Loom", "visibleText": "Loom", "counterVisibleText": "12"},
        "false": {"visible": True, "shown": True},
        "[]": {"letters": ["L"]},
    }
    for key in defaults:
        if re.search(r"\bspans:\s*" + re.escape(key) + r"\b", source):
            samples["[]"][key] = [{"text": "12" if key == "counterSpans" else "Loom"}]
    rect = dict(x=10, y=4, width=64, height=16)
    if "in cover key" in source:
        samples["[]"]["cover"] = [rect]
    if "for row in rows key row.key" in source and "row.background" in source:
        samples["[]"]["rows"] = [
            dict(key=0, height=44, background="grayBackground"),
            dict(key=1, height=44, background="background"),
        ]
    if "facts.frame" in source and "beat" in source:
        samples["nil"] = {"facts": dict(beat=0, focused=True, anchor=0, head=0, tableSelected=False,
                                        frame=dict(rect, width=2))}
    facts = defaults.get("facts", "").strip()
    if '"segments": []' in facts and "facts.viewport" in source:
        samples[facts] = {"facts": dict(segments=[rect], viewport=dict(x=0, y=0, width=160, height=44))}
    if all(f'"{key}": []' in facts for key in ("columns", "rows", "cells")):
        samples[facts] = {"facts": dict(over=False, border=1, columns=[120, 120], rows=[32, 32], cells=[])}
    if '"regions": []' in facts and "facts.positions" in source and "region.ink" in source:
        region = dict(key="a", block="a", ink=rect)
        samples[facts] = {"facts": {"regions": [region], "positions": {"a": 0}, "from": 0, "to": 1, "focused": True}}
    if "stars.color" in source and "stars.side" in source:
        samples["null"] = {"stars": dict(color="#2481cc", side=32)}
    if "cell[1]" in source and "side / modules" in source:
        samples["[]"]["cells"] = [[1, 2], [2, 3], [4, 4]]
        samples["1"] = {"modules": 12}
    if "slice(touches," in source and 't.action == "fill"' in source:
        samples["[]"]["touches"] = [dict(action="fill", ink="#2481cc", alpha=1)]
    if set(("w", "h", "labelWidth", "labelHeight")) <= defaults.keys():
        samples.setdefault("1", {}).update(w=100, h=40)
        samples["0"].update(labelWidth=64, labelHeight=16)
    result = {}
    for key, value in defaults.items():
        options = samples.get(value.strip(), {})
        if key in options:
            result[key] = options[key]
    return result


def reveal_frames():
    duration = re.search(r"stripDuration: Double = ([0-9.]+)", SLIDE_MOTION.read_text())
    if not duration:
        raise ValueError("missing LoomSlideMotion.stripDuration")
    return int(float(duration[1]) * FRAMES_PER_SECOND) + 1


def reveal_tap(row, previous, corpus):
    errors = [previous.get(scale, {}) for scale in ("1", "2")]
    if not row["recorded"] or any(item.get("status") != "unavailable" for item in errors):
        return None
    pattern = r", step (\d+) [^\n]*?: cannot tap #(.+?): it is (?:outside|clipped)"
    matches = [re.search(pattern, item.get("error", "")) for item in errors]
    if not all(matches) or matches[0].groups() != matches[1].groups():
        return None
    at, target = matches[0].groups()
    at = int(at)
    if not at:
        return None
    with gzip.open(projection_directory(row, corpus) / "steps.gz", "rb") as stream:
        for _ in range(at):
            packet(stream)
            before = packet(stream)
        if not packet(stream).startswith(b"\x05\x03\0\0\0tap"):
            return None
    fields = {(path, key): value for _, path, key, value in
              (line.split(b"\t", 3) for line in before.splitlines())}
    ids = [path for (path, key), value in fields.items()
           if key == b"id" and value == b"s" + base64.b64encode(target.encode())]
    if len(ids) != 1:
        return None
    ancestor = ids[0]
    while b"." in ancestor:
        ancestor = ancestor.rsplit(b".", 1)[0]
        if (fields.get((ancestor, b"kind")) == b"s" + base64.b64encode(b"hscroll")
                and fields.get((ancestor, b"paint.text"), b"s") != b"s"):
            return at


def populate(row, state, recorder, corpus, output, tap=None, scenario=None):
    source = Path(row["bundle"])
    if tap is None and ((source / "page.mock.loom").is_file() or
                        scenario is None and (source / "page.mock.json").is_file()):
        return False
    bundle = output / "bundles" / source.name
    shutil.copytree(source, bundle)
    script = bundle / "script.json"
    plan = json.loads(script.read_text())
    if tap is None:
        mock = bundle / "page.mock.json"
        data = json.loads(mock.read_text(encoding="utf-8")) if mock.exists() else {}
        name = "pixelContent" if scenario is None else "pixelSample"
        if name in data.setdefault("scenarios", {}) or any(s.get("name") == name for s in plan["scripts"]):
            raise ValueError(f"scenario {name} already exists")
        sample = {"state": state} if scenario is None else scenario
        data["scenarios"][name] = sample
        mock.write_text(json.dumps(data))
        steps = [dict(op="mock", index=i) for i in range(len(sample.get("actions", [])))]
        if sample.get("update"):
            steps.append({"op": "update"})
        steps += [{"op": "frame"}, {"op": "idle"}]
        plan["scripts"].append({"name": name, "scenario": name, "steps": steps})
    else:
        for entry in plan["scripts"]:
            steps = entry["steps"]
            if 1 <= tap <= len(steps) and steps[tap - 1]["op"] == "fixture":
                steps[tap - 1:tap - 1] = [{"op": "frame"}] * reveal_frames()
                break
            tap -= len(steps) + 1
        else:
            raise ValueError("tap outside fixture")
    script.write_text(json.dumps(plan))
    count = sum(1 + len(entry["steps"]) for entry in plan["scripts"])
    (bundle / "steps").write_text(str(count))
    projection = output / "projection" / source.name
    projection.mkdir(parents=True)
    prepare(recorder, dict(row, bundle=str(bundle)), projection, Path(row.get("corpus", corpus)) / "telegram/profile")
    clusters = projection_directory(row, corpus) / "clusters"
    if clusters.exists():
        shutil.copyfile(clusters, projection / "clusters")
    return True


def main():
    parser = argparse.ArgumentParser()
    for name in ("manifest", "previous", "recorder", "output"):
        parser.add_argument(name, type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--reveal-taps", action="store_true")
    mode.add_argument("--scenarios", type=Path, help="additional mock scenarios by relative page path")
    args = parser.parse_args()
    corpus = args.manifest.resolve().parent
    with args.manifest.open(encoding="utf-8") as source:
        manifest = list(map(json.loads, source))
    if args.reveal_taps:
        with args.previous.open(encoding="utf-8") as source:
            previous = {page_name(row["page"]): row for row in map(json.loads, source)}
        rows = manifest
    else:
        rows = select_pages(manifest, args.previous, ["uniform frames"], corpus)
    args.output.mkdir()
    samples = json.loads(args.scenarios.read_text(encoding="utf-8")) if args.scenarios else {}
    added = {}
    for row in rows:
        if args.reveal_taps:
            tap = reveal_tap(row, previous.get(page_name(row["page"]), {}), corpus)
            if tap is not None and populate(row, None, args.recorder, corpus, args.output, tap):
                added[Path(row["bundle"]).name] = {"tap": tap}
            continue
        if args.scenarios:
            sample = samples.get(page_name(row["page"]))
            if sample is not None and populate(row, None, args.recorder, corpus, args.output, scenario=sample):
                added[Path(row["bundle"]).name] = sample
            continue
        page = Path(row["page"])
        if page.suffix != ".loom":
            continue
        state = sample_state(page.read_text(encoding="utf-8"))
        if state and populate(row, state, args.recorder, corpus, args.output):
            added[Path(row["bundle"]).name] = state
    (args.output / "content.json").write_text(json.dumps(added, indent=2))
    with (args.output / "drawing.jsonl").open("x") as output:
        for row in manifest:
            name = Path(row["bundle"]).name
            if name in added:
                row["bundle"] = str(args.output.resolve() / "bundles" / name)
                row["projection"] = str(args.output.resolve() / "projection" / name)
            row.setdefault("corpus", str(corpus))
            print(json.dumps(row), file=output)
    print(f"{len(added)} updated bundles")


if __name__ == "__main__":
    main()
