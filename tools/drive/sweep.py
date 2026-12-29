import argparse
from collections import Counter
import concurrent.futures
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time
from types import SimpleNamespace

here = Path(__file__).resolve().parent
api = SimpleNamespace(**runpy.run_path(str(here / "drive.py")))
measure = runpy.run_path(str(here / "motion.py"))["measure"]
standard = ("default", "empty", "loading", "full", "long", "error", "small", "large", "day", "night", "rtl")


def skin_changed(root, skin, changes):
    if skin == "builtin" or not any(p.startswith("skins/") for p in changes):
        return False
    seen = set()
    while isinstance(skin, str) and re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]*", skin) and skin not in seen:
        seen.add(skin)
        prefix = f"skins/{skin}/"
        for path in changes:
            if not path.startswith(prefix):
                continue
            name = path[len(prefix):]
            if (name in ("skin.json", "manifest.json", "theme.json", "style.json", "palette.json") or
                    re.fullmatch(r"icons/[^/]+\.svg", name) or
                    (re.fullmatch(r"components/[^/]+\.loom", name) and not name.endswith((".test.loom", ".mock.loom")))):
                return True
        folder = root / "skins" / skin
        try:
            single = folder / "skin.json"
            file = single if single.is_file() and not single.is_symlink() else folder / "manifest.json"
            if file.is_symlink() or not file.resolve().is_relative_to(root):
                return False
            manifest = json.loads(file.read_text(encoding="utf-8-sig"))
            skin = (manifest["manifest"] if file == single else manifest).get("extends")
        except (OSError, ValueError, KeyError, TypeError, AttributeError):
            return False
    return False


def documents(root, host, args):
    patterns = ("packages/*/Sources/Loom/*.loom", "packages/*/Sources/*/Loom/*.loom") if host else ("**/*.loom",)
    files = (file for pattern in patterns for file in root.glob(pattern))
    pages = {p.stem if host else p.relative_to(root).as_posix(): p for p in files
             if not p.name.endswith((".test.loom", ".mock.loom")) and
             not any(part.startswith(".") for part in p.relative_to(root).parts) and
             p.resolve().is_relative_to(root)}
    if args.list:
        names = list(dict.fromkeys(n.strip() for n in args.list.split(",")))
        for name in names:
            if name not in pages:
                raise ValueError(f"unknown document {name}")
        return [(name, pages[name]) for name in names]
    if args.changed is not None:
        def git(*parts):
            raw = subprocess.check_output(["git", "-C", root, *parts])
            return {p for p in raw.decode("utf-8").split("\0") if p}
        changes = git("diff", "--no-renames", "--name-only", "-z", "--end-of-options", args.changed, "--")
        changes |= git("ls-files", "-zo", "--exclude-standard")
        if not any("LoomTelegram/Resources/" in p or p.endswith("/Localizable.strings") or
                   (host and p in ("tools/loom/theme/themes.json", "packages/Loom")) for p in changes) and not (
                   host and skin_changed(root, getattr(args, "skin", "builtin"), changes)):
            changed = {root / re.sub(r"\.(?:mock\.(?:json|loom)|test\.loom)$", ".loom", p) for p in changes}
            while True:
                more = {page for page in pages.values() if page not in changed and any(
                    (page.parent / path).resolve() in changed
                    for path in re.findall(r'^import .*?"([^"]+\.loom)"', page.read_text(encoding="utf-8"), re.M))}
                if not more:
                    break
                changed.update(more)
            pages = {name: page for name, page in pages.items() if page in changed}
    return sorted(pages.items())


def scenarios(file):
    mock = file.with_suffix(".mock.json")
    if mock.is_file():
        source = json.loads(mock.read_text(encoding="utf-8-sig"))
        defaults = source.get("scenarios", {}).get("default", {})
        return {key: {**source.get(key, {}), **defaults.get(key, {})} for key in ("state", "libraries")}, list(source.get("scenarios", {}))
    mock = file.with_suffix(".mock.loom")
    names = re.findall(r'^scenario\s+"([^"]+)"', mock.read_text(encoding="utf-8"), re.M) if mock.exists() else []
    return {}, names


def setup_for(case, base, names):
    setup = {"motion": True}
    if case in names:
        return setup, ["--scenario", case]
    if case in ("empty", "full", "long"):
        return setup, ["--data", {"empty": "none", "full": "many", "long": "long"}[case]]
    if case in ("small", "large"):
        setup["width"], setup["height"] = (320, 480) if case == "small" else (1024, 960)
    elif case in ("day", "night"):
        setup["theme"] = "light" if case == "day" else "dark"
    elif case == "rtl":
        setup["direction"] = "rtl"
    elif case in ("loading", "error"):
        changed = False
        def variant(value, key=""):
            nonlocal changed
            if isinstance(value, dict):
                return {k: variant(v, k) for k, v in value.items()}
            if isinstance(value, list):
                return [variant(item) for item in value]
            if case == "loading" and key.lower() in ("loading", "isloading", "pending") and isinstance(value, bool):
                changed = True
                return True
            if case == "error" and key.lower() in ("error", "failed", "haserror") and isinstance(value, (str, bool)):
                changed = True
                return True if isinstance(value, bool) else "Unavailable"
            return value
        setup.update(variant(base))
        if not changed:
            raise ValueError("no matching mock data or named case")
    elif case not in ("default", "full"):
        raise ValueError("no such case")
    return setup, []


def steps(rows):
    selectors = Counter(key for row in rows if row.get("visible")
                        for key in {row.get("id"), row["path"]})
    for row in rows:
        if row["disabled"] or row.get("duplicate") or not row.get("visible"):
            continue
        key = row.get("id") or row["path"]
        if selectors[key] > 1 and selectors[row["path"]] == 1:
            key = row["path"]
        actions = row["actions"]
        if "toggle" in actions:
            yield row, {"toggle": key}
        elif "press" in actions:
            yield row, {"press": key}
        elif "type" in actions:
            yield row, {"type": [key, "Test"]}
        elif "choose" in actions:
            yield row, {"choose": [key, 0 if row.get("value") else 1]}


def check(job, options, host, attempted):
    name, file, case, base, names = job
    findings = []
    def note(problem, source=None, element=""):
        finding = dict(screen=name, case=case, problem=problem, element=element, source=source or file.name + ":1")
        if finding not in findings:
            findings.append(finding)
    try:
        setup, flags = setup_for(case, base, names)
        if options.open_only:
            setup.pop("motion")
        with tempfile.TemporaryDirectory() as folder:
            extra = host(SimpleNamespace(screen=name, skin=options.skin, language=options.language), Path(folder))[1] if host else (
                ["--prelude", options.prelude] if options.prelude else [])
            command = [api.binary(), file, "--drive", *extra, *flags]
            seen = set()
            def review(session):
                for issue in session.findings:
                    key = (issue["rule"], issue["element"], issue["detail"])
                    if key not in seen:
                        note(f'{issue["rule"]} {issue["detail"]}', issue.get("source"), issue["element"])
                        seen.add(key)
            def motion(session, start):
                result = measure(session, start, options, False)
                sources = {r.get("id"): r.get("source") for r in session.rows}
                for issue in result["warnings"]:
                    key = (issue["rule"], issue["element"])
                    if key not in seen:
                        note(f'{issue["rule"]} at {issue["ms"]} ms', sources.get(issue["element"]), issue["element"])
                        seen.add(key)
            def explore(session):
                nonlocal last
                review(session)
                for missing in session.missing:
                    slot = re.escape(missing.split()[0])
                    match = re.compile(r"^\s*state\s+" + slot + r"\b")
                    lines = file.read_text(encoding="utf-8").splitlines()
                    line = next((i for i, text in enumerate(lines, 1) if match.search(text)), 1)
                    note("Missing mock data " + missing, f"{file.name}:{line}")
                if options.open_only:
                    return
                motion(session, session.sample)
                pending = set()
                scrolled = set()
                while True:
                    current = {}
                    for row, step in steps(session.rows):
                        verb, argument = next(iter(step.items()))
                        key = argument[0] if isinstance(argument, list) else argument
                        target = (verb, key)
                        if target not in attempted:
                            current[target] = row, step
                    pending.update(current)
                    if len(attempted) >= 256:
                        note("Stopped at 256 actions on this screen")
                        return
                    start = session.sample
                    if current:
                        target, (row, step) = next(iter(current.items()))
                        pending.discard(target)
                        attempted.add(target)
                        last = target, row.get("source")
                        try:
                            session.act(step)
                        except ValueError as error:
                            if str(error) == "LoomDesktop stopped before replying":
                                raise
                            note(f"{target[0]} refused, {error}", last[1], target[1])
                            last = None
                            continue
                    else:
                        scroll = next((row for row in session.rows if row.get("visible") and not row["disabled"]
                                       and "scroll" in row["actions"] and row["path"] not in scrolled), None)
                        if not scroll:
                            return bool(pending)
                        path = scroll["path"]
                        axis = 1 if scroll["kind"] == "scroll" else 0
                        old = [(r.get("id"), r["frame"]) for r in session.rows]
                        last = ("scroll", path), scroll.get("source")
                        session.exchange(dict(action="scroll", target=path, value=max(1, scroll["frame"][axis+2] * .8)))
                        session.exchange(dict(action="sample", value=1))
                        start = session.sample
                        scrolls[path] = scrolls.get(path, 0) + 1
                        if old == [(r.get("id"), r["frame"]) for r in session.rows] or scrolls[path] >= 16:
                            scrolled.add(path)
                    motion(session, start)
                    last = None
                    review(session)

            for retry in range(16):
                last = None
                scrolls = {}
                again = []
                with tempfile.TemporaryFile() as diagnostics:
                    try:
                        api.drive(command, setup, [], replay=lambda session: again.append(explore(session)), diagnostics=diagnostics)
                        if not any(again):
                            break
                    except (OSError, ValueError) as error:
                        diagnostics.seek(0)
                        details = diagnostics.read(2048).decode("utf-8", errors="replace").splitlines()
                        message = next((line for line in details if "LoomDesktop:" in line), str(error))
                        if last:
                            (verb, key), source = last
                            note(f"{verb} refused, {message}", source, key)
                            if verb != "scroll" and "LoomDesktop:" in message:
                                continue
                        elif message.endswith("0:0: no views"):
                            note("No standalone view")
                        else:
                            location = re.search(r"(\d+):(\d+):", message)
                            note(message, file.name + ":" + (location.group(1) if location else "1"))
                        break
            else:
                note("Stopped after 16 attempts to restore the fixture")
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        note(str(error))
    return findings


def survey(job, options, host):
    name, file, cases, base, names = job
    attempted = set()
    findings = []
    total = 0
    for case in cases:
        total += 1
        issues = check((name, file, case, base, names), options, host, attempted)
        findings.extend(issues)
        if any(issue["problem"] == "No standalone view" for issue in issues):
            break
    return total, len(attempted), findings


def main(argv, host, root):
    parser = argparse.ArgumentParser(description="Survey Loom mocks in separate processes")
    choice = parser.add_mutually_exclusive_group(required=True)
    choice.add_argument("--all", action="store_true")
    choice.add_argument("--list", help="comma-separated screen ids or project-relative files")
    choice.add_argument("--changed", nargs="?", const="HEAD", help="relative to this Git revision, default HEAD")
    parser.add_argument("--cases", help="comma-separated cases, default all standard and named cases")
    parser.add_argument("--open-only", action="store_true", help="only check initial layout and data")
    parser.add_argument("--duration", type=int, default=600)
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--json", action="store_true")
    if host:
        parser.add_argument("--skin", default="builtin")
        parser.add_argument("--language", default="en")
    else:
        parser.add_argument("--prelude", type=Path)
    args = parser.parse_args(argv)
    if not 1 <= args.jobs <= 12 or not 100 <= args.duration <= 2000:
        parser.error("use 1 to 12 workers and 100 to 2000 virtual milliseconds")
    args.still, args.reduced_motion = [], False
    started = time.monotonic()
    try:
        api.binary()
        selected = documents(root, host, args)
        jobs = []
        for name, file in selected:
            try:
                base, names = scenarios(file)
            except (OSError, ValueError, TypeError, AttributeError):
                base, names = {}, []
            cases = args.cases.split(",") if args.cases else [*standard, *names]
            jobs.append((name, file, list(dict.fromkeys(cases)), base, names))
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.error(str(error))
    if not args.json:
        print("Screen\tCase\tFinding\tElement\tSource", flush=True)
    actions = count = skipped = total = 0
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for visits, attempts, findings in pool.map(lambda job: survey(job, args, host), jobs):
            total += visits
            actions += attempts
            skipped += sum(issue["problem"] in ("No standalone view", "no matching mock data or named case") for issue in findings)
            count += len(findings)
            for finding in findings:
                print(api.quote(finding) if args.json else "\t".join(api.quote(v) for v in finding.values()))
    print(api.quote(dict(screens=len(selected), cases=total, actions=actions, findings=count-skipped, unavailable=skipped,
                         seconds=round(time.monotonic()-started, 2))))
