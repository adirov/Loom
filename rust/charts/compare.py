import argparse
import math
import os
import random
import re
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare Rust and Swift charts bit by bit: scales, samples, shapes, hits, labels and tooltips.")
parser.add_argument("out", type=Path, help="directory for build products and the Swift reference driver")
parser.add_argument("--charts", type=int, default=6000, help="number of random charts")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
sources = crate.parents[1] / "Sources"
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
suffix = ".exe" if os.name == "nt" else ""
swift_program, rust_program = out / f"swift-reference{suffix}", out / f"target/release/examples/compare{suffix}"

KINDS = range(8)
LINE, AREA, STACKED_AREA, BARS, STACKED_BARS, PERCENT, STEP, PIE = KINDS
AUTO, DAY, HOUR, MINUTES5, TIME_OF_DAY = range(5)
INF, NAN = math.inf, math.nan
MOVED = "limits ", "stack ", "bars ", "paths "
NEGATIVE_NANS = struct.unpack(">2d", bytes.fromhex("fff7d35d5aadf508fff8000000000000"))
LAST_SWIFT_RENDERER = "6b0664a01aa05e76b4796ecb63fc09cf074c4a26"


def build():
    cargo = ["cargo", "build", "--release", "--locked", "--offline", "-j", "4", "--manifest-path", crate.parent / "Cargo.toml"]
    subprocess.run([*cargo, "-p", "loom-bridge", "-p", "loom-charts", "--lib", "--example", "compare"], check=True, env=env)
    flags = ["-O", "-wmo", "-package-name", "loom", "-I", out, "-I", crate.parent / "bridge/include"]
    swiftc = os.environ.get("SWIFTC", "swiftc")
    objects = []
    for module in ("LoomBridge", "LoomGeometry", "LoomCoreAnimation"):
        objects.append(out / f"{module}.o")
        subprocess.run([swiftc, *flags, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", module,
                        "-emit-module-path", out / f"{module}.swiftmodule", "-o", objects[-1], *sorted((sources / module).rglob("*.swift"))], check=True)
    library = ["loom_bridge.lib", *(f"-l{name}" for name in ("ntdll", "userenv", "ws2_32", "dbghelp"))] if os.name == "nt" else ["libloom_bridge.a"]
    objects += [out / "target/release" / library[0], *library[1:]]
    plot_state = out / "ChartPlotState.swift"
    reference = subprocess.run(
        ["git", "show", f"{LAST_SWIFT_RENDERER}:Sources/LoomUI/Portable/ChartPlotState.swift"],
        cwd=crate, stdout=subprocess.PIPE, encoding="utf-8", check=True,
    ).stdout
    plot_state.write_text(reference.replace("import LoomCore\n", ""), encoding="utf-8", newline="\n")
    copies = [plot_state]
    for name, end in (("LoomCore/ChartPaint", "public enum ChartAxisLine"),
                      ("LoomCore/ChartHoverOverlay", "extension ChartInteractionState")):
        text = (sources / f"{name}.swift").read_text(encoding="utf-8").replace("import LoomCore\n", "")
        copies.append(out / Path(f"{name}.swift").name)
        copies[-1].write_text(text.split(end)[0], encoding="utf-8", newline="\n")
    names = """ChartMath ChartPlotGeometry ChartTypes ChartData ChartTooltip PieChartModel PieChartSimulation ChartXLabels
               ChartPieLayout ChartPreviewInteraction ChartPlotOverlay FixedText SystemLocale ChartAxisLayout ChartScales""".split()
    subprocess.run([swiftc, *flags, "-module-name", "reference", *(sources / f"LoomCore/{name}.swift" for name in names), *copies,
                    *sorted((crate / "reference").glob("*.swift")), *objects, "-o", swift_program], check=True)


def num(*values):
    return "n" + struct.pack(f">{len(values)}d", *values).hex()


def flag(*values):
    return "f" + "".join("01"[bool(value)] for value in values)


def text(value):
    return "s" + value.encode().hex()


def optional(values):
    return "-" if values is None else num(*values)


class Batch:
    def __init__(self, everywhere=False):
        self.lines, self.everywhere = [], everywhere

    def add(self, *tokens):
        self.lines.append(" ".join(str(int(token) if isinstance(token, bool) else token) for token in tokens))

    def data(self, x, rows, names=None, step="data"):
        self.x, self.rows = x, rows
        names = names or [chr(97 + index % 26) for index in range(len(rows))]
        self.add(step, num(*x), len(rows), *map(text, names), *(num(*row) for row in rows))

    def paths(self, kind, width, height, scale, span, left, right, weights, hovered=("-",), preview=False):
        self.add("paths", kind, num(width), num(height), num(scale), *map(num, span), *map(num, left),
                 *(map(num, right) if right else "-"), num(*weights), preview, *hovered)

    def limits(self, kind, visible, weights, window, dual=False):
        self.add("limits", kind, flag(*visible), optional(weights), *window, dual)

    def scale(self, left, height=175, percent=False, right=(0, 1), right_height=175, both=(True, True), shown=None, currency="", rate=None):
        self.add("scale", *map(num, left), num(height), percent, *map(num, right), num(right_height), *both,
                 *(map(num, shown) if shown else "-"), text(currency), num(rate) if rate is not None else "-")

    def axis(self, width=360, inset=16, xformat=AUTO, step=1, span=(0, 1), kind=LINE, dual=False):
        self.add("axis", num(width), num(inset), xformat, num(step), *map(num, span), kind, dual)

    def hit(self, position, span=(0, 1), step=1, midpoint=False, leading=0):
        self.add("hit", *map(num, span), num(position), num(step), midpoint, num(leading))

    def pie(self, visible, weights=None, span=(0, 1), selected="-", points=()):
        self.add("pie", flag(*visible), optional(weights), *map(num, span), selected, *(num(value) for point in points for value in point))

    def place(self, width, height, start, end, fraction, count=2, raised=0):
        self.add("place", *map(num, (width, height, start, end, fraction)), count, num(raised))

    def strip(self, x, left, width, span, clicks=1, paged=False, pages="-", least=.01, moves=()):
        self.add("strip", *map(num, (x, left, width, *span)), clicks, paged, pages, num(least), *map(num, moves))

    def tip(self, kind, visible, index, zoomed=False, total_value=0, dual=False, xformat=AUTO, currency="", rate=0, zoomable=False, to_pie=False,
            total="", glass=False):
        self.add("tip", kind, flag(*visible), zoomed, index, num(total_value), dual, xformat, text(currency), num(rate), zoomable, to_pie, text(total), glass)


def tested():
    case = Batch()
    for value in (-1e-7, -.001, -.0049, -.006, .006, 999.96, 999960, -999960, 999960000, 999900, NAN, INF, -INF, 0., -0., 1e-12, -1e-12, .05, .5, -.25, 1,
                  1.5, 12.34, -42.7, 1000, 1500, 12340, 1e6, 2550000, 1e9, -3.45e9, 42, -42, 999, -1000, 12345, 1234567, -12345678, 12345.67, -1234567.5,
                  999.996, 999.95, 999.9499999999999, 999950, 999949.9999999999, 999950000, 999949999.9999999, 12.3, 1.15, 1e16, 1.5e9, 123456789, -5e8, 12.5, 10, 5e8, 2e9, -500, -2e9, -.5, 30):
        for rate in (1, 5.2, 1.5, .013, 1.01, 0, -1, NAN, INF):
            case.add("number", num(value), num(rate))
    for value in NEGATIVE_NANS:
        case.add("number", num(value), num(1))
    case.data([3, 1, 2], [[30, 10, 20]], step="align")
    case.data([4, 2, 2, 3], [[40, 21, 22, 30, 999], [4.5, 1], []], step="align")
    case.data(list(range(299, -1, -1)), [[index * 2 for index in range(295)]], step="align")
    case.data([index * 7 % 5 for index in range(60)], [list(range(60)), list(range(50))], step="align")
    case.data([], [[INF, NAN, 1e101, -3], [2]], step="align")
    case.data([], [], step="align")
    for x in ([10, 10, 20], [10, 10, 10], [5], []):
        case.data(x, [[1, 2, 3][:len(x)]])
    count = 1025
    a, b = [-1] * count, [1] * count
    a[126], a[127], a[512], a[897], a[898] = 77, .1, .2, .3, 77
    case.data(list(range(count)), [a, b])
    span = (127 / 1024, 897 / 1024)
    case.pie([], [.5, 1], span)
    for selected in (512, 513):
        case.pie([1, 0], None, span, selected)
    for index, count in ((0, 30), (12, 30), (29, 30), (-1 << 63, 30), (2, 4), *((index, 7) for index in range(7))):
        case.add("page", index, count, num((index + .5) / count))
    case.data([1, 2, 3], [[1, 2, 3], [10, 20, 30]])
    case.pie([1, 1], None, (0, 1), 1)
    for size in ((400, 300), (0, 0), (-50, 80), (NAN, 80), (80, NAN), (INF, 80), (INF, INF), (1e308, 1e308)):
        for fraction in (.5, .0149, .015, 1, 0, -1, NAN, INF):
            case.place(*size, 1, 2.5, fraction, 2, .5)
    for start, end, count, raised in ((0, 0, 1, 1), (NAN, 1, 2, 1), (0, INF, 2, 1), (1e308, 1e308, 2, 0), (1, 2, 2, NAN), (1, 2, 1, INF), (1, 2, 0, 3), (1, 2, 2, -4)):
        for size in ((400, 300), (INF, INF)):
            case.place(*size, start, end, .25, count, raised)
    for x, rows, weights in (([0], [[1e308], [1e308]], None), ([0, 1], [[1e308, 1e308]], None), ([0], [[1e100], [3e100]], [1e308, 1e308]),
                             ([0, 1], [[INF, 10]], None), ([0, 1, 2], [[10]], None), ([0, 1], [[1e308, 1e308]] * 2, [.5, .5])):
        case.data(x, rows)
        case.pie([1] * len(rows), weights)
    case.data(list(range(10000)), [[math.sin(index * .037) * 500 + index % 97 * 3.5 for index in range(10000)]])
    for start, end in ((8073, 9999), (0, 4101), (4000, 8305), (8073, 9999)):
        case.add("columns", start, end, num(start), num(end), 9)
    for window in ((0, 10000), (13, 9876), (64, 128), (63, 257), (4000, 4200), (9950, 10000)):
        case.limits(LINE, [1], None, window)
    case.data([-2, 0, .1, .2, .9, 1, 1.1, 1.9, 2, 4], [[3, 0, 30, -20, 10, 50, -40, 15, 10, 5]])
    case.add("columns", 0, 10, num(0), num(2), 2)
    case.add("columns", 2, 5, num(0), num(2), 8)
    case.data([0, .5, NAN, 1.5, 2], [[1, 2, 3, 4, 5]])
    case.add("columns", 0, 5, num(0), num(2), 2)
    for count, period, few in ((700, 1, (1, 2, 3)), (700, 7, (0., -0., 5., -5.)), (700, 3, (INF, 4, NAN)), (700, 5, (-INF, NAN, -4)), (700, 1, (INF,)),
                               (700, 1, (-INF, NAN)), (700, 64, (5, 1, 9, 1, 9, NAN)), (700, 65, (NAN, -0., 0., 1)), (643, 13, (2, 2, NAN, 8, 8, -1)), (643, 31, (3, INF, -INF, 7))):
        case.data(list(range(count)), [[few[index // period * 5 % len(few)] for index in range(count)], [few[index * index // period % len(few)] for index in range(count)]])
        for start in (0, 1, 23, 40, 63, 64, 65, 100, 127):
            for length in (24, 63, 64, 65, 127, 128, 129, 191, 192, 200, 260, 510):
                case.add("columns", start, start + length, num(start), num(start + length), 1)
    x = list(range(5003))
    a, b = [-3] * 5003, [0] * 5003
    a[259], b[260], b[1166], a[4998] = 16, 8, 7, 10
    case.data(x, [a, b, b])
    case.add("bars", num(.5, 0), 3, 5003, 8, num(1))
    x = [1.7e9 + index * 86400 for index in range(10000)]
    case.data(x, [[index % 50 + 10 for index in range(10000)], [index * 3 % 40 + 5 for index in range(10000)]])
    case.add("bars", num(1, 1), 0, 10000, 120, num(86400))
    case.add("stack", num(1, 1), 0, 10000, 150, True)
    case.data([0], [[-0.]])
    for normalized in (False, True):
        case.add("stack", num(1), 0, 1, 16, normalized)
    a, b = [-1] * 1067, [0] * 1067
    a[0], a[17], b[31], a[933], b[933], b[1066] = 900, 80, 24, 60, 48, 800
    case.data(list(range(1067)), [a, b, a])
    for window in ((0, 1067), (1, 1066), (17, 933), (32, 932), (64, 128), (933, 934)):
        for kind in (STACKED_AREA, STACKED_BARS):
            case.limits(kind, [], [.75, .5, 0], window)
    for signs in ((0., -0., 5.), (-0., 0., 5.), (0., -0., -5.), (-0., 0., -5.)):
        mixed = [signs[2]] * 192
        mixed[5], mixed[9] = signs[:2]
        case.data(list(range(192)), [[sign for sign in signs for _ in range(64)], mixed])
        for visible in ([1, 0], [0, 1]):
            case.limits(LINE, visible, None, (0, 192))
    case.data([-0., 1, 2], [[1, 2, 3]])
    case.hit(0)
    for row in ([0, 0, 0], [-4, 0, -2]):
        case.data([0, 1, 2], [row, row])
        for kind in (BARS, STACKED_BARS, STACKED_AREA, STEP):
            for visible in ([1, 1], [1, 0], [0, 0]):
                case.limits(kind, visible, None, (0, 3), kind == STEP)
    case.data([0, 1, 2], [[-1, 0, 2], [9, 9, 9], [4, 0, 0]])
    for normalized in (False, True):
        case.add("stack", num(.5, 0), 0, 3, 16, normalized)
    case.scale((12, 480), 175, right=(2100, 3000))
    case.scale((12, 480), 175, right=(2100, 3000), both=(True, False))
    for span, height in (((12, 480), 350), ((0, 5), 85), ((1000000, 1001000), 350), ((1000000, 1001000), 300), ((999998, 1000002), 171),
                         ((-10010, -10000), 350), ((123450000, 123570000), 350), ((-25000, 0), 175), ((-2500000, 0), 175), ((0, 1), 180), ((0, 5e9), 175),
                         ((0, 1), 175), ((0, 25000), 175), ((0, 2500000), 175), ((0, 25), 175), ((0, 3e9), 350), ((0, 2.5e13), 175), ((0, 45000), 350)):
        for currency, rate in (("", None), ("TON", None), ("TON", 5.2), ("XTR", None), ("XTR", .013), ("", .5)):
            case.scale(span, height, currency=currency, rate=rate)
    for span, height in (((0, 512), 85 * 512 / 1.5), ((0, 513), 85 * 513 / 1.5), ((1e17, 1e17 + 3000), 175)):
        case.scale(span, height)
    case.scale((0, 100), percent=True)
    case.scale((0, 30), shown=(5, 5))
    long = list(range(410))
    x = [index * index for index in long]
    a, b, hidden = [8] * 410, [4] * 410, [0] * 410
    a[3], a[13], b[13], a[17], b[17], hidden[19], b[405] = 900, 20, 12, -1, 1, 1000, 900
    case.data(x, [a, hidden, b])
    case.limits(STACKED_AREA, [], [.5, .001, 1], (4, 405))
    case.add("stack", num(.5, .001, 1), 4, 405, 16, False)
    for count, short in ((256, 200), (300, 256), (300, 257), (300, 299), (320, 257)):
        for end in (1, 90):
            case.data(list(range(count)), [[50, *[-1] * (count - 1)], [2] * (short - 1) + [end]])
            for weights in ([1, 1], [INF, 1], [1, INF]):
                case.limits(STACKED_AREA, [], weights, (0, count))
    a, b, c = [4] * 401, [3] * 401, [5] * 401
    b[9], c[9], b[13], c[13], a[17], b[17], c[17] = 8, 0, 0, 8, 400, 300, 500
    case.data(long[:401], [a, b, c])
    case.add("stack", num(.5), 0, 401, 17, True)
    row = [3] * 301
    row[11], row[14] = 90, -1
    case.data([8] * 301, [row])
    for normalized in (False, True):
        case.add("stack", num(), 0, 301, 16, normalized)
    a = [5] * 401
    a[19], a[22] = 1, 9
    case.data(long[:401], [a, [10 - value for value in a]])
    case.add("stack", num(), 0, 401, 16, False)
    for index in range(1, 136, 3):
        row = [4] * 137
        row[index] = 11 if index % 2 else 0
        case.data(long[:137], [row])
        for budget in (16, 17, 26, 73):
            case.add("stack", num(.5), 0, 137, budget, False)
    case.data(long[:135], [[index % 7 for index in range(135)], long[:135]])
    for count in (1, 15, 16, 17, 18, 19, 34, 128):
        for budget in (-1 << 63, 16, 17, 18, 31, 32, (1 << 63) - 1):
            case.add("stack", num(), 3, count + 3, budget, False)

    def noisy(seed):
        row = []
        for _ in range(4400):
            seed = (seed * 6364136223846793005 + 1442695040888963407) % (1 << 64)
            row.append((seed >> 58) - 9)
        return row
    rows = [noisy(seed + 3) for seed in range(4)]
    base = [max(0, value) for value in rows[0]]
    for values, weights in ((rows, [1, .25, .5, 1]), ([base, [60 - value for value in base]], [1, 1]), ([rows[1]], [.75])):
        case.data(list(range(4400)), values)
        for start, end, budget in ((0, 4400, 16), (0, 2600, 60), (7, 2590, 901), (511, 1537, 512), (900, 1000, 200)):
            for normalized in (False, True):
                case.add("stack", num(*weights), start, end, budget, normalized)
    case.data(list(range(4400)), [noisy(seed + 11) for seed in range(3)])
    for start, end, budget in ((0, 4400, 8), (5, 2597, 200), (100, 2600, 2000)):
        case.add("bars", num(1, .001, .5), start, end, budget, num(1))
    for peak in (0, 1, 62, 63, 64, 65, 127, 128, 190, 299):
        a, b = [3] * 300, [-4] * 300
        a[peak], b[peak] = 6, 9
        case.data(long[:300], [a, b])
        for window in ((0, 300), (peak, peak + 1), (max(0, peak - 1), 300)):
            case.limits(STACKED_BARS, [], [.5, 1], window)
    for row in ([1] * 14 + [90],):
        case.data(long[:15], [row])
        case.add("bars", num(.5), 0, 15, 11, num(1))
    row = [1] * 19
    row[16], row[17] = 20, 100
    case.data([index * 2 for index in range(19)], [row])
    case.add("bars", num(1), 2, 17, 11, num(2))
    case.data([index * 2 for index in range(600)], [[(index * 37 + series * 101) % 53 - 6 for index in range(600)] for series in range(4)])
    for budget in (8, 45, 599):
        case.add("bars", num(1, 0, .5, .25), 0, 600, budget, num(2))
    for kind in (BARS, STACKED_BARS):
        for width, hovered in ((60, 7), (60, 391), (300, 250), (900, 250)):
            case.paths(kind, width, 100, 1, (0, 1), (0, 200), None, [1, .5, 0, .75], (hovered, "-", hovered))
    row = [30 if index % 40 == 21 else 10 for index in range(400)]
    case.data(long[:400], [row, [50 - value for value in row]])
    case.add("stack", num(1, 1), 0, 400, 40, False)
    for x, rows in (([1, 2] + [50, 50.2, 50.6, 50.9] + [60 + index * .4 for index in range(101)], [[8, 7, 3, 0, 5, 2] + [4] * 101, [8, 7, 4, 9, 1, 6] + [4] * 101]),):
        for count in (1, 2):
            case.data(x, rows[:count])
            case.paths(STEP, 100, 100, 1, (0, 1), (0, 10), None, [1] * count)
    for x, spans in (([0, 0, 1, 2, 2], [(0, 1)]), ([0, 1, 1, 2, 3, 3, 4], [(.25, .75), (.375, .625)]), ([7, 7, 7], [(0, 1)])):
        case.data(x, [[90, 2, 3, 4, -10][:len(x)]])
        for span in spans:
            case.add("window", *map(num, span), num(0))
    case.data([10, 20, 100], [[1, 2, 3]])
    for position, span, midpoint in ((.3, (0, 1), 1), (.6, (0, 1), 1), (.99, (0, 1), 1), (.1, (.2, 1), 1), (0, (0, 1), 1), (.2, (0, 1), 1), (.2, (0, 1), 0)):
        case.hit(position, span, 10, bool(midpoint), 10 * midpoint)
    case.data([1.7040672e9 + index * 86400 for index in range(10)], [[75] * 10, [25] * 10])
    for midpoint in (False, True):
        case.hit(.5, (0, 1), 86400, midpoint)
    case.pie([1, 1], points=((60, 100), (140, 100), (200, 200)))
    case.data([1, 2, 3, 4], [[1, 2, 3, 4]])
    for midpoint in (False, True):
        case.hit(.6, (0, 1), 1, midpoint, 1)
    for kind in KINDS[:7]:
        case.data([1, 2, 3], [[2, 6, 4]])
        for preview in (False, True):
            case.paths(kind, 60, 100, 1, (0, 1), (0, 10), None, [1], ("-", 1, "-"), preview)
        case.data([0, 1, 2], [[1, 2, 3], [500, 250, 0], [2, 3, 4], [1, 1, 1]])
        case.paths(kind, 60, 100, 1, (0, 1), (0, 10), None, [1, .004, .5, 1])
        case.data([0, 1, 2], [[0, 5, 10], [2, 0, 4], [6, -3, 8]])
        for width, height in ((60, 100), (12, 100)):
            case.paths(kind, width, height, 1, (0, 1), (-10, 10), None, [1, 0, .5], preview=kind == STACKED_BARS)
        case.data([1, 2], [[2, 2], [9, 9], [6, 6]])
        case.paths(kind, 60, 100, 1, (0, 1), (0, 10), None, [1, 0, .5], (1,))
    case.data(long[:40], [list(range(40, 0, -1))])
    case.paths(BARS, 8, 100, 1, (0, 1), (0, 40), None, [1], (6,))
    case.data(long[:8], [long[:8], [9, 7, 5]])
    for width in (60, 4):
        case.paths(LINE, width, 100, 1, (0, 1), (0, 10), None, [1, 1], preview=True)
    ring = [(300, 200, 1), (200, 200, 10), (100, 200, 1), (100, 140, 1)]
    for width, height, stroke in ring:
        head = ["count", num(width), num(height), num(stroke)]
        case.add(*head, 2, text("a"), text("b"), 10, 1, 30, 2, num(0), "-", num(0, .02, .3), 1, text("b"), 20, 2, num(.3), "-", num(.31, .34, .4))
        case.add(*head, 3, text("a"), text("none"), text("b"), 1, 1, 0, 2, 3, 3, num(5), text("b"), num(5, 5.05, 5.1, 9))
        case.add(*head, 2, text("a"), text("b"), 100, 1, 300, 2, num(5), "-", num(5.001, *(5 + frame / 120 for frame in range(1, 31)), 60, 61),
                 2, text("b"), text("c"), 300, 2, 7, 1, num(70), text("c"), num(70.05, 71))
        for time in (1.5e17, 1.54e17, 1e300):
            case.add(*head, 2, text("a"), text("b"), 10, 1, 30, 2, num(0), "-", num(time))

    def recount(first, *later):
        model = lambda counts: (len(counts), *map(text, counts), *counts.values())
        case.add("recount", *model(first), *(token for counts, time in later for token in (*model(counts), num(time))))

    recount({"a": 1, "b": 3}, ({"c": 3}, 10), ({"c": 3}, 1e4), ({"a": 9}, 1e4 + 1), ({"a": 9, "b": 9}, 1e4 + 9))
    recount({"a": 2 ** 63 - 1, "b": -2 ** 63}, ({"a": -2 ** 63, "b": 2 ** 63 - 1}, 1))

    def runaway(steps, target, times):
        for time in times:
            recount({"a": 1, "b": 3}, *(({"a": step % 2 * 1000000, "b": 5}, (step + .5) / 60) for step in range(1, steps)), ({"a": target}, time))

    runaway(360, 500, (6.1, (360 + 78.5) / 60, (360 + 79.5) / 60, 1e17))
    runaway(191, 2 ** 63 - 1, (191.5 / 60,))
    case.add("tracks")
    for value in (0, .5, .99, 1, .2, .575, .65, .7, .85, .925, 1.2, -1, 7, NAN, INF, -INF, 1e300):
        case.add("ease", num(value))
    for edits in (((0, .2, 1, 0, 1), (1, .4, .8), (0, .2, 1, 0, 0), (0, .1, .9, 0, 0)), ((0, .2, 1, 0, 1), (1, .4, .8), (0, .2, 1, 0, 1)),
                  ((0, .2, 1, 0, 1), (1, .4, .8), (0, 0, 1, 1, 1), (1, .3, .8), (0, .2, 1, 0, 1)),
                  ((0, .2, 1, 0, 1), (0, .2, 1, 1, 0), (1, .3, .8), (0, .1, .9, 0, 0))):
        case.add("select", *(token for edit in edits for token in (edit[0], num(edit[1]), num(edit[2]), *edit[3:])))
    for value in ("line area stackedArea stacked_area bars stackedBars stacked_bars percent step pie auto day hour 5min minutes5 timeOfDay plain glass "
                  "glassFill glass_fill unknown Line LINE").split() + ["", " line", "l\u00edne"]:
        case.add("parse", text(value))
    case.data(long[:5], [[0, 25, 50, 75, 100], [10, 20, 30, 40, 50], [100, 75, 50, 25, 0]])
    for kind in KINDS:
        for weights in ([], [0], [1, 0], [0, 1], [1, .5004, 0], [1, .5001, 0], [1, .5006, 0], [0, .25, 1]):
            for right in ("-", (0, 50.0004)):
                case.add("key", kind, num(*weights), num(0), num(100.0004), *(right if right == "-" else map(num, right)), 2 if kind % 2 else "-")
    for anchor, width, container in ((200, 100, 300), (50, 100, 300), (90, 100, 180), (10, 100, 60)):
        case.add("origin", num(anchor), num(width), num(container))
    return case


ZONES = ("UTC", "Europe/Warsaw", "America/St_Johns", "Asia/Kathmandu", "Pacific/Apia", "Pacific/Kiritimati")
LANGUAGES = ("en_US", "en_GB", "ru_RU", "de_DE", "ar_EG", "fa_IR", "hy_AM", "ja_JP", "zh_Hans_CN", "hi_IN", "pt_BR", "th_TH")


def dated():
    case = Batch(everywhere=True)
    moments = [0, 12, 24, 30, 23.5, 86399, 86400, 1.7041968e9, 1.7040672e9, 1711846800, 1711850400, 1729994400, 1729998000, 1325239200, 1325325600, 951782400,
               -1, -86400, -2208988800, -62135596800, 1e9 + .5, 253402300799, 253402300800, 1e12, 1e15, 1e18, 1e300, 1.7976931348623157e308, -1e300, INF, -INF, NAN]
    for moment in moments:
        for xformat in range(5):
            case.add("label", num(moment), xformat, xformat % 2 == 0)
    day = 1.7041968e9
    midnight = 1704153600
    for x in ([day, day + 3600], [day, day + 86400], [day, day + 86400 * 3], [NAN, 1.7040672e9], [], [midnight - 1800, midnight - 300],
              [midnight - 1800, midnight + 300], [midnight - 300], [1711839600, 1711926000], [1325239200, 1325325600, 1325412000], [5, 9, 200], [1e300, 1.5e300],
              [day + index * 86400 for index in range(60)], [index for index in range(24)]):
        case.data(x, [[3.25] * len(x), [1e9] * len(x)])
        step = x[1] - x[0] if len(x) > 1 else 1
        for xformat in range(5):
            for kind, dual in ((LINE, False), (STEP, False), (STEP, True), (BARS, False)):
                for span in ((0, 1), (.3, .7), (1, 1)):
                    case.axis(360, 16, xformat, step, span, kind, dual)
                for index in (0, 1, len(x) - 1):
                    case.tip(kind, [1, 1], index, zoomed=dual, dual=dual, xformat=xformat, total="Итого")
    for low, high in ((0, 1), (0, 1234567), (1000000, 1001000), (-25000, 7), (0, 2.5e13), (.001, .0025), (1e-9, 5e-9), (0, 1e20)):
        for currency, rate in (("", None), ("TON", None), ("XTR", None), ("XTR", .013)):
            case.scale((low, high), 350, currency=currency, rate=rate)
    return case


def pick(rng, *options):
    return options[rng.randrange(len(options))]


def horizontal(rng, count):
    style, start = rng.randrange(12), pick(rng, 0, 1, -50, 1.7e9, rng.uniform(-1e4, 1e4))
    step = pick(rng, 1, 1, .1, 300, 3600, 86400, rng.uniform(1e-3, 1e3))
    x = [start + index * step for index in range(count)]
    if style < 6:
        return x
    if style == 6:
        return sorted(rng.uniform(0, 1000) for _ in range(count))
    if style == 7:
        return sorted(float(rng.randrange(max(1, count // 3))) for _ in range(count))
    if style == 8:
        return [value ** 3 if abs(value) < 1e5 else value for value in x]
    if style == 9:
        return [rng.uniform(-10, 10) for _ in range(count)]
    if style == 10:
        return [pick(rng, value, value, value, NAN, INF, -INF, -0., 5) for value in x]
    return [value * pick(rng, 1e290, 1e-300, -1) for value in x]


def vertical(rng, count, wild):
    style = rng.randrange(12 if wild else 9)
    if style == 0:
        return [float(rng.randrange(100)) for _ in range(count)]
    if style == 1:
        return [rng.uniform(-1e3, 1e3) for _ in range(count)]
    if style == 2:
        return [pick(rng, 0., -0., 0., -1., 1.) for _ in range(count)]
    if style == 3:
        return [rng.uniform(0, 1) * 1e9 for _ in range(count)]
    if style == 4:
        return [float(pick(rng, 7, 7.5, 0, -3))] * count
    if style == 5:
        row = [pick(rng, 5., .1)] * count
        for _ in range(3 if count else 0):
            row[rng.randrange(count)] = rng.uniform(-900, 900)
        return row
    if style == 6:
        value, row = 0., []
        for _ in range(count):
            value += rng.gauss(0, 1)
            row.append(value)
        return row
    if style == 7:
        return [rng.lognormvariate(0, 5) for _ in range(count)]
    if style == 8:
        return [float((index * 37) % 53) - 6 for index in range(count)]
    if style == 9:
        return [rng.choice((1e308, -1e308, 5e-324, 1e-310, 1.7976931348623157e308, 1.)) for _ in range(count)]
    return [rng.choice((NAN, INF, -INF, 0., -0., 1., 2., rng.random())) for _ in range(count)]


def interval(rng):
    choice = rng.randrange(8)
    if choice < 2:
        return 0., 1.
    if choice == 2:
        return (rng.random(),) * 2
    if choice == 3:
        return tuple(sorted((rng.uniform(-.5, 1.5), rng.uniform(-.5, 1.5))))
    low = rng.random()
    return low, min(1., low + rng.random() ** 3)


def weighting(rng, count):
    choice = rng.randrange(10)
    if choice < 4:
        return [1.] * count
    if choice == 4:
        return [1.] * rng.randrange(count + 1)
    if choice == 5:
        return [rng.choice((1, .5, INF, NAN, -1, 1e300, 1e-300)) for _ in range(count)]
    return [rng.choice((1, 1, 0, .5, .001, .0011, .004, .0041, rng.random())) for _ in range(count)]


def add_strip(case, rng):
    low, high = sorted((rng.choice((0, rng.random())), rng.choice((1, rng.random()))))
    left, width = rng.choice((0, 16, rng.uniform(-50, 50))), rng.choice((100, 360, 1, 1.5, 30, rng.uniform(2, 900)))
    spots = [rng.choice((left + width * low, left + width * high, left + width * rng.uniform(-.3, 1.3))) + rng.uniform(-30, 30) for _ in range(5)]
    paged = rng.randrange(3) == 0
    case.strip(spots[0], left, width, (low, high), rng.randrange(4), paged, rng.choice(("-", 0, 1, 4, 7, 30)) if paged else "-",
               rng.choice((.005, .01, .1, .5, 1, 2, 0, NAN)), spots[1:])


def randomized(seed, charts):
    strip_rng = random.Random(seed)
    rng, case = random.Random(seed), Batch()
    for _ in range(charts):
        count = pick(rng, 0, 1, 2, 3, rng.randrange(20), rng.randrange(20), rng.randrange(100), rng.randrange(300), rng.randrange(300), rng.randrange(3000))
        series = pick(rng, 0, 1, 1, 2, 2, 3, 4, 5, 9) if count < 1000 else rng.randrange(1, 5)
        wild = rng.randrange(6) == 0
        x = horizontal(rng, count)
        rows = [vertical(rng, count if rng.randrange(12) else rng.randrange(count + 5), wild) for _ in range(series)]
        case.data(x, rows, [rng.choice(("Joined", "Вышли", "\U0001f1f5\U0001f1f1 e\u0301", "", "a b", "شامل")) for _ in rows])
        step = x[1] - x[0] if count > 1 else 1
        window = tuple(sorted((rng.randrange(count + 1), rng.randrange(count + 1)))) if rng.randrange(3) else (0, count)
        weights = weighting(rng, series)
        visible = [rng.randrange(4) > 0 for _ in range(series if rng.randrange(5) else rng.randrange(series + 1))]
        case.add("window", *map(num, interval(rng)), num(pick(rng, 0, step, 1)))
        case.limits(rng.randrange(8), visible, pick(rng, None, weights), window, rng.randrange(3) == 0)
        case.limits(pick(rng, STACKED_AREA, STACKED_BARS, STEP), visible, pick(rng, None, weights), window)
        finite = [value for value in x if math.isfinite(value)] or [0]
        low, high = rng.choice(finite), rng.choice(finite)
        case.add("columns", *window, num(low), num(high), rng.choice((-1, 0, 1, 2, 8, 20, 60, 720)))
        case.add("stack", num(*weights), *window, rng.choice((-5, 0, 16, 17, 21, 50, 200)), rng.randrange(2))
        case.add("bars", num(*weights), *window, rng.choice((0, 1, 8, 11, 50, 200)), num(pick(rng, step, 1, 0, -1)))
        left = tuple(sorted((rng.choice((0., 0., -10., rng.uniform(-1e3, 1e3))), rng.choice((10., 100., 0., rng.uniform(-1e3, 1e3), 1e9)))))
        for kind in rng.sample(KINDS, 3) + [rng.choice((BARS, STACKED_BARS, STACKED_AREA, PERCENT))]:
            size = rng.choice((360, 180, 60, 24.5, 5)), rng.choice((180, 100, 33.3))
            if rng.randrange(25) == 0:
                size = rng.choice((0, -5, 1e30, NAN, INF, 1e-300)), rng.choice((100, 0, -5, NAN, INF))
            right = pick(rng, None, None, (0, 50), left)
            hovered = [rng.choice(("-", -1, rng.randrange(count + 2))) for _ in range(rng.randrange(1, 4))]
            case.paths(kind, *size, rng.choice((1, 2, 3, 1.5, 0)), interval(rng), left, right, weights if rng.randrange(9) else [1.] * series, hovered,
                       rng.randrange(6) == 0)
        for _ in range(3):
            case.hit(rng.choice((0, 1, -.1, 1.1, rng.random(), rng.random(), NAN)), interval(rng), pick(rng, step, 1, 0), bool(rng.randrange(2)), pick(rng, 0, step))
        case.pie(visible, pick(rng, None, weights), interval(rng), rng.choice(("-", "-", -1, rng.randrange(count + 2))),
                 [(rng.uniform(10, 190), rng.uniform(0, 180)) for _ in range(4)])
        add_strip(case, strip_rng)
        start = rng.uniform(1, 7)
        case.place(rng.uniform(0, 500), rng.uniform(0, 500), start, start + rng.uniform(0, 7), rng.random() ** 2, rng.randrange(4), pick(rng, 0, 1, rng.random()))
        case.axis(rng.choice((360, 720, 100, 0, 1e4)), rng.choice((0, 16)), rng.randrange(5), pick(rng, step, 1), interval(rng), rng.randrange(8),
                  bool(rng.randrange(2)))
        for _ in range(2):
            case.tip(rng.randrange(8), visible, rng.choice((-1, count, rng.randrange(count + 1), rng.randrange(count + 1))), bool(rng.randrange(2)),
                     rng.choice((0, 1.5e9, 12345.678, NAN)), bool(rng.randrange(2)), rng.randrange(5), rng.choice(("", "", "TON", "XTR", "USD")),
                     rng.choice((0, 1.5, .013, INF)), bool(rng.randrange(2)), bool(rng.randrange(2)), rng.choice(("", "Total")), bool(rng.randrange(2)))
        case.add("key", rng.randrange(8), num(*weights), num(left[0]), num(left[1]), "-", rng.choice(("-", 0, 5)))
        low = rng.choice((0., rng.uniform(-1e4, 1e4), rng.lognormvariate(0, 9), 1e300, -1e300, 5e-324))
        high = low + rng.choice((0, 1, abs(low) * rng.random(), rng.lognormvariate(0, 9)))
        case.scale((low, high), rng.choice((175, 350, 85, 0, -5, 1e4)), bool(rng.randrange(6) == 0), tuple(sorted((rng.uniform(-9, 9), rng.uniform(0, 5e3)))),
                   rng.choice((175, 60)), (bool(rng.randrange(4)), bool(rng.randrange(4))), pick(rng, None, tuple(sorted((low, rng.uniform(low, high))))),
                   rng.choice(("", "", "TON", "XTR")), pick(rng, None, None, rng.uniform(0, 9), 0, NAN))
        value = rng.choice((rng.uniform(-1e3, 1e3), rng.uniform(-1e13, 1e13), rng.lognormvariate(0, 20) * rng.choice((1, -1)), rng.randrange(2000) / 8,
                            rng.randrange(1 << 40) * .5 ** 10, struct.unpack("<d", rng.randbytes(8))[0]))
        case.add("number", num(value), num(rng.choice((1, rng.random(), rng.uniform(0, 1e4)))))
        case.add("range", num(rng.uniform(-.5, 1.5)), num(rng.uniform(-.5, 1.5)), num(rng.choice((.03, 0, 1, rng.random()))))
        case.add("ease", num(rng.uniform(-.2, 1.2)))
        case.add("origin", num(rng.uniform(0, 400)), num(rng.uniform(0, 300)), num(rng.uniform(0, 500)))
        case.add("page", rng.randrange(-2, count + 2), count, num(rng.random()))
        time, frames = 0., []
        for _ in range(rng.randrange(1, 4)):
            ids = [rng.choice("abcdef") for _ in range(rng.randrange(7))]
            time += rng.random()
            items = [token for _ in ids for token in (rng.choice((0, 1, 30, rng.randrange(1000), rng.randrange(1 << 50), int(9.2e18))), rng.randrange(3))]
            later = sorted(time + rng.random() * rng.choice((.1, 1)) for _ in range(rng.randrange(5)))
            frames += [len(ids), *map(text, ids), *items, num(time), rng.choice(("-", text(rng.choice("abcdef")))), num(*later)]
        counts = [token for turn in range(rng.randrange(2, 9)) for ids in [rng.sample("abcd", rng.randrange(5))]
                  for token in (len(ids), *map(text, ids), *(rng.randrange(1000) for _ in ids), *([num(turn * rng.random())] if turn else []))]
        case.add("recount", *counts)
        case.add("count", num(rng.choice((300, 100, 5))), num(rng.choice((200, 90, 0))), num(rng.choice((1, 3, 0))), *frames)
    return case


def execute(program, mode, lines, name, place=(None, None)):
    zone, language = place
    source, target = out / f"{name}.cases", out / f"{name}.results"
    source.write_text("".join(line + "\n" for line in lines), encoding="utf-8", newline="\n")
    environment, options = dict(env), []
    if zone:
        environment |= {"TZ": zone, "LC_ALL": f"{language}.UTF-8"}
        options = ["-AppleLocale", language, "-AppleLanguages", f"({language.replace('_', '-')})"] if sys.platform == "darwin" else []
    result = subprocess.run([program, *mode, source, target, *options], env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if result.returncode:
        return None
    return target.read_text(encoding="utf-8").split("\n")[:-1]


def first_stop(lines, name):
    low, high = 0, len(lines)
    while low < high:
        middle = (low + high) // 2
        low, high = (middle + 1, high) if execute(swift_program, ["--run"], lines[:middle + 1], name) is not None else (low, middle)
    return lines[low]


def shown(line):
    unpacked = re.sub(r"\bn([0-9a-f]*)\b", lambda match: "[" + ", ".join(map(repr, struct.unpack(f">{len(match[1]) // 16}d", bytes.fromhex(match[1])))) + "]", line)
    return re.sub(r"\bs([0-9a-f]*)\b", lambda match: repr(bytes.fromhex(match[1]).decode()), unpacked)


def fail(reason, context, line, expected="", actual=""):
    raise SystemExit("\n".join((reason, shown(context)[:4000], shown(line)[:2000], f"Swift: {expected[:3000]}", f"Rust:  {actual[:3000]}")))


def unpacked(token):
    return struct.unpack(f">{len(token) // 16}d", bytes.fromhex(token[1:]))


def prefix_end(values, belongs):
    low, high = 0, len(values)
    while low < high:
        middle = (low + high) // 2
        low, high = (middle + 1, high) if belongs(values[middle]) else (low, middle)
    return low


class SwiftBeforeTheSwitch:
    def __init__(self, data):
        _, x, count, *rest = data.split(" ")
        self.x, self.rows = unpacked(x), [unpacked(row) for row in rest[int(count):]]

    def short(self, weights, end, hidden=.001):
        return any(weight > hidden and len(row) < end for row, weight in zip(self.rows, [*weights, *[1] * len(self.rows)]))

    def stops_at(self, line):
        step, *tokens = line.split(" ")
        if step == "limits":
            return self.limits(*tokens)
        if step == "paths":
            return self.paths(*tokens)
        weights, start, end = unpacked(tokens[0]), int(tokens[1]), min(int(tokens[2]), len(self.x))
        return start < end and self.short(weights, end)

    def limits(self, kind, visible, weights, start, end, _):
        shown = [flag != "0" for flag in visible[1:]] + [True] * len(self.rows)
        active = [(row, weight) for row, weight in zip(self.rows, shown if weights == "-" else unpacked(weights)) if weight > .001]
        start, end = int(start), min(int(end), len(self.x))
        if int(kind) not in (STACKED_AREA, STACKED_BARS) or len(active) < 2 or start >= end or all(len(row) >= end for row, _ in active):
            return False
        last = (end - 1) // 64 * 64
        if end - start < 256 or any(len(row) <= max(256, last) for row, _ in active):
            return True

        def stacked(values):
            total = 0.
            for value, (_, weight) in zip(values, active):
                total += max(0, value) * weight
            return total

        highest = max(stacked(row[index] for row, _ in active) for index in range(start, last))
        return stacked(max(0, *row[last:last + 64]) for row, _ in active) > highest

    def window(self, lower, upper, bars):
        x, count = self.x, len(self.x)
        if count < 2:
            return 0, count
        step, mean = x[1] - x[0], (x[-1] - x[0]) / (count - 1)
        step = next((value for value in (step, mean) if 0 < value < INF), 1)
        first = x[0] - (step if bars else 0)
        span = x[-1] - first
        if not 0 < span < INF:
            return 0, count
        start = prefix_end(x, lambda value: value < first + lower * span)
        end = prefix_end(x, lambda value: value <= first + upper * span)
        start = max(0, min(count - 1, start - 1))
        return start, max(start + 1, min(count, end + 1))

    def paths(self, kind, *tokens):
        kind, weights = int(kind), unpacked(tokens[8 if tokens[7] == "-" else 9])
        few = len(weights) < len(self.rows)
        (width,), (_,), (scale,), (lower,), (upper,) = map(unpacked, tokens[:5])
        if not abs(width * scale) < 2 ** 63:
            return True
        if kind == PIE or not self.rows:
            return False
        start, end = self.window(lower, upper, kind in (BARS, STACKED_BARS, STEP))
        if kind in (STACKED_AREA, PERCENT):
            return start < end and self.short(weights, end) or few and end - start > 1
        is_thinned = end - start > max(8, math.ceil(width * scale))
        return few or kind in (BARS, STACKED_BARS) and start < end and self.short(weights, end, .001 if is_thinned else .005)


def check(batch, name):
    actual = execute(rust_program, [], batch.lines, f"rust-{name}")
    if actual is None or len(actual) != len(batch.lines):
        raise SystemExit(f"The Rust driver stopped in {name}")
    contexts, current = [], batch.lines[0]
    for line in batch.lines:
        current = line if line.startswith("data ") else current
        contexts.append(current)
    kept = [index for index, line in enumerate(actual) if not line.startswith("!")]
    refused = [index for index, line in enumerate(actual) if line.startswith("!")]
    lines, results = [batch.lines[index] for index in kept], [actual[index] for index in kept]
    tokens = sorted({token for line in results for token in re.findall(r"(?<= )[@#~]\S+|^[@#~]\S+", line)})
    places = [(zone, LANGUAGES[(index * 5 + turn) % len(LANGUAGES)]) for turn in range(4) for index, zone in enumerate(ZONES)] if batch.everywhere else [(None, None)]
    for place in places:
        expected = execute(swift_program, ["--run"], lines, f"swift-{name}", place)
        if expected is None:
            stop = first_stop(lines, f"swift-{name}")
            index = batch.lines.index(stop)
            fail("Swift stops, Rust does not", contexts[index], stop, "", actual[index])
        texts = dict(zip(tokens, execute(swift_program, ["--resolve"], tokens, f"text-{name}", place) if tokens else []))
        for index, old, new in zip(kept, expected, results, strict=True):
            new = " ".join(texts.get(token, token) for token in new.split(" "))
            if old != new:
                fail(f"Different results {place}", contexts[index], batch.lines[index], old, new)
    for index in refused:
        case = contexts[index], batch.lines[index]
        if not case[1].startswith(MOVED) and execute(swift_program, ["--run"], case, f"swift-{name}") is not None:
            fail("Rust refuses, Swift does not", *case, "", actual[index])
    charts = {}
    for index, line in enumerate(batch.lines):
        if line.startswith(MOVED):
            context = contexts[index]
            if context not in charts:
                charts = {context: SwiftBeforeTheSwitch(context)}
            stops, refuses = charts[context].stops_at(line), actual[index].startswith("!")
            if stops != refuses:
                fail(f"Swift before the switch (#4126) {'stops' if stops else 'answers'}, Rust {'refuses' if refuses else 'answers'}", context, line, "", actual[index])
    return len(kept) * len(places), len(refused), len(tokens) * len(places)


build()
size = 250
jobs = [("tested", tested), ("dated", dated)]
jobs += [(f"random{start}", lambda seed=start: randomized(seed, min(size, args.charts - seed))) for start in range(0, args.charts, size)]
with ThreadPoolExecutor(3) as pool:
    counts = list(pool.map(lambda job: check(job[1](), job[0]), jobs))
same, refused, texts = map(sum, zip(*counts))
print(f"{args.charts} random charts, {same} identical results, {texts} labels and dates, {refused} inputs refused where Swift stops, zero differences")
