import argparse
import json
import os
import pathlib
import selectors
import shutil
import subprocess
import sys
import tempfile
import threading
import time

from check import WAYLAND, pixels
from linux import KEYS, Wayland

HERE = pathlib.Path(__file__).resolve().parent
DESKTOP = HERE.parents[1]
GPUI = DESKTOP.parent / "gpui"
TITLE = "Hosted editor"
SCREEN = (1280, 960)
XVFB_READY_SECONDS = 20
XKEYS = {"enter": "Return", "space": "space", "escape": "Escape", "backspace": "BackSpace", "left": "Left", "right": "Right", "undo": "ctrl+z"}
ENGINES = {
    "pinyin": {"ibus": "libpinyin", "fcitx5": "pinyin", "word": "nihao", "choose": ["space"], "chosen": "你好", "plain": "nihao"},
    "mozc": {"ibus": "mozc-jp", "fcitx5": "mozc", "word": "nihongo", "choose": ["space", "enter"], "chosen": "日本語", "plain": "にほんご"},
    "hangul": {"ibus": "hangul", "fcitx5": "hangul", "word": "gksrmf", "choose": ["space"], "chosen": "한글 ", "plain": "한글"},
}
NEEDED = {
    "build": [("swift", "the Swift 6.2 toolchain from swift.org"), ("cargo", "rustup from rustup.rs"), ("pkg-config", "pkg-config")],
    "x11": [("Xvfb", "xvfb"), ("xdotool", "xdotool"), ("xprop", "x11-utils"), ("import", "imagemagick")],
    "wayland": [("sway", "sway"), ("swaymsg", "sway"), ("grim", "grim")],
    "ibus": [("ibus-daemon", "ibus"), ("gsettings", "libglib2.0-bin")],
    "fcitx5": [("fcitx5", "fcitx5"), ("fcitx5-remote", "fcitx5")],
}
LIBRARIES = {"alsa": "libasound2-dev", "fontconfig": "libfontconfig-dev", "wayland-client": "libwayland-dev", "x11-xcb": "libx11-xcb-dev",
             "xcb-randr": "libxcb-randr0-dev", "xcb-xfixes": "libxcb-xfixes0-dev", "xkbcommon": "libxkbcommon-dev", "xkbcommon-x11": "libxkbcommon-x11-dev"}
ADDONS = {
    ("ibus", "pinyin"): ("/usr/share/ibus/component/libpinyin.xml", "ibus-libpinyin"),
    ("ibus", "mozc"): ("/usr/share/ibus/component/mozc.xml", "ibus-mozc"),
    ("ibus", "hangul"): ("/usr/share/ibus/component/hangul.xml", "ibus-hangul"),
    ("fcitx5", "pinyin"): ("/usr/share/fcitx5/inputmethod/pinyin.conf", "fcitx5-chinese-addons"),
    ("fcitx5", "mozc"): ("/usr/share/fcitx5/inputmethod/mozc.conf", "fcitx5-mozc"),
    ("fcitx5", "hangul"): ("/usr/share/fcitx5/inputmethod/hangul.conf", "fcitx5-hangul"),
}


class Failure(Exception):
    pass


def check(ok, what):
    if not ok:
        raise Failure(what)


def missing(desktops, frameworks, engines, builds):
    found = []
    groups = [*(["build"] if builds else []), *desktops, *frameworks]
    for group in groups:
        found += [f"{program} (install {package})" for program, package in NEEDED[group] if not shutil.which(program)]
    found += [f"{program} (install dbus)" for program in ("dbus-run-session", "dbus-send") if not shutil.which(program)]
    if builds and shutil.which("pkg-config"):
        found += [f"{name} (install {package})" for name, package in LIBRARIES.items()
                  if subprocess.run(["pkg-config", "--exists", name], check=False).returncode]
    for framework in frameworks:
        for engine in engines:
            path, package = ADDONS[framework, engine]
            if not pathlib.Path(path).exists():
                found.append(f"the {engine} engine of {framework} (install {package})")
    if shutil.which("fc-list"):
        for language in ("zh-cn", "ja", "ko"):
            if not subprocess.run(["fc-list", f":lang={language}"], capture_output=True, check=False).stdout.strip():
                found.append(f"a font for {language} (install fonts-noto-cjk)")
    else:
        found.append("fc-list (install fontconfig)")
    if not list(pathlib.Path("/usr/share/vulkan/icd.d").glob("*.json")):
        found.append("a Vulkan driver (install mesa-vulkan-drivers)")
    return found


def build():
    library = pathlib.Path(os.environ.get("LOOM_HOST_LIBRARY") or GPUI / "target/release")
    if "LOOM_HOST_LIBRARY" not in os.environ:
        subprocess.run(["cargo", "rustc", "--release", "--locked", "--lib", "--crate-type", "cdylib", "--features", "capture",
                        "--", "-C", "link-arg=-Wl,-soname,libloom_gpui.so"], cwd=GPUI, check=True)
    env = os.environ | {"LOOM_HOST_LIBRARY": str(library)}
    subprocess.run(["swift", "build", "--product", "HostedEditorInput"], cwd=DESKTOP, env=env, check=True)
    folder = subprocess.run(["swift", "build", "--show-bin-path"], cwd=DESKTOP, env=env, capture_output=True, text=True, check=True)
    return pathlib.Path(folder.stdout.strip()) / "HostedEditorInput"


def waits(ready, what, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if ready():
            return
        time.sleep(0.05)
    raise Failure(f"timed out: {what}")


class Host:
    def __init__(self, program, env, log):
        self.events, self.last, self.log = [], time.monotonic(), log
        with open(log, "wb") as errors:
            self.process = subprocess.Popen([program, "--size", "420x300", "--scale", "1"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                            stderr=errors)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            if line.startswith(b"hosted: "):
                with open(self.log.with_suffix(".events"), "ab") as events:
                    events.write(line[8:])
                self.events.append(json.loads(line[8:]))
                self.last = time.monotonic()

    def settle(self, quiet=0.45):
        end = time.monotonic() + 4
        began = time.monotonic()
        while time.monotonic() < end and time.monotonic() - max(self.last, began) < quiet:
            time.sleep(0.05)
        check(self.process.poll() is None, f"the program exited with {self.process.returncode}, see {self.log}")

    def tell(self, command):
        self.process.stdin.write(f"{command}\n".encode())
        self.process.stdin.flush()
        waits(lambda: any(event["event"] == command for event in self.events), f"the program to {command}")
        self.settle()

    def state(self, editor="first"):
        found = [event for event in self.events if event["editor"] == editor and "selection" in event]
        return found[-1] if found else {"text": "", "selection": [0, 0], "marked": [], "caret": [], "markedRect": [], "styled": []}

    def sent(self):
        return [event["text"] for event in self.events if event["event"] == "send"]

    def stop(self):
        self.process.kill()
        self.process.wait()


class Desktop:
    def __init__(self, framework, out):
        self.framework, self.out = framework, out
        self.folder = pathlib.Path(tempfile.mkdtemp(prefix="loom-ime-"))
        runtime = self.folder / "run"
        runtime.mkdir(mode=0o700)
        hidden = ("DISPLAY", "WAYLAND_DISPLAY", "SWAYSOCK", "IBUS_ADDRESS")
        self.env = {key: value for key, value in os.environ.items() if key not in hidden} | {
            "HOME": str(self.folder), "XDG_CONFIG_HOME": str(self.folder / "config"), "XDG_CACHE_HOME": str(self.folder / "cache"),
            "XDG_DATA_HOME": str(self.folder / "data"), "XDG_RUNTIME_DIR": str(runtime), "LANG": "C.UTF-8", "LC_ALL": "C.UTF-8",
            "GSETTINGS_BACKEND": "keyfile"}
        self.running = []
        self.host = None

    def start(self, name, *command, **options):
        with open(self.out / f"{name}.log", "wb") as log:
            self.running.append(subprocess.Popen(command, env=self.env, stdout=options.pop("stdout", log), stderr=log, **options))

    def run(self, *command):
        done = subprocess.run(command, env=self.env, capture_output=True, text=True, timeout=30, check=False)
        return done.stdout

    def configure(self):
        config = self.folder / "config"
        (config / "mozc").mkdir(parents=True)
        (config / "mozc/ibus_config.textproto").write_text(
            'engines {\n  name : "mozc-jp"\n  longname : "Mozc"\n  layout : "us"\n}\nactive_on_launch: True\n')
        (config / "fcitx5/conf").mkdir(parents=True)
        (config / "fcitx5/conf/xim.conf").write_text("UseOnTheSpot=True\n")
        names = ["keyboard-us", *(engine["fcitx5"] for engine in ENGINES.values())]
        (config / "fcitx5/config").write_text("[Behavior]\nActiveByDefault=True\nShareInputState=All\n")
        (config / "fcitx5/profile").write_text(
            "[Groups/0]\nName=Default\nDefault Layout=us\nDefaultIM=pinyin\n"
            + "".join(f"[Groups/0/Items/{index}]\nName={name}\n" for index, name in enumerate(names)) + "[GroupOrder]\n0=Default\n")

    def ibus_settings(self):
        for schema, key, value in (("org.freedesktop.ibus.engine.hangul", "initial-input-mode", "hangul"),
                                   ("org.freedesktop.ibus.general", "use-system-keyboard-layout", "true")):
            self.run("gsettings", "set", schema, key, value)

    def wait_for_fcitx(self):
        owner = ("dbus-send", "--session", "--print-reply", "--dest=org.freedesktop.DBus", "/", "org.freedesktop.DBus.NameHasOwner",
                 "string:org.fcitx.Fcitx5")
        waits(lambda: "true" in self.run(*owner), "Fcitx 5")

    def engine(self, name):
        wanted = ENGINES[name][self.framework]
        ibus = self.framework == "ibus"

        def switched():
            self.run(*(["ibus", "engine", wanted] if ibus else ["fcitx5-remote", "-s", wanted]))
            return self.run(*(["ibus", "engine"] if ibus else ["fcitx5-remote", "-n"])).strip() == wanted

        waits(switched, f"the {name} engine of {self.framework}")
        if not ibus:
            self.run("fcitx5-remote", "-o")
        time.sleep(0.3)

    def open(self, program, name, engine, extra):
        self.close_host()
        self.program = program
        self.host = Host(program, self.env | extra | self.host_env(), self.out / f"{name}.log")
        waits(lambda: any(event["event"] == "ready" for event in self.host.events) or self.host.process.poll() is not None, "the program")
        check(self.host.process.poll() is None, f"the program did not start, see {self.host.log}")
        self.focus()
        self.host.settle(0.8)
        self.engine(engine)
        return self.host

    def host_env(self):
        return {}

    def leave(self):
        other = subprocess.Popen([self.program, "--size", "300x200"], env=self.env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            self.visit(other)
            self.host.settle(0.8)
        finally:
            other.kill()
            other.wait()
        self.come_back()
        self.host.settle(0.8)

    def close_host(self):
        if self.host:
            self.host.stop()
            self.host = None

    def click(self, x, y):
        self.press_at(x, y)
        self.host.settle(1.2)

    def type(self, letters):
        for letter in letters:
            self.press(letter)
            time.sleep(0.08)
        self.host.settle()

    def key(self, *names):
        for name in names:
            self.press(name)
            self.host.settle()

    def stop(self):
        self.close_host()
        for process in reversed(self.running):
            process.terminate()
        for process in self.running:
            try:
                process.wait(3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(3)
        shutil.rmtree(self.folder, ignore_errors=True)


def read_xvfb_display(number, seconds):
    end = time.monotonic() + seconds
    line = b""
    with selectors.DefaultSelector() as selector:
        selector.register(number, selectors.EVENT_READ)
        while time.monotonic() < end:
            if not selector.select(max(0, end - time.monotonic())):
                break
            part = os.read(number, 16 - len(line))
            check(part, "Xvfb did not start")
            line += part
            if b"\n" in line:
                display, rest = line.split(b"\n", 1)
                check(display.isdigit() and int(display) < 65536 - 6000 and not rest, "invalid Xvfb display number")
                return display.decode("ascii")
            check(len(line) < 16 and line.isdigit(), "invalid Xvfb display number")
    raise Failure("timed out: Xvfb display number")


class X11(Desktop):
    name = "x11"

    def begin(self):
        self.configure()
        number, write = os.pipe()
        try:
            try:
                self.start("xvfb", "Xvfb", "-displayfd", str(write), "-screen", "0", "1024x768x24", "-nolisten", "tcp", pass_fds=(write,))
            finally:
                os.close(write)
            display = read_xvfb_display(number, XVFB_READY_SECONDS)
        finally:
            os.close(number)
        self.env["DISPLAY"] = f":{display}"
        self.env["XMODIFIERS"] = "@im=ibus" if self.framework == "ibus" else "@im=fcitx"
        if self.framework == "ibus":
            self.ibus_settings()
            self.start("ibus", "ibus-daemon", "--xim", "--replace")
            waits(lambda: "ibus" in self.run("xprop", "-root", "XIM_SERVERS") and self.run("ibus", "list-engine"), "the XIM server of IBus")
        else:
            self.start("fcitx5", "fcitx5", "--disable=wayland,waylandim")
            self.wait_for_fcitx()
        time.sleep(1)

    def focus(self):
        waits(lambda: self.window(), "the window")
        self.wid = self.window()
        self.run("xdotool", "windowmove", "--sync", self.wid, "100", "100")
        self.run("xdotool", "windowfocus", "--sync", self.wid)

    def window(self):
        found = self.run("xdotool", "search", "--onlyvisible", "--name", f"^{TITLE}$").split()
        return found[0] if found else ""

    def press(self, name):
        self.run("xdotool", "key", XKEYS.get(name, name))

    def press_at(self, x, y):
        self.run("xdotool", "mousemove", "--window", self.wid, str(x), str(y))
        time.sleep(0.1)
        self.run("xdotool", "click", "1")

    def shot(self, path):
        self.run("import", "-window", self.wid, "-depth", "8", f"png24:{path}")

    def geometry(self, window):
        found = {}
        for line in self.run("xdotool", "getwindowgeometry", "--shell", window).splitlines():
            key, _, value = line.partition("=")
            found[key] = int(value)
        return found.get("X", 0), found.get("Y", 0), found.get("WIDTH", 0), found.get("HEIGHT", 0)

    def visit(self, other):
        def found():
            return self.run("xdotool", "search", "--onlyvisible", "--pid", str(other.pid)).split()

        waits(found, "the other window")
        self.run("xdotool", "windowfocus", "--sync", found()[0])

    def come_back(self):
        self.run("xdotool", "windowfocus", "--sync", self.wid)

    def candidates(self):
        x, y, *_ = self.geometry(self.wid)
        kind = ("ibus-ui" if self.framework == "ibus" else "fcitx") + "|mozc_renderer"
        for window in self.run("xdotool", "search", "--onlyvisible", "--class", kind).split():
            left, top, width, height = self.geometry(window)
            if width > 40 and height > 16:
                return left - x, top - y, width, height
        return None


class Sway(Desktop):
    name = "wayland"

    def begin(self):
        self.configure()
        (self.folder / "sway").write_text(f"output HEADLESS-1 resolution {SCREEN[0]}x{SCREEN[1]} scale 1\ndefault_border none\n"
                                          'for_window [title=".*"] floating enable, move position 0 0\n')
        self.env |= {"WLR_BACKENDS": "headless", "WLR_RENDERER": "pixman", "WLR_LIBINPUT_NO_DEVICES": "1"}
        runtime = pathlib.Path(self.env["XDG_RUNTIME_DIR"])
        self.start("sway", "sway", "--unsupported-gpu", "-c", str(self.folder / "sway"))
        waits(lambda: list(runtime.glob("sway-ipc.*")) and (runtime / "wayland-1").exists(), "sway")
        self.env |= {"WAYLAND_DISPLAY": "wayland-1", "SWAYSOCK": str(next(runtime.glob("sway-ipc.*")))}
        self.screen = Wayland(str(runtime / "wayland-1"))
        self.start("fcitx5", "fcitx5", "--disable=xcb,xim,kimpanel")
        self.wait_for_fcitx()
        time.sleep(1)

    def host_env(self):
        return {"WAYLAND_DEBUG": "client"}

    def focus(self):
        waits(lambda: TITLE in self.run("swaymsg", "-t", "get_tree"), "the window")

    def press(self, name):
        if name == "undo":
            self.screen.press("z", control=True)
        else:
            self.screen.press(KEYS.get(name, name))

    def press_at(self, x, y):
        self.screen.click(x, y, *SCREEN)

    def shot(self, path):
        self.run("grim", "-g", "0,0 420x300", str(path))

    def visit(self, other):
        waits(lambda: self.run("swaymsg", "-t", "get_tree").count(f'"{TITLE}"') == 2, "the other window")

    def come_back(self):
        self.run("swaymsg", f'[pid={self.host.process.pid}] focus')

    def candidates(self):
        found = [match for match in map(WAYLAND.search, self.host.log.read_text(errors="replace").splitlines()) if match]
        return tuple(int(value) for value in found[-1].groups()) if found else None


def marked_text(state):
    if not state["marked"]:
        return ""
    units = state["text"].encode("utf-16-le")
    start, length = state["marked"]
    return units[start * 2:(start + length) * 2].decode("utf-16-le")


def underlined(desktop, state, path):
    desktop.shot(path)
    rows, step = pixels(path)
    x, y, width, height = state["markedRect"]
    paper = rows[y + 1][(x + width + 30) * step:(x + width + 30) * step + 3]
    best = 0
    for row in range(y + height - 6, min(len(rows), y + height + 2)):
        inked = sum(1 for column in range(x, x + width) if sum(abs(rows[row][column * step + c] - paper[c]) for c in range(3)) > 40)
        best = max(best, inked / max(1, width))
    return best > 0.97


def near(rect, state, what):
    left, top = rect[0], rect[1]
    x, y, _, height = state["caret"]
    begins = state["markedRect"][0] if state["markedRect"] else x
    check(begins - 60 <= left <= x + 24 and -height - 4 <= top - (y + height) <= 32,
          f"{what} at {left},{top} for text from {begins} to a caret at {x},{y} of height {height}")


def compose(desktop, host, engine):
    desktop.type(ENGINES[engine]["word"])
    state = host.state()
    check(state["marked"], f"nothing is marked in {state['text']!r}")
    check(marked_text(state), "the marked text is empty")
    check(not host.sent(), f"sent {host.sent()}")
    if engine == "hangul":
        check((state["text"], marked_text(state)) == ("한글", "글"), f"text {state['text']!r}, marked {marked_text(state)!r}")
    else:
        check(marked_text(state) == state["text"], f"text {state['text']!r}, marked {marked_text(state)!r}")


def underline(desktop, host, engine):
    desktop.type(ENGINES[engine]["word"])
    state = host.state()
    check(state["markedRect"], "nothing is marked")
    check(underlined(desktop, state, desktop.out / f"underline-{desktop.name}-{desktop.framework}-{engine}.png"), "no line under the marked text")


def candidates(desktop, host, engine):
    desktop.type(ENGINES[engine]["word"])
    if engine == "mozc":
        desktop.key("space", "space")
    state = host.state()
    time.sleep(0.4)
    found = desktop.candidates()
    check(found, "no candidate window" if desktop.name == "x11" else "no cursor rectangle")
    near(found, state, "the candidate window" if desktop.name == "x11" else "the cursor rectangle")


def choose(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    state = host.state()
    check((state["text"], state["marked"]) == (spec["chosen"], []), f"text {state['text']!r}, marked {state['marked']}")
    check(not host.sent(), f"sent {host.sent()}")
    length = len(spec["chosen"].encode("utf-16-le")) // 2
    check(state["selection"] == [length, 0], f"selection {state['selection']}")


def enter(desktop, host, engine):
    plain = ENGINES[engine]["plain"]
    desktop.type(ENGINES[engine]["word"])
    desktop.key("enter")
    state = host.state()
    check((state["text"], state["marked"]) == (plain, []), f"text {state['text']!r}, marked {state['marked']}")
    if engine != "hangul":
        check(not host.sent(), f"the Enter that chooses sent {host.sent()}")
        desktop.key("enter")
    check(host.sent() == [plain], f"sent {host.sent()}")


def backspace(desktop, host, engine):
    desktop.type("gks" if engine == "hangul" else ENGINES[engine]["word"])
    before = host.state()
    desktop.key("backspace")
    state = host.state()
    check(state["text"].startswith("ab "), f"text before the composition changed: {state['text']!r}")
    if engine == "hangul":
        check(state["text"] == "ab 하" and marked_text(state) == "하", f"text {state['text']!r}, marked {marked_text(state)!r}")
    else:
        after, was = marked_text(state), marked_text(before)
        check(after and after != was and len(after) <= len(was), f"marked {was!r} became {after!r}")


def arrows(desktop, host, engine):
    desktop.type(ENGINES[engine]["word"])
    before = host.state()
    desktop.key("left")
    state = host.state()
    if engine == "hangul":
        check((state["text"], state["marked"]) == (before["text"], []), f"text {state['text']!r}, marked {state['marked']}")
        check(state["selection"] == [before["selection"][0] - 1, 0], f"selection {state['selection']} after {before['selection']}")
    else:
        check(state["marked"], f"the composition ended, text {state['text']!r}")
        check(state["text"].startswith("ab "), f"text before the composition changed: {state['text']!r}")
        start, length = state["marked"]
        check(start <= state["selection"][0] <= start + length, f"selection {state['selection']} left the marked text {state['marked']}")
    desktop.key("right")
    check(host.state()["text"].startswith("ab "), f"text {host.state()['text']!r}")


def escape(desktop, host, engine):
    desktop.type(ENGINES[engine]["word"])
    for _ in range(3):
        if host.state()["marked"]:
            desktop.key("escape")
    state = host.state()
    check(not state["marked"], f"still marked {marked_text(state)!r}")
    expected = "ab 한글" if engine == "hangul" else "ab "
    check(state["text"] == expected, f"text {state['text']!r}, expected {expected!r}")
    check(not host.sent(), f"sent {host.sent()}")


def click(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    composed = host.state()["text"]
    desktop.click(21, 32)
    state = host.state()
    check((state["text"], state["marked"], state["selection"]) == (composed, [], [0, 0]),
          f"text {state['text']!r} (was {composed!r}), marked {state['marked']}, selection {state['selection']}")
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    state = host.state()
    check(state["text"] == spec["chosen"] + composed and not state["marked"], f"text {state['text']!r}, expected {spec['chosen'] + composed!r}")


def focus(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    composed = host.state()["text"]
    desktop.click(60, 172)
    state = host.state()
    check((state["text"], state["marked"]) == (composed, []), f"the field that was left has {state['text']!r}, marked {state['marked']}")
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    second, first = host.state("second"), host.state()
    check((second["text"], second["marked"]) == (spec["chosen"], []), f"the second field has {second['text']!r}, marked {second['marked']}")
    check(first["text"] == composed, f"the first field became {first['text']!r}")


def selection(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    state = host.state()
    check(state["text"] == "a" + spec["chosen"] and not state["marked"], f"text {state['text']!r}")
    desktop.key("undo")
    host.settle(1.5)
    for _ in range(2 if engine == "hangul" else 0):
        if host.state()["text"] != "abc":
            desktop.key("undo")
            host.settle(1.5)
    state = host.state()
    check((state["text"], state["selection"]) == ("abc", [1, 2]), f"after undo: text {state['text']!r}, selection {state['selection']}")


def attachments(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.key("left", "left", "left", "left")
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    state = host.state()
    chosen = spec["chosen"]
    size = len(chosen.encode("utf-16-le")) // 2
    check((state["text"], state["marked"]) == ("a￼" + chosen + "@Ann", []), f"text {state['text']!r}, marked {state['marked']}")
    check(["attachment", 1, 1] in state["styled"] and ["mention", 2 + size, 4] in state["styled"], f"styles {state['styled']}")
    desktop.key("backspace")
    state = host.state()
    check(state["text"] == "a￼" + chosen[:-1] + "@Ann" and ["attachment", 1, 1] in state["styled"], f"after Backspace {state['text']!r}, {state['styled']}")


def replaced(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    host.tell("replace")
    state = host.state()
    check((state["text"], state["marked"]) == ("draft", []), f"after the program set the text: {state['text']!r}, marked {state['marked']}")
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    state = host.state()
    check((state["text"], state["marked"]) == ("draft" + spec["chosen"], []), f"text {state['text']!r}, expected {'draft' + spec['chosen']!r}")


def moved(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    composed = host.state()["text"]
    host.tell("focus")
    state = host.state()
    check((state["text"], state["marked"]) == (composed, []), f"the field that was left has {state['text']!r}, marked {state['marked']}")
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    second, first = host.state("second"), host.state()
    check((second["text"], second["marked"]) == (spec["chosen"], []), f"the second field has {second['text']!r}, marked {second['marked']}")
    check(first["text"] == composed, f"the first field became {first['text']!r}")


def window(desktop, host, engine):
    spec = ENGINES[engine]
    desktop.type(spec["word"])
    composed = host.state()["text"]
    desktop.leave()
    desktop.type(spec["word"])
    desktop.key(*spec["choose"])
    state = host.state()
    expected = composed + spec["chosen"]
    check((state["text"], state["marked"]) == (expected, []), f"text {state['text']!r}, expected {expected!r}, marked {state['marked']}")


def left(desktop, host, engine):
    host.tell("leave")
    choose(desktop, host, engine)


def space(desktop, host, engine):
    host.tell("leave")
    desktop.key("space")
    state = host.state()
    check((state["text"], state["marked"]) == ("", []), f"Space without a focused field typed {state['text']!r}, marked {state['marked']}")
    choose(desktop, host, engine)


def wrapped(desktop, host, engine):
    desktop.type(ENGINES[engine]["word"])
    if engine == "mozc":
        desktop.key("space", "space")
    state = host.state()
    check(state["caret"][1] > 40, f"the caret is not below the first line: {state['caret']}")
    time.sleep(0.4)
    found = desktop.candidates()
    check(found, "no candidate window" if desktop.name == "x11" else "no cursor rectangle")
    near(found, state, "the candidate window" if desktop.name == "x11" else "the cursor rectangle")


GPUI_DEFECTS = {("x11", "ibus", engine, case) for engine in ("mozc", "hangul") for case in ("set-by-program", "focus-by-program")} | {
    ("x11", framework, engine, "other-window") for framework, engine in
    (("ibus", "pinyin"), ("fcitx5", "pinyin"), ("fcitx5", "mozc"), ("fcitx5", "hangul"))} | {("wayland", "fcitx5", engine, "other-window") for engine in ENGINES}


CASES = {
    "compose": (compose, {}),
    "underline": (underline, {}),
    "candidates": (candidates, {}),
    "choose": (choose, {}),
    "enter": (enter, {}),
    "backspace": (backspace, {"HOSTED_TEXT": "ab "}),
    "arrows": (arrows, {"HOSTED_TEXT": "ab "}),
    "escape": (escape, {"HOSTED_TEXT": "ab "}),
    "click": (click, {}),
    "focus": (focus, {}),
    "selection-undo": (selection, {"HOSTED_TEXT": "abc", "HOSTED_SELECTION": "1,2"}),
    "attachments": (attachments, {"HOSTED_TEXT": "attachments"}),
    "third-line": (wrapped, {"HOSTED_TEXT": "one\ntwo\n"}),
    "set-by-program": (replaced, {}),
    "focus-by-program": (moved, {}),
    "other-window": (window, {}),
    "left-field": (left, {}),
    "left-field-space": (space, {}),
}


def main():
    parser = argparse.ArgumentParser(description="Types with real input methods into hosted LoomUI editors.")
    parser.add_argument("--desktop", choices=["x11", "wayland"], action="append", help="default: both")
    parser.add_argument("--im", choices=["ibus", "fcitx5"], action="append", help="default: both; IBus is not run under sway")
    parser.add_argument("--engine", choices=list(ENGINES), action="append", help="default: all")
    parser.add_argument("--case", choices=list(CASES), action="append", help="default: all")
    parser.add_argument("--program", type=pathlib.Path, help="a built HostedEditorInput; without it the script builds one")
    parser.add_argument("--out", type=pathlib.Path, help="folder for logs and screenshots")
    options = parser.parse_args()
    desktops, frameworks = options.desktop or ["x11", "wayland"], options.im or ["ibus", "fcitx5"]
    engines, cases = options.engine or list(ENGINES), options.case or list(CASES)
    lacking = missing(desktops, frameworks, engines, not options.program)
    if lacking:
        for item in lacking:
            print(f"MISSING {item}")
        sys.exit(2)
    program = options.program.resolve() if options.program else build()
    out = (options.out or pathlib.Path(tempfile.mkdtemp(prefix="loom-ime-out-"))).resolve()
    out.mkdir(parents=True, exist_ok=True)
    if "LOOM_IME_BUS" not in os.environ:
        arguments = [sys.executable, str(pathlib.Path(__file__).resolve()), *sys.argv[1:]]
        arguments += ["--program", str(program), "--out", str(out)]
        os.execvpe("dbus-run-session", ["dbus-run-session", "--", *arguments], os.environ | {"LOOM_IME_BUS": "1"})
    passed = failed = known = 0
    for kind in (X11, Sway):
        for framework in frameworks:
            if kind.name not in desktops or (kind is Sway and framework == "ibus"):
                continue
            logs = out / f"{kind.name}-{framework}"
            logs.mkdir(exist_ok=True)
            desktop = kind(framework, logs)
            try:
                desktop.begin()
                for engine in engines:
                    for case in cases:
                        if case in ("candidates", "third-line") and engine == "hangul" and kind is X11:
                            continue
                        run, extra = CASES[case]
                        label = f"{kind.name} {framework} {engine} {case}"
                        try:
                            host = desktop.open(program, f"{engine}-{case}", engine, extra)
                            run(desktop, host, engine)
                            passed += 1
                            print(f"PASS {label}", flush=True)
                        except (Failure, subprocess.TimeoutExpired, OSError, KeyError, IndexError) as problem:
                            gpui = (kind.name, framework, engine, case) in GPUI_DEFECTS
                            failed += not gpui
                            known += gpui
                            print(f"{'KNOWN' if gpui else 'FAIL'} {label}: {problem}", flush=True)
            except Failure as problem:
                failed += 1
                print(f"FAIL {kind.name} {framework}: {problem}", flush=True)
            finally:
                desktop.stop()
    print(f"{passed} passed, {failed} failed, {known} known to fail in GPUI; logs and screenshots in {out}")
    sys.exit(1 if failed or not passed else 0)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
