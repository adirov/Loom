import argparse
import collections
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading


def binary():
    name = "LoomDesktop.exe" if os.name == "nt" else "LoomDesktop"
    desktop = Path(__file__).resolve().parents[2] / "Devkit" / "desktop"
    if os.getenv("LOOM_DESKTOP"):
        return Path(os.environ["LOOM_DESKTOP"]).resolve(strict=True)
    for folder in ("dist/LoomDesktop", ".build/release", ".build/debug"):
        file = desktop / folder / name
        if file.is_file():
            return file
    if shutil.which(name):
        return shutil.which(name)
    raise ValueError("Build LoomDesktop with Devkit/desktop/package.sh or set LOOM_DESKTOP to its executable")


escaped = {code: f"\\u{code:04x}" for code in (0x85, *range(0x2028, 0x202f), *range(0x2066, 0x206a))}


def quote(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False).translate(escaped)


def decode(value):
    return json.loads(value, parse_constant=lambda n: int(n))


def controls(rows):
    parents = []
    for row in rows:
        del parents[row["depth"]:]
        kind = row["kind"]
        row["disabled"] = bool(row.get("disabled") or parents and parents[-1]["disabled"])
        row["role"] = row.get("role") or ("button" if row.get("tappable") and kind not in
                                          ("toggle", "segments", "textField", "searchField") else kind)
        row["title"] = row.get("text") or row.get("label", "")
        row["actions"] = []
        if kind in ("textField", "searchField", "codeField"):
            row["actions"] = ["type", "focus"]
        elif kind == "segments":
            row["actions"] = ["choose"]
        elif kind in ("scroll", "hscroll"):
            row["actions"] = ["scroll"]
        elif row.get("tappable") or kind in ("toggle", "button"):
            row["actions"] = ["toggle" if row["role"] in ("toggle", "switch", "checkBox") else "press"]
        if kind == "toggle" and row.get("visible"):
            for parent in reversed(parents):
                if parent["actions"]:
                    if parent["actions"] == ["press"]:
                        parent["actions"].append("toggle")
                        parent["value"] = row.get("value")
                        row["duplicate"] = not row.get("id")
                    break
        if row["title"] and row.get("visible"):
            for parent in reversed(parents):
                if parent["actions"] and "scroll" not in parent["actions"]:
                    if not parent["title"]:
                        parent["title"] = row["title"]
                    if parent["title"] == row["title"] and not row["actions"] and not row.get("id"):
                        row["duplicate"] = True
                    break
        parents.append(row)
    return rows


def resolve(rows, selector, optional=False):
    if isinstance(selector, str) and selector:
        matches = [r for r in rows if selector in (r.get("id"), r["path"])]
    elif isinstance(selector, dict) and set(selector) == {"role", "text"}:
        matches = [r for r in rows if r["role"] == selector["role"] and selector["text"] in (r["title"], r.get("label")) and isinstance(selector["text"], str)]
    else:
        raise ValueError('use an id or {"role":"button","text":"Save"}')
    visible = [r for r in matches if r.get("visible")]
    if len(visible) > 1:
        raise ValueError(f"ambiguous {quote(selector)} matches {len(visible)} visible elements")
    if visible:
        return visible[0]
    if optional:
        return None
    reason = "no such element" if not matches else "outside the window" if matches[0].get("offscreen") else "hidden or clipped"
    raise ValueError(f"{quote(selector)} is {reason}")


def summary(rows, frames=False):
    for row in rows:
        if not row.get("visible") or row.get("duplicate"):
            continue
        if not (row["actions"] or row["title"] or row.get("id")):
            continue
        result = dict(id=row.get("id", row["path"]), role=row["role"], enabled=not row["disabled"])
        if row["title"]:
            result["text"] = row["title"]
        if row.get("label") and row["label"] != row["title"]:
            result["label"] = row["label"]
        if row["actions"] and result["enabled"]:
            result["actions"] = row["actions"]
        for key in ("focused", "value", "selected"):
            if key in row and not (key == "value" and "type" in row["actions"]):
                result[key] = row[key]
        if frames:
            result["frame"] = row["frame"]
        yield result


def row_insets(rows):
    stack = []
    groups = collections.defaultdict(list)
    for row in rows:
        del stack[row["depth"]:]
        parent = stack[-1] if stack else None
        candidate = None
        if parent and parent[0]["kind"] == "vstack" and row.get("id") and row.get("visible"):
            candidate = (row, set())
            groups[parent[0]["path"]].append(candidate)
        if row["kind"] == "text" and row.get("text") and row.get("visible"):
            for _, ancestor in reversed(stack):
                if ancestor:
                    ancestor[1].add(row["frame"][0] - ancestor[0]["frame"][0])
                    break
        stack.append((row, candidate))
    for siblings in groups.values():
        if len(siblings) < 3 or any(len(edges) != 1 for _, edges in siblings):
            continue
        frames = [r["frame"] for r, _ in siblings]
        if any(a[0] != b[0] or a[2] != b[2] or abs(a[1] + a[3] - b[1]) > 1 for a, b in zip(frames, frames[1:])):
            continue
        offsets = [next(iter(edges)) for _, edges in siblings]
        if min(offsets) < 0 or max(offsets) > 32 or max(offsets) - min(offsets) < 4:
            continue
        first = siblings[0][0]
        for (row, _), offset in zip(siblings[1:], offsets[1:]):
            if abs(offset - offsets[0]) >= 4:
                yield dict(rule="rowInsets", element=row["id"], source=row.get("source"),
                           detail=f'Text starts {abs(offset - offsets[0])} pt {"left" if offset < offsets[0] else "right"} of {first["id"]}')
                break


class Session:
    def __init__(self, process):
        self.process = process
        self.rows = []
        self.findings = []
        self.effects = []

    def exchange(self, command):
        self.process.stdin.write(quote(command) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line:
            raise ValueError("LoomDesktop stopped before replying")
        report = decode(line)
        self.rows = controls(report["rows"])
        self.findings = [*row_insets(self.rows), *report["findings"]]
        self.missing = report["missing"]
        for key in ("changed", "events", "calls"):
            if report[key]:
                self.effects.append({key: list(dict.fromkeys(report[key]))})

    def act(self, step):
        if not isinstance(step, dict) or len(step) != 1:
            raise ValueError("each step needs exactly one action")
        name, argument = next(iter(step.items()))
        if name in ("back", "key", "advance"):
            value = "escape" if name == "back" else argument
            self.exchange(dict(action="advance" if name == "advance" else "key", value=value))
            return
        if name in ("scrollTo", "waitFor"):
            direction = 1
            for _ in range(64):
                if resolve(self.rows, argument, True):
                    return
                if name == "waitFor":
                    self.exchange(dict(action="advance", value=50))
                    continue
                scroll = next((r for r in self.rows if r.get("visible") and "scroll" in r["actions"]), None)
                if not scroll:
                    break
                axis = 1 if scroll["kind"] == "scroll" else 0
                old = [(r.get("id"), r["frame"]) for r in self.rows]
                self.exchange(dict(action="scroll", target=scroll["path"], value=direction * max(1, scroll["frame"][axis+2] * .75)))
                if old == [(r.get("id"), r["frame"]) for r in self.rows]:
                    if direction < 0:
                        break
                    direction = -1
            if not resolve(self.rows, argument, True):
                raise ValueError(f"{name} could not reach {quote(argument)}")
            return
        verbs = {"press": "tap", "toggle": "tap", "choose": "select", "type": "type",
                 "drag": "move", "focus": "focus", "menu": "menu"}
        if name not in verbs:
            raise ValueError(f"unsupported action {quote(name)}")
        pair = name in ("type", "choose", "drag")
        if pair and (not isinstance(argument, list) or len(argument) != 2):
            raise ValueError(f"{name} needs [target, value]")
        row = resolve(self.rows, argument[0] if pair else argument)
        if row["disabled"]:
            raise ValueError("disabled")
        command = dict(action=verbs[name], target=row["path"])
        if name == "drag":
            command["to"] = resolve(self.rows, argument[1])["path"]
        elif pair:
            command["value"] = argument[1]
        if name == "toggle" and "toggle" not in row["actions"]:
            raise ValueError("target is not a toggle")
        if name == "focus" and "focus" not in row["actions"]:
            raise ValueError("target does not take text focus")
        self.exchange(command)


def drive(command, setup, steps, frames=False, focus=None):
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as process:
        deadline = threading.Timer(90, process.kill)
        deadline.start()
        try:
            session = Session(process)
            session.exchange(setup)
            if focus:
                session.act(dict(focus=focus))
            report = dict(missing=session.missing, findings=session.findings)
            current = list(summary(session.rows, frames))
            if not steps:
                report["elements"] = current
            else:
                report["steps"] = []
            initial = session.findings
            for index, step in enumerate(steps):
                session.effects.clear()
                try:
                    session.act(step)
                except ValueError as error:
                    raise ValueError(f"step {index + 1} {quote(step)} failed, {error}") from error
                after = list(summary(session.rows, frames))
                remaining = collections.Counter(r["id"] for r in current) - collections.Counter(r["id"] for r in after)
                before = collections.Counter(map(quote, current))
                shown = []
                for row in after:
                    key = quote(row)
                    if before[key]:
                        before[key] -= 1
                    else:
                        shown.append(row)
                report["steps"].append(dict(action=next(iter(step)), effects=list(session.effects),
                                            removed=list(remaining.elements()), shown=shown))
                current = after
                report["findings"] = [item for item in session.findings if item not in initial]
            process.stdin.close()
            if process.wait():
                raise ValueError("LoomDesktop could not finish this page")
            return report
        finally:
            try:
                process.stdin.close()
                process.wait(timeout=3)
            except (OSError, subprocess.TimeoutExpired):
                process.kill()
            finally:
                deadline.cancel()


def describe(row):
    role = row["role"]
    words = [quote(row["id"]), role if role.isascii() and role.isidentifier() else quote(role), quote(row.get("text", "")), "enabled" if row["enabled"] else "disabled"]
    if row.get("actions"):
        words.append("/".join(row["actions"]))
    words.extend(f"{k}={quote(row[k])}" for k in ("label", "selected", "value", "focused", "frame") if k in row)
    return " ".join(words)


def text(report):
    if report["missing"]:
        yield "Missing mock data " + quote(report["missing"])
    if "elements" in report:
        yield from map(describe, report["elements"])
        if not any(r.get("text") or set(r.get("actions", [])) - {"scroll"} for r in report["elements"]):
            yield "No visible text or controls"
    for index, step in enumerate(report.get("steps", []), 1):
        yield f"{index} {step['action']} " + (quote(step["effects"]) if step["effects"] else "handled")
        if step["removed"]:
            yield "- " + quote(step["removed"])
        for row in step["shown"]:
            yield "+ " + describe(row)
    counts = collections.Counter(item["rule"] for item in report["findings"])
    if counts:
        yield "Review " + quote(counts)
        yield from (quote(f) for f in report["findings"][:3])


def main(argv=None, host=None):
    if os.name == "nt":
        sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="Drive a Loom mock by id or role and text, without a window")
    parser.add_argument("screen", help="Telegram screen id" if host else "path to a .loom document")
    parser.add_argument("--case", help="named scenario from the adjacent mock")
    parser.add_argument("--platform", default="host", help="host, macos, windows or linux (native host only)")
    if host:
        parser.add_argument("--language", default="en")
        parser.add_argument("--skin", default="builtin")
    else:
        parser.add_argument("--prelude", type=Path)

    parser.add_argument("--state", type=decode, default={})
    parser.add_argument("--data", type=decode, default={}, help="JSON mock library responses by function name")
    parser.add_argument("--strings", type=decode, default={})
    parser.add_argument("--steps", type=decode, default=[],
                        help='JSON steps, e.g. [{"type":["name","Sam"]},{"press":"save"}]. '
                        'Use press, type, choose, toggle, focus, menu, scrollTo, drag, key, back, waitFor or advance.')
    parser.add_argument("--size", help="WIDTHxHEIGHT in points")
    parser.add_argument("--scale", type=float, default=2)
    parser.add_argument("--focus", help="focus this input before reporting or acting")
    parser.add_argument("--tokens", type=int, default=650, help="approximate text budget, default 650")
    parser.add_argument("--request", type=Path, help="read a JSON object with the same option names from a file")
    for flag in ("night", "day", "rtl", "frames", "reduced-motion", "json"):
        parser.add_argument("--" + flag, action="store_true")
    args = parser.parse_args(argv)
    with tempfile.TemporaryDirectory() as temp:
        try:
            if args.request:
                fields = decode(args.request.read_text(encoding="utf-8-sig"))
                if not isinstance(fields, dict):
                    raise ValueError("expected a JSON request object")
                for name, value in fields.items():
                    key = name.replace("-", "_")
                    if key not in vars(args) or key in ("screen", "request"):
                        raise ValueError(f"unknown option {name}")
                    current = getattr(args, key)
                    if isinstance(current, str) and not isinstance(value, str):
                        raise ValueError(f"{name} expects a string")
                    if type(current) in (int, float) and type(value) not in (int, float):
                        raise ValueError(f"{name} expects a number")
                    if isinstance(current, bool) and not isinstance(value, bool):
                        raise ValueError(f"{name} expects a boolean")
                    if current is None and not isinstance(value, str):
                        raise ValueError(f"{name} expects a string")
                    setattr(args, key, value)
            run(args, host, Path(temp))
        except (OSError, ValueError, TypeError, subprocess.CalledProcessError) as error:
            parser.error(str(error))


def run(args, host, temp):
    native = {"win32": "windows", "darwin": "macos"}.get(sys.platform, sys.platform)
    if args.platform not in ("host", native):
        raise ValueError(f"this host runs {native}. Run the same request on {args.platform} for that platform look")
    file, extra = host(args, temp) if host else (Path(args.screen), ["--prelude", args.prelude] if args.prelude else [])
    if not file.is_file() or file.suffix != ".loom":
        raise ValueError(f"cannot open {file}")
    setup = dict(state=args.state, libraries=args.data, strings=args.strings)
    if args.day and args.night:
        raise ValueError("choose one of --day and --night")
    if not all(isinstance(item, dict) for item in setup.values()):
        raise ValueError("--state, --strings and --data take JSON objects")
    if args.size:
        try:
            setup["width"], setup["height"] = map(int, args.size.split("x"))
        except ValueError:
            raise ValueError("use --size WIDTHxHEIGHT in points") from None
    if args.rtl:
        setup["direction"] = "rtl"
    if args.night or args.day:
        setup["theme"] = "dark" if args.night else "light"
    if args.reduced_motion:
        setup["reducedMotion"] = True
    if not isinstance(args.steps, list) or len(args.steps) > 100:
        raise ValueError("--steps expects at most 100 actions")
    command = [binary(), file.resolve(), "--drive", "--scale", str(args.scale), *extra]
    if args.case:
        command += ["--scenario", args.case]
    report = drive(command, setup, args.steps, args.frames, args.focus)
    if args.json:
        print(quote(report))
    else:
        remaining = max(256, args.tokens) * 3
        for line in text(report):
            remaining -= len(line.encode()) + 1
            if remaining < 0:
                print("… more with --tokens or --json")
                break
            print(line)


if __name__ == "__main__":
    main()
