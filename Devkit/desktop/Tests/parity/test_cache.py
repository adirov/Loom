import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

CHECK = pathlib.Path(os.environ.get("PARITY_CHECK", pathlib.Path(__file__).with_name("check.py"))).resolve()
RENDERER = r"""#! /usr/bin/env python3
import hashlib, os, pathlib, struct, sys, zlib
reference = pathlib.Path(sys.argv[0]).name == "loomc-telegram"
source = pathlib.Path(sys.argv[2] if reference else sys.argv[1])
root = source.parents[5]
output = pathlib.Path(sys.argv[3] if reference else sys.argv[sys.argv.index("--shot") + 1])
mode = os.environ.get("REFERENCE_MODE", "") if reference else os.environ.get("DESKTOP_MODE", "")
with open(os.environ["CALL_LOG"], "a") as log:
    log.write(("reference" if reference else "desktop") + "\n")
if mode == "no-output":
    sys.exit(0)
if "EDIT" in os.environ:
    pathlib.Path(os.environ["EDIT"]).write_bytes(b"new")
if mode == "malformed":
    output.write_bytes(b"not a PNG")
    sys.exit(0)
files = [
    source, source.with_name("demo.mock.json"), source.with_name("demo.mock.loom"),
    source.with_name("helper.loom"), source.with_name("art.svg"),
    root / "packages/LoomTelegram/Sources/LoomTelegram/Resources/prelude.loom",
    root / "packages/LoomTelegram/Sources/LoomTelegram/Resources/families/buttons.loom",
    root / "tools/loom/theme/themes.json",
    root / "Telegram-Mac/en.lproj/Localizable.strings",
]
icon = root / "tools/loom/theme/images/icon.png" if reference else pathlib.Path(sys.argv[sys.argv.index("--icons") + 1]) / "icon.png"
files.append(icon)
state = [p.read_bytes() if p.exists() else b"missing" for p in files]
if mode == "old":
    state[0] = b"old"
state.extend(os.environ.get(key, "").encode() for key in ("LOOM_SHOT_SYMBOLS", "TG_LOOM_GLASS_BACKEND"))
color = hashlib.sha256(b"\x00".join(state)).digest()[:3]
def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
output.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)) +
    chunk(b"IDAT", zlib.compress(b"\x00" + color)) + chunk(b"IEND", b""))
if mode == "failed-output":
    sys.exit(3)
"""
COMPARATOR = r"""#! /usr/bin/env python3
import pathlib, json, sys
rows = []
for line in sys.stdin:
    name, a, b, *_ = line.rstrip("\n").split("\t")
    left, right = pathlib.Path(a).read_bytes(), pathlib.Path(b).read_bytes()
    if not left.startswith(b"\x89PNG") or not right.startswith(b"\x89PNG"):
        rows.append({"name": name, "error": "unreadable PNG"})
        continue
    different = int(left != right)
    rows.append({"name": name, "far": different, "near": different, "tiles": 1, "worst": "0,0"})
print(json.dumps(rows))
"""
SHIM = r"""import json, os, shutil, subprocess, sys
programs = os.environ.get("PARITY_FAKE_PROGRAMS")
if programs:
    fakes = {os.path.normcase(os.path.realpath(p)) for p in json.loads(programs)}

    def resolve(name, search):
        candidates = [name] if os.path.dirname(name) else [os.path.join(d, name) for d in (search or "").split(os.pathsep) if d]
        for candidate in candidates:
            if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
                return candidate if os.path.normcase(os.path.realpath(candidate)) in fakes else None
        return None

    real_which, real_run = shutil.which, subprocess.run

    def which(cmd, *args, **kwargs):
        return resolve(cmd, os.environ.get("PATH")) or real_which(cmd, *args, **kwargs)

    def run(args, *rest, **kwargs):
        if isinstance(args, (list, tuple)) and args:
            program = resolve(os.fspath(args[0]), (kwargs.get("env") or os.environ).get("PATH"))
            if program:
                args = [sys.executable, program, *args[1:]]
        return real_run(args, *rest, **kwargs)

    shutil.which, subprocess.run = which, run
"""


class ReferenceCacheTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = pathlib.Path(temporary.name)
        self.home = self.root / "home"
        self.home.mkdir()
        self.work = self.root / "work"
        self.work.mkdir()
        self.log = self.root / "calls"
        self.shim = self.root / "shim"
        self.shim.mkdir()
        (self.shim / "sitecustomize.py").write_text(SHIM)
        self.app, self.screen, self.cli = self.fixture("app")
        self.desktop = self.root / "desktop"
        self.executable(self.desktop, RENDERER)
        compare = self.work / "compare"
        self.executable(compare, COMPARATOR)
        mtime = CHECK.with_name("compare.swift").stat().st_mtime + 1
        os.utime(compare, (mtime, mtime))

    @staticmethod
    def executable(path, source):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(source)
        path.chmod(0o755)

    def fixture(self, label):
        app = self.root / label
        screen = app / "packages/Demo/Sources/Demo/Loom/demo.loom"
        files = {
            screen: b"old",
            screen.with_name("demo.mock.json"): b"{}",
            screen.with_name("demo.mock.loom"): b"",
            screen.with_name("helper.loom"): b"old",
            screen.with_name("art.svg"): b"old",
            app / "packages/LoomTelegram/Sources/LoomTelegram/Resources/prelude.loom": b"old",
            app / "packages/LoomTelegram/Sources/LoomTelegram/Resources/TelegramLibraries.json": b"{}",
            app / "packages/LoomTelegram/Sources/LoomTelegram/Resources/families/buttons.loom": b"old",
            app / "tools/loom/theme/themes.json": b"{}",
            app / "tools/loom/theme/images/icon.png": b"old",
            app / "Telegram-Mac/en.lproj/Localizable.strings": b"old",
        }
        for path, content in files.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        cli = app / "packages/LoomTelegram/.build/devtools/loomc-telegram"
        self.executable(cli, RENDERER)
        return app, screen, cli

    def run_tool(self, status, *, app=None, cli=None, modes=None, names=("demo",), jobs=1):
        env = dict(os.environ, HOME=str(self.home), XDG_DATA_HOME=str(self.home / "data"), CALL_LOG=str(self.log))
        for key in ("LOOM_LAYOUT_RESOURCES", "LOOM_PRELUDE_PATH", "LOOM_SKIN_SOURCE", "LOOM_SHOT_SYMBOLS", "TG_LOOM_GLASS_BACKEND", "LOOM_GPUI_BUNDLE", "LOOM_GLASS_BUNDLE", "REFERENCE_MODE", "DESKTOP_MODE"):
            env.pop(key, None)
        env["LOOM_LAYOUT_RESOURCES"] = str((app or self.app) / "packages/LoomTelegram/Sources/LoomTelegram/Resources")
        env.pop("PARITY_FAKE_PROGRAMS", None)
        if os.name == "nt":
            fakes = [self.desktop, self.work / "compare", self.cli, *([cli] if isinstance(cli, pathlib.Path) else [])]
            env["PARITY_FAKE_PROGRAMS"] = json.dumps([str(path) for path in fakes])
            env["PYTHONPATH"] = os.pathsep.join(filter(None, [str(self.shim), os.environ.get("PYTHONPATH")]))
        env.update(modes or {})
        args = [sys.executable, "-B", str(CHECK), str(app or self.app), "--cli", str(cli or self.cli), "--desktop",
                str(self.desktop), "--work", str(self.work), "--screens", *names, "--theme", "light", "--jobs", str(jobs)]
        result = subprocess.run(args, env=env, capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, status, result.stdout + result.stderr)
        report = json.loads((self.work / "report.json").read_text())
        self.assertEqual(len(report), len(names), report)
        return report

    def count(self):
        return self.log.read_text().splitlines().count("reference")

    @staticmethod
    def rewrite(path, content):
        stat = path.stat()
        path.write_bytes(content)
        os.utime(path, ns=(stat.st_atime_ns, stat.st_mtime_ns))

    def test_same_size_screen_edit_cannot_false_pass_or_false_fail(self):
        self.run_tool(0)
        self.run_tool(0)
        self.assertEqual(self.count(), 1)
        self.rewrite(self.screen, b"new")
        self.run_tool(1, modes={"DESKTOP_MODE": "old"})
        self.run_tool(0)
        self.assertEqual(self.count(), 2)

    def test_sidecars_import_prelude_theme_strings_assets_and_cli(self):
        self.run_tool(0)
        paths = [
            self.screen.with_name("demo.mock.json"),
            self.screen.with_name("demo.mock.loom"),
            self.screen.with_name("helper.loom"),
            self.screen.with_name("art.svg"),
            self.app / "packages/LoomTelegram/Sources/LoomTelegram/Resources/prelude.loom",
            self.app / "packages/LoomTelegram/Sources/LoomTelegram/Resources/families/buttons.loom",
            self.app / "tools/loom/theme/themes.json",
            self.app / "Telegram-Mac/en.lproj/Localizable.strings",
            self.app / "tools/loom/theme/images/icon.png",
        ]
        for n, path in enumerate(paths, 2):
            with self.subTest(path=path.name):
                self.rewrite(path, b'{"value":1}' if path.suffix == ".json" else b"new")
                self.run_tool(0)
                self.assertEqual(self.count(), n)
        helper = self.screen.with_name("helper.loom")
        helper.unlink()
        self.run_tool(0)
        self.assertEqual(self.count(), len(paths) + 2)
        helper.write_bytes(b"new")
        self.run_tool(0)
        self.assertEqual(self.count(), len(paths) + 2)
        self.cli.write_text(RENDERER + "\n")
        self.run_tool(0)
        self.assertEqual(self.count(), len(paths) + 3)

    def test_same_work_different_checkout_and_symlink_asset(self):
        self.run_tool(0)
        other, _, cli = self.fixture("other")
        icon = other / "tools/loom/theme/images/icon.png"
        target = icon.with_name("alternate.png")
        target.write_bytes(b"new")
        icon.unlink()
        icon.symlink_to(target)
        self.run_tool(0, app=other, cli=cli)
        self.run_tool(0, app=other, cli=cli)
        self.assertEqual(self.count(), 2)
        second = target.with_name("second.png")
        second.write_bytes(b"new")
        icon.unlink()
        icon.symlink_to(second)
        self.run_tool(0, app=other, cli=cli)
        self.assertEqual(self.count(), 3)

    def test_failed_partial_output_is_never_promoted_by_no_output(self):
        self.run_tool(1, modes={"REFERENCE_MODE": "failed-output"})
        rows = self.run_tool(1, modes={"REFERENCE_MODE": "no-output"})
        self.assertIn("reference:", rows[0]["error"])
        self.run_tool(0)
        self.run_tool(1, modes={"DESKTOP_MODE": "failed-output"})
        rows = self.run_tool(1, modes={"DESKTOP_MODE": "no-output"})
        self.assertIn("error", rows[0])
        self.assertFalse((self.work / "shots/demo.light.png").exists())
        self.assertEqual(self.count(), 3)

    def test_render_environment_and_bare_cli_identity(self):
        modes = {"PATH": str(self.cli.parent) + os.pathsep + os.environ["PATH"]}
        self.run_tool(0, cli="loomc-telegram", modes=modes)
        self.run_tool(0, cli="loomc-telegram", modes=modes)
        self.assertEqual(self.count(), 1)
        self.run_tool(0, cli="loomc-telegram", modes=modes | {"LOOM_SHOT_SYMBOLS": "1"})
        self.run_tool(0, cli="loomc-telegram", modes=modes | {"LOOM_SHOT_SYMBOLS": "1"})
        self.assertEqual(self.count(), 2)
        self.run_tool(0, cli="loomc-telegram", modes=modes | {"TG_LOOM_GLASS_BACKEND": "metal"})
        self.assertEqual(self.count(), 3)

    def test_bad_comparator_row_does_not_cache_reference(self):
        rows = self.run_tool(1, modes={"REFERENCE_MODE": "malformed"})
        self.assertEqual(rows[0]["error"], "unreadable PNG")
        self.run_tool(0)
        self.assertEqual(self.count(), 2)
        self.run_tool(0)
        self.assertEqual(self.count(), 2)

    def test_external_prelude_and_parallel_duplicate_names(self):
        rows = self.run_tool(0, names=("demo", "demo"), jobs=2)
        count = self.count()
        self.assertEqual(count, 1)
        self.assertEqual(rows[0], rows[1])
        self.assertEqual(self.log.read_text().splitlines().count("desktop"), 1)
        self.run_tool(0, names=("demo", "demo"), jobs=2)
        self.assertEqual(self.count(), count)
        self.assertEqual(self.log.read_text().splitlines().count("desktop"), 2)
        prelude = self.home / "other.loom"
        prelude.write_bytes(b"old")
        modes = {"LOOM_PRELUDE_PATH": str(prelude)}
        self.run_tool(0, modes=modes)
        self.run_tool(0, modes=modes)
        self.assertEqual(self.count(), count + 1)
        self.rewrite(prelude, b"new")
        self.run_tool(0, modes=modes)
        self.assertEqual(self.count(), count + 2)

    def test_duplicate_failures_keep_both_rows_and_no_bad_reference(self):
        rows = self.run_tool(1, names=("demo", "demo"), jobs=2, modes={"REFERENCE_MODE": "malformed"})
        self.assertEqual([row["error"] for row in rows], ["unreadable PNG", "unreadable PNG"])
        self.assertEqual(self.count(), 1)
        self.assertEqual(list(self.work.glob("reference-*/*.png")), [])
        rows = self.run_tool(0, names=("demo", "demo"), jobs=2)
        self.assertEqual(rows[0], rows[1])
        self.assertEqual(self.count(), 2)

    def test_duplicate_names_do_not_drop_other_screens(self):
        self.screen.with_name("other.loom").write_bytes(b"other")
        rows = self.run_tool(0, names=("demo", "other", "demo"), jobs=3)
        self.assertEqual(sorted(row["name"] for row in rows), ["demo.light", "demo.light", "other.light"])
        self.assertEqual(self.count(), 2)
        self.assertEqual(self.log.read_text().splitlines().count("desktop"), 2)

    def test_an_edit_during_the_run_leaves_no_reference(self):
        self.run_tool(0, modes={"EDIT": str(self.screen)})
        self.assertEqual(list(self.work.glob("reference-*")), [])


if __name__ == "__main__":
    unittest.main()
