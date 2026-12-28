#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import threading
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent
ALLOWED = 0.02


def documents(root):
    folders = [f for f in root.glob("packages/*/Sources/*/Loom") if "/packages/Loom/" not in str(f)]
    return {f.name[:-5]: f for folder in folders for f in folder.rglob("*.loom") if not f.name.endswith((".test.loom", ".mock.loom"))}


def own_theme(screen, scenario):
    data = screen.with_name(screen.name[:-5] + ".mock.json")
    if data.exists():
        file = json.loads(data.read_text())
        return (file.get("scenarios", {}).get(scenario) or {}).get("theme") or file.get("theme")
    blocks = screen.with_name(screen.name[:-5] + ".mock.loom")
    found = re.findall(r'^\s*theme\("(\w+)"\)', blocks.read_text(), re.M) if blocks.exists() else []
    return found[0] if found else None


def tool(work):
    source, binary = HERE / "compare.swift", work / "compare"
    if not binary.exists() or binary.stat().st_mtime < source.stat().st_mtime:
        subprocess.run(["swiftc", "-O", "-swift-version", "5", "-o", binary, source], check=True)
    return binary


def inputs(root, work):
    icons = work / "icons"
    icons.mkdir(parents=True, exist_ok=True)
    index = {}
    for link in icons.glob("*.png"):
        link.unlink()
    for file in (root / "tools/loom/theme/images").glob("*.png"):
        (icons / file.name).symlink_to(file)
        index[file.stem] = {"file": file.name}
    (icons / "icons.json").write_text(json.dumps(index))
    raw = (root / "Telegram-Mac/en.lproj/Localizable.strings").read_bytes()
    text = raw.decode("utf-16" if raw[:2] in (b"\xff\xfe", b"\xfe\xff") else "utf-8")
    strings = work / "Localizable.strings"
    strings.write_text(text, encoding="utf-8")
    return ["--prelude", str(root / "packages/LoomTelegram/Sources/LoomTelegram/Resources/prelude.loom"), "--icons", str(icons), "--strings", str(strings)]


def fingerprint(root, cli, drawing):
    settings = {k: v for k, v in drawing.items() if k.startswith(("LOOM_", "TG_LOOM_", "GPUI_", "LC_")) or k in ("LANG", "TZ")}
    outside = [pathlib.Path(v) for v in settings.values() if os.path.isabs(v)]
    resources = [pathlib.Path(settings[k]) for k in ("LOOM_LAYOUT_RESOURCES", "LOOM_SKIN_SOURCE") if settings.get(k)]
    folders = [*resources, *root.glob("packages/*/Sources/*/Loom"), root / "packages/LoomTelegram/Sources/LoomTelegram/Resources", root / "tools/loom/theme", *cli.parent.glob("Loom*.bundle"), *cli.parent.glob("Loom*.resources")]
    named = [cli, root / "Telegram-Mac/en.lproj/Localizable.strings", *outside]
    digest = hashlib.sha256(json.dumps([str(root), sorted(settings.items())]).encode())
    for file in sorted({f for f in [*named, *(f for folder in folders for f in folder.rglob("*"))] if f.is_file()}):
        digest.update(str(file).encode() + b"\0" + hashlib.sha256(file.read_bytes()).digest())
    return digest.hexdigest()[:12]


def attempt(command, output, limit, environment=None):
    output.unlink(missing_ok=True)
    try:
        done = subprocess.run(command, capture_output=True, text=True, errors="replace", timeout=limit, env=environment)
    except subprocess.TimeoutExpired:
        return "timed out"
    if done.returncode or not output.exists():
        return ((done.stderr or done.stdout).strip().splitlines() or [f"exit {done.returncode}"])[-1][:240]
    return None


def main():
    parser = argparse.ArgumentParser(description="Draw Telegram screens with Core Animation and with LoomDesktop and compare the pictures.")
    parser.add_argument("telegram", type=pathlib.Path)
    parser.add_argument("--cli", required=True)
    parser.add_argument("--desktop", required=True)
    parser.add_argument("--work", type=pathlib.Path, required=True)
    parser.add_argument("--screens", nargs="*")
    parser.add_argument("--jobs", type=int, default=min(12, os.cpu_count() or 4))
    parser.add_argument("--theme", choices=["light", "dark"])
    parser.add_argument("--sheets", action="store_true")
    parser.add_argument("--glass", choices=["flat", "metal"], default="flat", help="compare without glass effects, or glass drawn by GPUI with Core Animation's Metal glass")
    options = parser.parse_args()
    root, work = options.telegram.resolve(), options.work.resolve()
    shots = work / "shots"
    shots.mkdir(parents=True, exist_ok=True)
    files = documents(root)
    names = options.screens or (root / "tools/arena/screens.txt").read_text().split()
    shared, binary = inputs(root, work), tool(work)
    metal = options.glass == "metal"
    drawing = {**os.environ, "TG_LOOM_METAL_GLASS": "1" if metal else "0"}
    cli = pathlib.Path(shutil.which(options.cli) or options.cli).resolve()
    identity = fingerprint(root, cli, drawing)
    references = work / f"reference-{identity}"
    references.mkdir(exist_ok=True)
    started = time.time()

    def draw(job):
        name, theme = job
        screen, _, scenario = name.partition("@")
        file, picked = files[screen], ["--scenario", scenario] if scenario else []
        expected, actual = references / f"{name}.{theme}.png", shots / f"{name}.{theme}.png"
        if not expected.exists():
            part = expected.with_name(f"part.{threading.get_ident()}.{expected.name}")
            failed = attempt([options.cli, "shot", str(file), str(part), "--repo", str(root), *picked, *(["--dark"] if theme == "dark" else [])], part, 120, drawing)
            if failed:
                return {"name": f"{name}.{theme}", "error": "reference: " + failed}
            part.rename(expected)
        look = str(root / "tools/loom/theme/themes.json") + (":Night" if "dark" in (theme, own_theme(file, scenario)) else ":Day")
        failed = attempt([options.desktop, str(file), *shared, *picked, "--theme", look, "--fixture", "--glass", "gpui" if metal else "flat", "--shot", str(actual)], actual, 60)
        return {"name": f"{name}.{theme}", "error": failed} if failed else (f"{name}.{theme}", expected, actual)

    jobs = [(name, theme) for name in names for theme in ([options.theme] if options.theme else ["light", "dark"])]
    multiplicity = Counter(jobs)
    copies = {f"{name}.{theme}": count for (name, theme), count in multiplicity.items()}
    with ThreadPoolExecutor(options.jobs) as pool:
        drawn = list(pool.map(draw, multiplicity))
        pairs = [d for d in drawn if isinstance(d, tuple)]
        lines = ["\t".join(map(str, [*p, *([shots / f"{p[0]}.sheet.png"] if options.sheets else [])])) for p in pairs]
        parts = [part for i in range(options.jobs) if (part := lines[i::options.jobs])]
        measured = [r for out in pool.map(lambda part: subprocess.run([binary], input="\n".join(part), capture_output=True, text=True, check=True).stdout, parts) for r in json.loads(out)]
    for r in measured:
        if "error" in r:
            (references / f"{r['name']}.png").unlink(missing_ok=True)
    if fingerprint(root, cli, drawing) != identity:
        shutil.rmtree(references)
    measured = [r for r in measured for _ in range(copies.get(r["name"], 1))]
    results = [d for d in drawn if isinstance(d, dict) for _ in range(copies[d["name"]])] + measured
    results.sort(key=lambda r: (-r.get("far", 2), r["name"]))
    (work / "report.json").write_text(json.dumps(results, indent=1))
    failed = [r for r in results if "error" in r]
    passed = [r for r in measured if r.get("far", 1) <= ALLOWED]
    for r in results if options.screens else results[:40]:
        print(f"{r['name']}: {r['error']}" if "error" in r else f"{r['name']}: {r['far']:.2%} over 40, {r['near']:.2%} over 8, {r['tiles']} tiles, worst at {r['worst']}")
    print(f"{len(passed)} of {len(jobs)} within {ALLOWED:.0%}, {len(failed)} not compared, {time.time() - started:.0f} s")
    return 0 if len(passed) == len(jobs) else 1


if __name__ == "__main__":
    sys.exit(main())
