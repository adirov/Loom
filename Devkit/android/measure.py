import argparse
import bisect
import math
import os
import plistlib
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

PACKAGE = "org.telegram.loom.preview"
ACTIVITY = f"{PACKAGE}/org.telegram.loom.android.LoomHostActivity"
ARGUMENTS = "debug.telegram.arguments"
SAMPLE = "--sample"
SAMPLE_FOLDER = "files/sample"
SAMPLE_READY = "switched to the offline account"
LONG_LISTS = "TG_OFFLINE_SEED_CHATS=200"
NOTHING_TURNS = "TG_OFFLINE_SEED_ONLINE=1"
CHATS_SHOWN = "mark chatList.chats"
AWAKE = "stay_on_while_plugged_in"
RUNS = 3
SWIPES = 3
SWIPE_MS = 120
SWIPE_FROM, SWIPE_TO = 0.75, 0.3
LONG_CHAT_DP = 438
GLIDE = 1.5
READ_EVERY = 0.4
STANDS_AFTER_MS = 100
SHORTEST_GLIDE_MS = 500
LONGEST_START = 30
CHATS_FOLLOW = 3
REST = 60
SHORT_REST = 5
WATCHED_AT_REST = 10
KEPT_FRAMES = 120
NOT_COUNTED, NOT_MEASURED = "not counted", "not measured"
STILL = 10
COOL, HOT = 38.0, 41.0
LONGEST_REST = 1800
PAUSE = 60
ATTEMPTS = 6
CLUSTERS = "/sys/devices/system/cpu/cpufreq/policy*"
TRIES = 5
NEVER = 2**63 - 1
TICKS = 100

TRACE_LINE = re.compile(r"^\s*(.+)-(\d+)\s+\(\s*([\d-]+)\)\s+\[\d+\]\s+\S+\s+([\d.]+): (\w+): (.*)$")
CLOCKS = re.compile(r"([\d.]+): tracing_mark_write: trace_event_clock_sync: parent_ts=([\d.]+)")
SWITCH = re.compile(r"prev_pid=(\d+) prev_prio=\d+ prev_state=(\S+) ==> next_comm=.* next_pid=(\d+) ")


class Refused(Exception):
    pass


def only(pattern, text, what):
    found = re.search(pattern, text, re.M)
    if not found:
        raise Refused(f"{what} can't be read on this phone")
    return found[1]


class Spoiled(Refused):
    pass


def heat_in(told):
    skins = re.findall(r"Temperature\{mValue=([\d.]+), mType=3,", told.rpartition("Current temperatures from HAL:")[2])
    clocks = [line.split() for line in re.findall(r"^clock(.*)$", told, re.M)]
    are_read = clocks and all(len(pair) == 2 and pair[0].isdigit() and pair[1].isdigit() for pair in clocks)
    return (
        int(only(r"Thermal Status: (\d+)", told, "the heat of the phone")),
        int(only(r"^\s*temperature: (\d+)\s*$", told, "the heat of the battery")) / 10,
        max(map(float, skins)) if skins else None,
        min(int(limit) / int(full) for limit, full in clocks) if are_read else None,
    )


def slowness(heat, warmest):
    status, battery, _, clock = heat
    if clock is not None and clock < 1:
        return f"a clock limit is at {clock:.0%} of the full clock"
    if status:
        return f"thermal status {status}"
    return f"battery {battery:.1f} °C" if battery > warmest else None


def warmth_of(felt):
    _, batteries, skins, clocks = zip(*felt)
    skin = "not measured" if None in skins else f"{min(skins):.1f} to {max(skins):.1f} °C"
    clock = "not measured" if None in clocks else "full"
    return f"clock limits {clock}, thermal status 0, skin {skin}, battery {min(batteries):.1f} to {max(batteries):.1f} °C, {len(felt)} readings"


def percentile(values, share):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(len(ordered) * share) - 1)]


def presents(dump):
    lines = dump.split("\n")
    if not lines or not lines[0].strip().isdigit():
        return 0, []
    rows = [tuple(map(int, line.split())) for line in lines[1:] if len(line.split()) == 3]
    return int(lines[0]) / 1e6, [row for row in rows if all(0 < value < NEVER for value in row)]


def joined(known, rows):
    new = {row[1] for row in rows}
    if new and not known & new and (known or len(new) >= KEPT_FRAMES):
        raise Spoiled("the phone answered so late that frames were lost")
    return known | new


def glide_of(shown, pieces, start):
    first = bisect.bisect_left(shown, start)
    watched = shown[max(0, first - 1):bisect.bisect_left(shown, start + GLIDE * 1000)]
    glide = moving(watched, pieces)
    return glide if len(glide) > 1 else moving(watched[1:], pieces)


def pace(shown, period):
    gaps = [after - before for before, after in zip(shown, shown[1:])]
    return gaps, sum(max(0, round(gap / period) - 1) for gap in gaps)


def drawn_per_second(before, after, span):
    new = sorted({row[1] for row in after} - {row[1] for row in before})
    if len(new) < KEPT_FRAMES:
        return len(new) / span
    return (len(new) - 1) / (new[-1] - new[0]) * 1e9


def slices(trace, pid):
    open_slices, closed, running, switched = {}, [], {}, {}
    for line in trace.splitlines():
        found = TRACE_LINE.match(line)
        if not found:
            continue
        _, thread, _, moment, event, text = found.groups()
        thread, moment = int(thread), float(moment) * 1000
        if event == "sched_switch" and (change := SWITCH.search(text)):
            before, state, after = int(change[1]), change[2], int(change[3])
            if before in switched:
                running.setdefault(before, []).append((switched.pop(before), moment, state))
            switched[after] = moment
        elif event in ("tracing_mark_write", "print"):
            parts = text.split("|", 2)
            if parts[0] == "B" and len(parts) == 3 and parts[1] == str(pid):
                open_slices.setdefault(thread, []).append((parts[2].strip(), moment))
            elif parts[0] == "E" and open_slices.get(thread):
                name, began = open_slices[thread].pop()
                closed.append((name, thread, began, moment))
    return closed, running


def overlap(pieces, start, end):
    first = max(0, bisect.bisect_right(pieces, (start,)) - 1)
    total = 0
    for began, ended, _ in pieces[first:]:
        if began >= end:
            break
        total += max(0, min(end, ended) - max(start, began))
    return total


def moving(shown, pieces):
    kept = shown[:1]
    for before, after in zip(shown, shown[1:]):
        if after - before > STANDS_AFTER_MS and overlap(pieces, before, after) < (after - before) / 2:
            break
        kept.append(after)
    return kept


def shares(closed, running, spans):
    frames = [piece for piece in closed if piece[0] == "Loom frame"]
    draws = [piece for piece in closed if piece[0] == "Loom draw"]
    work, waits = [], []
    for _, thread, start, end in frames:
        inside = [draw for draw in draws if draw[1] == thread and start <= draw[2] and draw[3] <= end]
        if not inside or not any(first <= start < last for first, last in spans):
            continue
        pieces = running.get(thread, [])
        work.append(overlap(pieces, start, end))
        waits.append(sum(end - start - overlap(pieces, start, end) for _, _, start, end in inside))
    return work, waits


class Phone:
    def __init__(self):
        name = "adb.exe" if os.name == "nt" else "adb"
        kit = [Path(os.environ[key]) / "platform-tools" / name for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT") if os.environ.get(key)]
        self.program = next((str(path) for path in kit if path.is_file()), None) or shutil.which("adb")
        if self.program is None:
            raise Refused("adb was not found: set ANDROID_HOME or put adb on PATH")
        listed = re.findall(r"^(\S+)\s+device$", self.run("devices"), re.M)
        self.serial = os.environ.get("ANDROID_SERIAL") or (listed[0] if len(listed) == 1 else None)
        if self.serial not in listed:
            raise Refused(f"{len(listed)} devices are ready: connect one phone, allow USB debugging, or name it in ANDROID_SERIAL")

    def run(self, *arguments, text=True):
        for _ in range(TRIES):
            done = subprocess.run([self.program, *arguments], capture_output=True)
            if b"cannot connect to daemon" not in done.stderr:
                break
            time.sleep(1)
        if done.returncode:
            raise Refused(f"adb {arguments[-1][:80]}: {(done.stderr or done.stdout).decode(errors='replace').strip()}")
        return done.stdout.decode("utf-8", "replace").replace("\r\n", "\n") if text else done.stdout

    def adb(self, *arguments, text=True):
        return self.run("-s", self.serial, *arguments, text=text)

    def shell(self, command):
        return self.adb("shell", command).strip()

    def setting(self, space, name):
        return self.shell(f"settings get {space} {name}")

    def put_setting(self, space, name, value):
        self.shell(f"settings delete {space} {name}" if value == "null" else f"settings put {space} {name} {value}")

    def hand_over(self, *words):
        value = " ".join(words)
        self.shell(f"setprop {ARGUMENTS} {shlex.quote(value)}")
        if (kept := self.shell(f"getprop {ARGUMENTS}")) != value:
            raise Refused(f"{ARGUMENTS} is {kept!r} instead of {value!r}")

    def pid(self):
        found = self.shell(f"pidof {PACKAGE} || true").split()
        return int(found[0]) if found else None

    def layer(self):
        listed = [line.strip() for line in self.shell("dumpsys SurfaceFlinger --list").splitlines() if f"SurfaceView[{PACKAGE}" in line and "(BLAST)" in line]
        named = [re.sub(r"^RequestedLayerState\{(.*?) parentId.*$", r"\1", line) for line in listed]
        return named[-1] if named else None

    def presents(self, layer):
        return presents(self.adb("shell", f"dumpsys SurfaceFlinger --latency {shlex.quote(layer)}"))

    def screen(self):
        return tuple(map(int, only(r"size: (\d+x\d+)\s*\Z", self.shell("wm size"), "the size of the screen").split("x")))

    def touch(self, *gestures):
        done = "; ".join(f"input {gesture}" for gesture in gestures)
        answer = self.shell(f'case "$(dumpsys window | grep mCurrentFocus)" in *" {PACKAGE}/"*) {done}; cat /proc/uptime;; *) echo covered;; esac')
        if answer == "covered":
            raise Refused("another window is in front of the app: answer it on the phone, then start again")
        return float(answer.split()[0])

    def swipe(self, start, end, times=1):
        width, height = self.screen()
        return self.touch(*[f"swipe {width // 2} {int(height * start)} {width // 2} {int(height * end)} {SWIPE_MS}"] * times)

    def open_long_chat(self):
        dots = int(only(r"density: (\d+)\s*\Z", self.shell("wm density"), "the density of the screen"))
        self.touch(f"tap {LONG_CHAT_DP * dots // 320} {LONG_CHAT_DP * dots // 160}")
        time.sleep(2)
        if "mInputShown=true" not in self.shell("dumpsys input_method"):
            raise Spoiled("the long chat did not open: no keyboard came up")

    def logs(self, since, choice):
        return self.shell(f"logcat -d -v monotonic -v usec -T {since} {choice}")

    def now(self):
        return re.match(r"\d+\.\d{3}", self.shell("date +%s.%N"))[0]

    def processor(self, pid):
        fields = self.shell(f"cat /proc/{pid}/stat").rpartition(")")[2].split()
        total = [int(value) for value in self.shell("head -1 /proc/stat").split()[1:9]]
        return int(fields[11]) + int(fields[12]), sum(total) - total[3] - total[4]

    def gpu(self, pid):
        user = self.shell(f"stat -c %u /proc/{pid}")
        return [int(line.split()[2]) / 1e6 for line in self.shell("dumpsys gpu --gpuwork").splitlines() if line.split()[1:2] == [user]]

    def heat(self):
        return heat_in(self.shell(f"dumpsys thermalservice; dumpsys battery; for each in {CLUSTERS}; do echo clock $(cat $each/scaling_max_freq $each/cpuinfo_max_freq 2>/dev/null); done"))

    def memory(self, pid):
        report = self.shell(f"dumpsys meminfo {pid}")
        return [int(only(rf"^\s*{name}:\s+(\d+)", report, "the memory of the app")) / 1024 for name in ("TOTAL PSS", "Graphics")]


def begin(phone):
    since = phone.now()
    launch = phone.shell(f"am start -W -n {ACTIVITY}")
    if "Status: ok" not in launch:
        raise Refused(launch)
    pid = phone.pid()
    if pid is None:
        raise Refused("the app ended right after its start")
    return since, pid


def fresh_account(phone):
    phone.shell(f"am force-stop {PACKAGE}")
    phone.shell(f"run-as {PACKAGE} rm -rf {SAMPLE_FOLDER}")
    phone.hand_over(SAMPLE, LONG_LISTS, NOTHING_TURNS)
    since, pid = begin(phone)
    deadline = time.monotonic() + LONGEST_START
    while SAMPLE_READY not in phone.logs(since, f"--pid={pid}"):
        if time.monotonic() > deadline:
            raise Refused("the made-up account did not appear: build the app with -DSAMPLE_ACCOUNT")
        time.sleep(0.5)
    time.sleep(3)
    return pid, phone.layer()


def cold_start(phone):
    phone.shell(f"am force-stop {PACKAGE}")
    phone.hand_over(SAMPLE)
    time.sleep(3)
    since, pid = begin(phone)
    layer, shown, deadline = None, {}, time.monotonic() + LONGEST_START
    while time.monotonic() < deadline:
        layer = layer or phone.layer()
        fresh = phone.presents(layer)[1] if layer else []
        if fresh and not shown:
            deadline = time.monotonic() + CHATS_FOLLOW
        joined(shown.keys(), fresh)
        shown |= {row[1]: row for row in fresh}
        time.sleep(READ_EVERY)
    if not shown:
        raise Refused(f"the app showed nothing within {LONGEST_START} s")
    log = phone.logs(since, "-b system -s ActivityTaskManager:I")
    began = float(only(rf"^\s*([\d.]+)\s.*START u\d+ .*{PACKAGE}", log, "the moment of the start")) * 1000
    marked = re.search(rf"^\s*([\d.]+)\s.*{CHATS_SHOWN}", phone.logs(since, f"--pid={pid}"), re.M)
    after = [row[1] for row in shown.values() if marked and row[0] / 1e6 >= float(marked[1]) * 1000]
    return pid, layer, min(shown) / 1e6 - began, min(after) / 1e6 - began if after else None


def flings(phone, pid, layer, downwards, feel):
    way = (SWIPE_FROM, SWIPE_TO) if downwards else (SWIPE_TO, SWIPE_FROM)
    lifted, periods, rows, spent, drawn = [], [], set(), [], 0
    phone.shell(f"atrace --async_start -b 65536 -a {PACKAGE} gfx sched")
    try:
        for _ in range(SWIPES):
            busy, seen = phone.gpu(pid), {row[1] for row in phone.presents(layer)[1]}
            lifted.append(phone.swipe(*way))
            until, known, is_over = time.monotonic() + GLIDE, seen, False
            while not is_over:
                is_over = time.monotonic() >= until
                period, newest = phone.presents(layer)
                periods.append(period)
                known = joined(known, newest)
                time.sleep(0 if is_over else READ_EVERY)
            mine = known - seen
            spent += [after - before for before, after in zip(busy, phone.gpu(pid))]
            drawn += len(mine)
            rows |= mine
            feel()
    finally:
        trace = phone.adb("shell", "atrace --async_stop")
    if phone.pid() != pid:
        raise Spoiled("the app ended while it was measured")
    clocks = CLOCKS.search(trace)
    if not clocks or not drawn or not min(periods):
        raise Refused("the system trace or the frames of the app can't be read on this phone")
    asleep = (float(clocks[1]) - float(clocks[2])) * 1000
    closed, running = slices(trace, pid)
    threads = [thread for name, thread, _, _ in closed if name == "Loom frame"]
    pieces = running.get(threads[0], []) if threads else []
    shown = [moment / 1e6 + asleep for moment in sorted(rows)]
    period, gaps, late, frames, spans = min(periods), [], 0, 0, []
    for up in lifted:
        start = up * 1000
        glide = glide_of(shown, pieces, start)
        lasted = max(0, glide[-1] - start) if glide else 0
        if lasted < SHORTEST_GLIDE_MS:
            raise Spoiled(f"the list stood still {lasted:.0f} ms after a swipe, a glide has to last {SHORTEST_GLIDE_MS} ms")
        between, missed = pace(glide, period)
        gaps, late, frames = gaps + between, late + missed, frames + len(between)
        spans.append((start, glide[-1]))
    return 1000 / period, gaps, late, frames, sum(last - first for first, last in spans) / SWIPES, *shares(closed, running, spans), sum(spent) / drawn if spent else None


def rest(phone, pid, layer, before):
    time.sleep(before)
    drawn = phone.presents(layer)[1] if layer else []
    used, began = phone.processor(pid), time.monotonic()
    time.sleep(WATCHED_AT_REST)
    after, span = phone.processor(pid), time.monotonic() - began
    speed = drawn_per_second(drawn, phone.presents(layer)[1], span) if layer else 0
    if phone.pid() != pid:
        raise Spoiled("the app ended while it was measured")
    ours, everything = ((new - old) / TICKS / span * 100 for old, new in zip(used, after))
    return ours, everything - ours, speed


def fling_rows(place, result):
    rate, gaps, late, frames, lasted, work, waits, active = result
    rows = [
        (f"{place}: refresh rate of the screen", "Hz", rate),
        (f"{place}: time between frames, median", "ms", statistics.median(gaps)),
        (f"{place}: time between frames, 95th percentile", "ms", percentile(gaps, 0.95)),
        (f"{place}: longest time between frames", "ms", max(gaps)),
        (f"{place}: frames shown in {SWIPES} glides", "", frames),
        (f"{place}: a glide lasted (watched up to {GLIDE} s)", "ms", lasted),
        (f"{place}: refreshes of the screen that were missed", "", late),
    ]
    for name, values in (("main thread at work", work), ("main thread waits for the GPU", waits)):
        rows += [
            (f"{place}: {name}, median", "ms", statistics.median(values) if values else None),
            (f"{place}: {name}, 95th percentile", "ms", percentile(values, 0.95) if values else None),
        ]
    return rows + [(f"{place}: GPU at work for a frame, average", "ms", active)]


def remember(phone, pid, when):
    total, graphics = phone.memory(pid)
    return [(f"Memory {when}: PSS", "MB", total), (f"Memory {when}: graphics", "MB", graphics)]


def rest_rows(name, used, speed):
    return [(f"{name}: processor", "% of a core", used), (f"{name}: frames a second", "1/s", speed)]


def chat_list(phone, feel):
    pid, layer = fresh_account(phone)
    used, others, speed = rest(phone, pid, layer, SHORT_REST)
    if speed > STILL:
        raise Refused(f"the app doesn't pass the TG_ words in {ARGUMENTS} on to its environment, so its lists are too short")
    feel()
    return rest_rows("Chat list at rest, nothing turns", used, speed) + fling_rows("Chat list", flings(phone, pid, layer, True, feel)), others


def long_chat(phone, feel):
    pid, layer = fresh_account(phone)
    phone.open_long_chat()
    feel()
    rows = fling_rows("Long chat", flings(phone, pid, layer, False, feel)) + remember(phone, pid, "after the flings in the chat")
    used, _, speed = rest(phone, pid, layer, REST)
    feel()
    phone.shell("input keyevent HOME")
    hidden, others, _ = rest(phone, pid, None, REST)
    rows += rest_rows(f"Chat open, after {REST} s at rest", used, speed)
    return rows + [(f"After {REST} s in the background: processor", "% of a core", hidden)] + remember(phone, pid, "in the background"), others


def start(phone, feel):
    pid, layer, first, listed = cold_start(phone)
    feel()
    rows = [("Start: first frame", "ms", first), ("Start: chat list shown", "ms", listed)] + remember(phone, pid, "after the start")
    used, others, speed = rest(phone, pid, layer, SHORT_REST)
    return rows + rest_rows("Chat list at rest, 'Connecting' turns", used, speed), others


def cool_down(phone, pause):
    phone.shell(f"am force-stop {PACKAGE}")
    time.sleep(pause)
    deadline = time.monotonic() + LONGEST_REST
    while reason := slowness(phone.heat(), COOL):
        if time.monotonic() > deadline:
            raise Refused(f"the phone doesn't get cool ({reason}): a hot phone is slowed down, so its numbers don't count")
        time.sleep(SHORT_REST)


def counted(phone, number, name, part):
    spoiled = []
    for attempt in range(ATTEMPTS):
        cool_down(phone, PAUSE * (attempt + 1))
        felt = []

        def feel():
            felt.append(phone.heat())
            if reason := slowness(felt[-1], HOT):
                raise Spoiled(f"the phone slowed itself down ({reason})")

        try:
            feel()
            rows, others = part(phone, feel)
            feel()
        except Spoiled as reason:
            spoiled.append(str(reason))
            print(f"Run {number}, {name}: thrown away, {reason}", flush=True)
            continue
        print(f"Run {number}, {name}: {warmth_of(felt)}; everything else on the phone used {others:.0f} % of a core", flush=True)
        return name, rows, spoiled
    return name, None, spoiled


def checked(phone):
    listed = phone.shell(f"dumpsys package {PACKAGE}")
    path = phone.shell(f"pm path {PACKAGE} || true").removeprefix("package:").splitlines()
    if not path:
        raise Refused(f"{PACKAGE} is not installed on this phone")
    try:
        app = plistlib.loads(phone.adb("exec-out", f"unzip -p {shlex.quote(path[0])} assets/app.tar | tar -xO Info.plist", text=False))
    except plistlib.InvalidFileException:
        raise Refused("the installed app doesn't say how it was built") from None
    if app.get("SOURCE") == "DEBUG":
        raise Refused("this is a debug build, its numbers say nothing: build it with CONFIGURATION=release")
    if "showing=true" in only(r"KeyguardServiceDelegate\n(.*)", phone.shell("dumpsys window policy"), "whether the phone is locked"):
        raise Refused("unlock the phone first")
    if phone.setting("global", "low_power") == "1":
        raise Refused("the phone saves power: turn that off, it slows everything down")
    if not re.search(r"flags=\[[^]]*DEBUGGABLE", listed):
        raise Refused("the package is not android:debuggable, so its made-up account can't be prepared")
    return f"release build {app.get('CFBundleShortVersionString', '')}, commit {app.get('Commit', 'not named in the app')}"


def condition(phone):
    level = only(r"level: (\d+)", phone.shell("dumpsys battery"), "the battery")
    light = "automatic" if phone.setting("system", "screen_brightness_mode") == "1" else "fixed"
    return f"battery {level} %, brightness {phone.setting('system', 'screen_brightness')} ({light})"


def about(phone, build):
    names = {name: phone.shell(f"getprop {name}") for name in ("ro.product.manufacturer", "ro.product.model", "ro.build.version.release", "ro.build.version.sdk")}
    maker, model, version, level = names.values()
    gpu = only(r"GLES: [^,]*, ([^,]+),", phone.shell("dumpsys SurfaceFlinger"), "the GPU")
    width, height = phone.screen()
    return [f"Phone: {maker} {model}, {gpu}, Android {version} (API {level}), {width}x{height}", f"App: {build}"]


def line(title, unit, values):
    numbers = [value for value in values if isinstance(value, (int, float))]
    digits = 0 if not unit else 1 if max(numbers, default=0) >= 100 else 2
    middle = [f"{statistics.median(numbers):.{digits}f}"] if numbers else [""]
    spread = [f"{max(numbers) - min(numbers):.{digits}f}"] if len(numbers) > 1 else [""]
    cells = [f"{value:.{digits}f}" if value in numbers else value for value in values]
    return f"| {title}{', ' + unit if unit else ''} | " + " | ".join(cells + middle + spread) + " |"


def table(rounds):
    lines = ["| | " + " | ".join(f"Run {number}" for number in range(1, len(rounds) + 1)) + " | Median | Spread |", "| --- " + "| ---: " * (len(rounds) + 2) + "|"]
    for part in zip(*rounds):
        name = part[0][0]
        for place, (title, unit, _) in enumerate(next((rows for _, rows, _ in part if rows), [(name, "", None)])):
            values = [rows[place][2] if rows else NOT_COUNTED for _, rows, _ in part]
            lines.append(line(title, unit, [NOT_MEASURED if value is None else value for value in values]))
        tries = [f"{len(spoiled) + bool(rows)}" + "".join(f", {spoiled.count(reason)} thrown away: {reason}" for reason in dict.fromkeys(spoiled)) for _, rows, spoiled in part]
        lines.append(line(f"Tries for the part '{name}'", "", tries))
    return "\n".join(lines)


def measure(phone, runs):
    build = checked(phone)
    kept = {"awake": phone.setting("global", AWAKE), "arguments": phone.shell(f"getprop {ARGUMENTS}")}
    try:
        phone.put_setting("global", AWAKE, 7)
        print("\n".join(about(phone, build)), flush=True)
        measured = []
        for number in range(1, runs + 1):
            print(f"Run {number}: {condition(phone)}", flush=True)
            chats = counted(phone, number, "chat list", chat_list)
            chat = counted(phone, number, "long chat", long_chat)
            measured.append([counted(phone, number, "start", start), chats, chat])
        print("\n" + table(measured))
    finally:
        phone.shell(f"am force-stop {PACKAGE}")
        phone.put_setting("global", AWAKE, kept["awake"])
        phone.hand_over(kept["arguments"])


def selftest():
    trace = "\n".join([
        "  <idle>-0     (-----) [003] d..2.  10.000000: sched_switch: prev_comm=swapper/3 prev_pid=0 prev_prio=120 prev_state=R ==> next_comm=android_main next_pid=200 next_prio=110 ",
        " android_main-200   (  100) [003] .....  10.001000: tracing_mark_write: B|100|Loom frame",
        " android_main-200   (  100) [003] .....  10.003000: tracing_mark_write: B|100|Loom draw",
        " android_main-200   (  100) [003] d..2.  10.004000: sched_switch: prev_comm=android_main prev_pid=200 prev_prio=110 prev_state=S ==> next_comm=swapper/3 next_pid=0 next_prio=120 ",
        "  <idle>-0     (-----) [003] d..2.  10.006000: sched_switch: prev_comm=swapper/3 prev_pid=0 prev_prio=120 prev_state=R ==> next_comm=android_main next_pid=200 next_prio=110 ",
        " android_main-200   (  100) [003] .....  10.007000: tracing_mark_write: E|100",
        " android_main-200   (  100) [003] .....  10.007500: tracing_mark_write: E|100",
        " android_main-200   (  100) [003] d..2.  10.008000: sched_switch: prev_comm=android_main prev_pid=200 prev_prio=110 prev_state=S ==> next_comm=swapper/3 next_pid=0 next_prio=120 ",
    ])
    closed, running = slices(trace, 100)
    assert [[round(value, 3) for value in part] for part in shares(closed, running, [(10_000, 10_010)])] == [[4.5], [2.0]]
    assert shares(closed, running, [(10_002, 10_010)]) == ([], [])
    assert moving([0, 8, 16, 516, 1016], []) == [0, 8, 16]
    assert moving([0, 8, 16, 516], [(10, 500, "S")]) == [0, 8, 16, 516]
    assert presents(f"8333333\n0\t0\t0\n1\t2\t3\n4\t{NEVER}\t5\n") == (8.333333, [(1, 2, 3)])
    assert presents("") == (0, [])
    rows = [(1, number, 1) for number in range(1, 300)]
    assert joined({1}, rows[:KEPT_FRAMES]) == set(range(1, KEPT_FRAMES + 1)) and joined(set(), rows[:9]) == set(range(1, 10)) and joined({5}, []) == {5}
    for known in (set(), {1, 2}):
        try:
            joined(known, rows[10:10 + KEPT_FRAMES])
            raise AssertionError("lost frames were not noticed")
        except Spoiled:
            pass
    assert glide_of([0, 8, 16, 24, 1600], [], 10) == [8, 16, 24] and glide_of([20, 28], [], 10) == [20, 28]
    assert glide_of([0, 520, 528], [], 510) == [520, 528] and glide_of([0, 520, 528], [(0, 500, "S")], 510) == [0, 520, 528]
    assert pace([0, 8.333333, 16.666666, 33.333333], 8.333333)[1] == 1
    frames = [(1, number * 10_000_000, 1) for number in range(1, 200)]
    assert drawn_per_second(frames[:1], frames[:31], 15) == 2
    assert drawn_per_second(frames[:1], frames[-125:], 15) == 100
    assert percentile(range(1, 101), 0.95) == 95
    told = "Thermal Status: 0\nCached temperatures:\n Temperature{mValue=44.0, mType=3, mName=SKIN, mStatus=1}\nCurrent temperatures from HAL:\n Temperature{mValue=36.5, mType=3, mName=SKIN, mStatus=0}\n  temperature: 348\nclock 2265600 2265600\nclock 1824000 3648000"
    assert heat_in(told) == (0, 34.8, 36.5, 0.5)
    assert heat_in("Thermal Status: 2\n  temperature: 401\nclock\nclock") == (2, 40.1, None, None)
    assert slowness((0, 38.0, 36.0, 1), COOL) is None and slowness((0, 41.0, None, None), HOT) is None
    assert all(slowness(heat, COOL) for heat in ((0, 36.0, 39.5, 0.8), (1, 36.0, 41.3, 1), (0, 38.1, 36.0, 1), (1, 36.0, None, None)))
    assert warmth_of([(0, 36.5, 35.0, 1), (0, 36.7, 38.2, 1)]) == "clock limits full, thermal status 0, skin 35.0 to 38.2 °C, battery 36.5 to 36.7 °C, 2 readings"
    assert "clock limits not measured" in warmth_of([(0, 36.5, 35.0, None)])
    rounds = [[("x", [("a", "ms", 1.0), ("b", "", 3), ("c", "ms", None)], [])], [("x", [("a", "ms", 2.0), ("b", "", 4), ("c", "ms", None)], ["warm"])], [("x", None, ["warm", "still", "warm"])]]
    assert table(rounds).splitlines()[2:] == [
        "| a, ms | 1.00 | 2.00 | not counted | 1.50 | 1.00 |",
        "| b | 3 | 4 | not counted | 4 | 1 |",
        "| c, ms | not measured | not measured | not counted |  |  |",
        "| Tries for the part 'x' | 1 | 2, 1 thrown away: warm | 3, 2 thrown away: warm, 1 thrown away: still |  |  |",
    ]
    assert table(rounds[2:]).splitlines()[2:] == ["| x | not counted |  |  |", "| Tries for the part 'x' | 3, 2 thrown away: warm, 1 thrown away: still |  |  |"]
    print("measure.py selftest: ok")


def main():
    options = argparse.ArgumentParser(description="Measure the Telegram app on a phone that is connected by USB, with the made-up account")
    options.add_argument("--runs", type=int, default=RUNS)
    options.add_argument("--selftest", action="store_true", help="check the arithmetic of this script without a phone")
    chosen = options.parse_args()
    if chosen.selftest:
        return selftest()
    try:
        measure(Phone(), chosen.runs)
    except Refused as reason:
        sys.exit(f"measure.py: {reason}")


if __name__ == "__main__":
    main()
