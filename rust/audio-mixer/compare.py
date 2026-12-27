import argparse
import math
import os
import random
import struct
import subprocess
import sys
from pathlib import Path

from sample_frames import sample_frames

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bridge"))
import swift_bridge

parser = argparse.ArgumentParser(description="Compare the samples of the Rust and the Swift sound mixer bit by bit.")
parser.add_argument("out", type=Path, help="directory for build products and the Swift reference driver")
parser.add_argument("--scripts", type=int, default=400, help="random scripts of commands to play")
parser.add_argument("--seed", type=int, default=3963, help="seed of the first random script")
parser.add_argument("--built", action="store_true", help="use the programs that an earlier run left in the directory")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
LAST_SWIFT = "e60160bcf1af3fe880f5838c24444ab6b7b8f9ec"

STUBS = {
    "LoomCore": "public enum LoomTrust: Hashable { case untrusted, user, app }\n",
    "LoomUI": """public struct LoomAudioListener: Equatable {
    public var position: SIMD3<Float>
    public var forward: SIMD3<Float>
    public var up: SIMD3<Float>

    public init(position: SIMD3<Float>, forward: SIMD3<Float>, up: SIMD3<Float>) {
        (self.position, self.forward, self.up) = (position, forward, up)
    }
}
""",
}
DRIVER = r"""import Foundation
import LoomAudioPayload
import LoomSIMD
import LoomUI

final class LoomAudioEngine {
    static let sampleRate = LoomAudioClip.outputRate
}

final class Device: LoomAudioDevice {
    var isRendering: Bool { true }
    func start() -> Bool { true }
    func pause() {}
}

final class Timers: LoomAudioScheduling {
    var waiting: [() -> Void] = []

    func schedule(after seconds: Double, _ work: @escaping () -> Void) -> () -> Void {
        waiting.append(work)
        return {}
    }

    func schedule(every seconds: Double, _ work: @escaping () -> Void) -> () -> Void { {} }
    func main(_ work: @escaping () -> Void) { work() }

    func fire() {
        let due = waiting
        waiting = []
        for work in due { work() }
    }
}

struct Fields {
    var parts: ArraySlice<Substring>

    var isEmpty: Bool { parts.isEmpty }
    mutating func text() -> String { String(parts.removeFirst()) }
    mutating func number() -> Int { Int(text())! }
    mutating func flag() -> Bool { text() == "1" }
    mutating func float() -> Float { Float(bitPattern: UInt32(text(), radix: 16)!) }
    mutating func double() -> Double { Double(bitPattern: UInt64(text(), radix: 16)!) }
    mutating func point() -> SIMD3<Float> { SIMD3(float(), float(), float()) }
    mutating func listener() -> LoomAudioListener { LoomAudioListener(position: point(), forward: point(), up: point()) }

    mutating func samples() -> [Float] {
        func digit(_ byte: UInt8) -> UInt32 { UInt32(byte > 57 ? byte - 87 : byte - 48) }
        let bytes = Array(parts.removeFirst().utf8)
        return stride(from: 0, to: bytes.count, by: 8).map { start in
            Float(bitPattern: (0..<8).reduce(0) { $0 << 4 | digit(bytes[start + $1]) }.byteSwapped)
        }
    }
}

let timers = Timers()
LoomAudioTimers.shared = timers
LoomAudioMixer.makeDevice = { _ in Device() }
var mixer = LoomAudioMixer(offline: false)
_ = mixer.start()
var clips: [Int: LoomAudioClip] = [:], graphs: [Int: LoomAudioGraph] = [:], players: [Int: LoomAudioPlayer] = [:]
var output: [Float] = []

func write(_ samples: [Float]) {
    let bits = samples.map { ($0.isNaN ? 0x7fc0_0000 : $0.bitPattern).littleEndian }
    var data = withUnsafeBytes(of: UInt32(bits.count * 4).littleEndian) { Data($0) }
    bits.withUnsafeBytes { data.append(contentsOf: $0) }
    FileHandle.standardOutput.write(data)
}

while let line = readLine() {
    var fields = Fields(parts: line.split(separator: " ")[...])
    let command = fields.text()
    switch command {
    case "new":
        (clips, graphs, players) = ([:], [:], [:])
        timers.waiting = []
        mixer = LoomAudioMixer(offline: false)
        _ = mixer.start()
    case "clip":
        let (id, channels, rate, samples) = (fields.number(), fields.number(), fields.number(), fields.samples())
        clips[id] = try! LoomAudioClip(name: "\(id)", payload: LoomAudioPayload(sampleRate: rate, channels: channels,
                                                                               frames: samples.count / channels, samples: samples))
    case "graph": graphs[fields.number()] = mixer.makeGraph()
    case "attach": graphs[fields.number()]!.attach()
    case "detach": graphs[fields.number()]!.detach()
    case "volumes": graphs[fields.number()]!.setVolumes(master: fields.float(), effects: fields.float(), music: fields.float())
    case "distance": graphs[fields.number()]!.setDistance(maximum: fields.float(), rolloff: fields.float())
    case "listener": graphs[fields.number()]!.setListener(fields.listener())
    case "player":
        let (id, graph) = (fields.number(), graphs[fields.number()]!)
        players[id] = graph.makePlayer(["stereo": .stereo, "spatial": .spatial, "music": .music][fields.text()]!)
    case "load": players[fields.number()]!.load(clips[fields.number()]!, loop: fields.flag(), from: fields.double())
    case "play": players[fields.number()]!.play()
    case "pause": players[fields.number()]!.pause()
    case "stop": players[fields.number()]!.stop()
    case "volume": players[fields.number()]!.volume = fields.float()
    case "pan": players[fields.number()]!.pan = fields.float()
    case "rate": players[fields.number()]!.rate = fields.float()
    case "position": players[fields.number()]!.position = fields.point()
    case "binaural": players[fields.number()]!.usesHRTF = fields.flag()
    case "interrupt", "halt":
        mixer.pause()
        if command == "halt" { timers.fire() }
        _ = mixer.start()
    case "render":
        let count = fields.number() * 2
        if output.count != count { output = [Float](repeating: 0, count: count) }
        mixer.render(into: &output)
        write(output)
    case "synth":
        let clip = LoomAudioSynth.make("builtin:" + fields.text())!
        write((0..<clip.channels).flatMap { clip.samples(channel: $0) })
    case "filter":
        let filter = LoomAudioPace(fields.double(), rate: fields.float()).filter
        write([Float(filter.number), Float(filter.half)] + filter.rows.flatMap { row in (0..<16).map { row[$0] } })
    case "bearing":
        let bearing = LoomAudioBearing(to: fields.point(), from: fields.listener())
        write([bearing.left.x, bearing.left.y, bearing.right.x, bearing.right.y, bearing.rear, bearing.distance])
    case "placement":
        let pan = fields.float(), offset = fields.flag() ? fields.point() : nil
        let placement = LoomAudioPlacement(pan: pan, offset: offset, range: fields.float(), rolloff: fields.float()), listener = fields.listener()
        let point = placement.point(around: listener.position, forward: listener.forward, up: listener.up)
        write([placement.pan, placement.attenuation, point.x, point.y, point.z])
    case "head":
        var head = LoomAudioReadHead(frames: fields.number(), rate: fields.number(), loop: fields.flag(), from: fields.double())
        var seen = [Float(head.cursor)]
        while !fields.isEmpty {
            let (step, count) = (fields.text(), fields.number())
            switch step {
            case "take":
                let part = head.take(count) ?? 0..<0
                seen += [Float(part.lowerBound), Float(part.upperBound)]
            case "pass": head.pass(count)
            default: head.back(count)
            }
            seen.append(Float(head.cursor))
        }
        write(seen)
    default: fatalError(command)
    }
}
"""


def git(*arguments):
    return subprocess.run(["git", *arguments], cwd=crate, encoding="utf-8", capture_output=True, check=True).stdout


def last_swift(folder, names=None):
    tree, copies = f"{LAST_SWIFT}:Sources/{folder}", []
    for name in names or git("ls-tree", "--full-tree", "--name-only", tree).splitlines():
        copies.append(out / "swift" / folder / name)
        copies[-1].parent.mkdir(parents=True, exist_ok=True)
        copies[-1].write_text(git("show", f"{tree}/{name}"), encoding="utf-8")
    return copies


def build():
    swiftc = os.environ.get("SWIFTC", "swiftc")
    suffix = ".obj" if os.name == "nt" else ".o"
    program = ".exe" if os.name == "nt" else ""
    target = out / "target"
    programs = out / ("swift-reference" + program), target / "release" / "examples" / ("compare" + program)
    if args.built:
        return programs
    flags = ["-O", "-wmo", "-j", "6", "-module-cache-path", str(out / "modules"), "-I", str(out), *swift_bridge.include(target)]
    objects = swift_bridge.build(target, [swiftc, *flags])

    def module(name, inputs, *extra):
        objects.append(out / (name + suffix))
        subprocess.run([swiftc, *flags, *extra, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", name,
                        "-emit-module-path", out / (name + ".swiftmodule"), *inputs, "-o", objects[-1]], check=True, cwd=out)

    exported = out / "LoomSIMD.swift"
    exported.write_text("@_exported import LoomPortableSIMD\n")
    for name in ("LoomWireBytes", "LoomPortableSIMD", "LoomSIMD", "LoomAudioPayload"):
        module(name, [exported if path.name == exported.name else path for path in last_swift(name)], "-package-name", "Loom")
    for name, text in STUBS.items():
        stub = out / (name + ".swift")
        stub.write_text(text)
        module(name, [stub])
    main = out / "main.swift"
    main.write_text(DRIVER)
    parts = ("Mixer", "Resampler", "Binaural", "Synth", "Placement", "StreamPlan", "Clip", "Playback", "Timers")
    audio = last_swift("LoomAudio/Portable", [f"Audio{name}.swift" for name in parts])
    subprocess.run([swiftc, *flags, "-module-name", "LoomAudio", *audio, main, *objects, "-o", programs[0]], check=True, cwd=out)
    subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(target)), check=True)
    return programs


def single(value):
    try:
        return struct.pack(">f", value).hex()
    except OverflowError:
        return struct.pack(">f", math.copysign(math.inf, value)).hex()


def double(value):
    return struct.pack(">d", value).hex()


def point(values):
    return " ".join(map(single, values))


AHEAD = (0, 0, 0, 0, 0, -1, 0, 1, 0)
RATES = (8000, 11025, 16000, 22050, 32000, 44100, 44100, 47999, 48000, 48000, 48000, 48001, 88200, 96000, 192000, 768000)
LENGTHS = (1, 2, 3, 7, 64, 100, 159, 160, 161, 479, 480, 512, 1000, 1951, 1952, 1953, 2111, 2112, 2113, 3904, 5000, 24000)
SPEEDS = (0, 0.25, 0.5, 0.75, 0.9999, 1, 1, 1.0027, 1.003, 1.0884354, 1.25, 1.5, 2, 3, 4.7, 8, 15.99, 16)
STRANGE = (math.nan, math.inf, -math.inf, -0.0, 1e-45, -1e-45, 1e-38, 3.4e38, -3.4e38, 1e20, -1e-20, -1, 100)


class Script:
    def __init__(self, seed, strange):
        self.random = random.Random(seed)
        self.strange = strange
        self.lines = ["new"]
        self.clips = []
        self.players = []
        self.graphs = 0
        self.made = 0
        self.rates = self.random.choice((RATES, RATES, (48000,), (24000, 48000, 96000)))
        self.speeds = self.random.choice((SPEEDS, SPEEDS, (1, 1, 2, 3, 4, 8, 16), (0.5, 1, 2)))

    def add(self, *parts):
        self.lines.append(" ".join(map(str, parts)))

    def value(self, low, high):
        if self.random.random() < self.strange:
            return self.random.choice(STRANGE)
        return self.random.uniform(low, high)

    def clip(self):
        pick = self.random
        rate, channels, frames = pick.choice(self.rates), pick.choice((1, 1, 2)), pick.choice(LENGTHS)
        shape = pick.randrange(4)
        turn, size = pick.uniform(0.001, 3), pick.choice((0.05, 0.3, 1, 4))
        samples = []
        for index in range(frames * channels):
            if shape == 0:
                samples.append(size * math.sin(index * turn))
            elif shape == 1:
                samples.append(pick.uniform(-size, size))
            elif shape == 2:
                samples.append(size if index % 97 < 48 else -size)
            else:
                samples.append(size if index % 331 == 0 else 0)
            if pick.random() < self.strange * 0.001:
                samples[-1] = pick.choice((math.nan, math.inf, -math.inf, 3.4e38, 1e-40))
        packed = struct.pack(f"<{len(samples)}f", *samples).hex()
        self.add("clip", len(self.clips), channels, rate, packed)
        self.clips.append(frames / rate)

    def graph(self):
        self.add("graph", self.graphs)
        self.add("attach", self.graphs)
        self.graphs += 1

    def player(self):
        kind = self.random.choice(("stereo", "spatial", "spatial", "spatial", "music"))
        self.add("player", self.made, self.random.randrange(self.graphs), kind)
        self.players.append(self.made)
        self.made += 1
        if self.random.random() < 0.5:
            self.add("binaural", self.players[-1], 1)
        self.place(self.players[-1])
        self.start(self.players[-1])

    def start(self, player):
        pick = self.random
        clip = pick.randrange(len(self.clips))
        offset = pick.choice((0, 0, 0, pick.uniform(0, self.clips[clip]), self.clips[clip], self.clips[clip] * 2, -1))
        self.add("load", player, clip, pick.randrange(2), double(offset))
        if pick.random() < 0.95:
            self.add("play", player)

    def place(self, player):
        self.add("position", player, point(self.value(-20, 20) for _ in range(3)))

    def listener(self):
        if self.random.random() < 0.3:
            values = [self.value(-3, 3) for _ in range(9)]
        else:
            angle = self.random.uniform(0, math.tau)
            values = [self.random.uniform(-5, 5) for _ in range(3)] + [math.sin(angle), 0, -math.cos(angle), 0, 1, 0]
        self.add("listener", self.random.randrange(self.graphs), point(values))

    def change(self):
        pick = self.random
        player, what = pick.choice(self.players), pick.randrange(100)
        if what < 18:
            self.place(player)
        elif what < 30:
            self.start(player)
        elif what < 38:
            self.add("pause", player)
        elif what < 50:
            self.add("play", player)
        elif what < 54:
            self.add("stop", player)
        elif what < 62:
            self.add("volume", player, single(self.value(0, 1)))
        elif what < 68:
            self.add("pan", player, single(self.value(-1.5, 1.5)))
        elif what < 82:
            self.add("rate", player, single(self.value(0, 4) if pick.random() < 0.2 else pick.choice(self.speeds)))
        elif what < 87:
            self.add("binaural", player, pick.randrange(2))
        elif what < 91:
            self.listener()
        elif what < 93:
            self.add("volumes", pick.randrange(self.graphs), point(self.value(0, 1) for _ in range(3)))
        elif what < 95:
            self.add("distance", pick.randrange(self.graphs), point((self.value(1, 100), self.value(0, 2))))
        elif what < 96:
            self.add(pick.choice(("interrupt", "halt")))
        elif what < 98:
            self.player()
        elif what < 99 and self.graphs < 4:
            self.graph()

    def turn(self, buffers):
        pick = self.random
        for _ in range(2):
            self.clip()
        self.graph()
        for player in range(pick.choice((1, 2, 5, 9))):
            self.add("player", player, 0, "spatial")
            self.players.append(player)
            self.start(player)
        for _ in range(buffers):
            for _ in range(pick.choice((0, 1, 1, 2, 4))):
                player, what = pick.choice(self.players), pick.randrange(16)
                if what < 6:
                    self.add("binaural", player, pick.randrange(2))
                elif what < 10:
                    self.add("volume", player, single(pick.choice((0, 0, 0.5, 1, math.nan, math.inf))))
                elif what < 13:
                    self.add("position", player, point(pick.choice(((3, 0, 0), (-1, 0, 2), (0, 0, 0), (0, 0, -50)))))
                else:
                    self.add(*pick.choice((("pause", player), ("play", player), ("play", player), ("interrupt",))))
            self.add("render", pick.choice((64, 100, 255, 256, 257, 480, 480, 512, 1500)))
        return self.lines

    def play(self, buffers):
        pick = self.random
        for _ in range(pick.randrange(1, 7)):
            self.clip()
        self.graph()
        for _ in range(pick.choice((1, 1, 2, 4, 9, 20))):
            self.player()
        busy = pick.choice((0, 0.3, 1, 4, 9))
        size = pick.choice((480, 480, 480, 0, 0, 512, 1024, 37, 100))
        for _ in range(buffers):
            while pick.random() < busy / (busy + 1):
                self.change()
            self.add("render", size or pick.choice((0, 1, 2, 3, 63, 64, 65, 255, 256, 257, 480, 511, 512, 513, 700, 1500)))
        return self.lines


def computing(pick):
    listener = point(AHEAD)
    for name in ("blip", "coin", "jump", "hit", "laser", "explosion", "powerup", "step", "engine", "hum", "music1", "music2"):
        yield f"synth {name}"
    for number in range(33):
        yield f"filter {double(2 ** (number / 8))} {single(1)}"
    for ratio in (0.1, 1.0027, 1.00271, 1.5, 15.99, 17, 1e9):
        for rate in (-1, 0, 0.5, 1, 1.7, 40, math.nan, math.inf):
            yield f"filter {double(ratio)} {single(rate)}"

    def value(size):
        return pick.choice(STRANGE) if pick.random() < 0.05 else pick.uniform(-size, size)

    for _ in range(20000):
        size = 10 ** pick.uniform(-6, 6)
        view = listener if pick.random() < 0.5 else point(value(2) for _ in range(9))
        yield f"bearing {point(value(size) for _ in range(3))} {view}"
        offset = f"1 {point(value(size) for _ in range(3))}" if pick.random() < 0.9 else "0"
        yield f"placement {single(value(1.2))} {offset} {single(value(size * 2))} {single(pick.choice((1, 0.5, 2, value(3))))} {view}"
    for _ in range(4000):
        frames, rate, loops = pick.choice(LENGTHS), pick.choice(RATES), pick.randrange(2)
        steps = [f"take {pick.randrange(3000)}" for _ in range(6)] + [f"back {pick.randrange(frames + 1)}"]
        steps += [f"pass {pick.randrange(3000)}" for _ in range(3) if loops]
        pick.shuffle(steps)
        yield f"head {frames} {rate} {loops} {double(pick.uniform(-1, 2) * frames / rate)} {' '.join(steps)}"


def pauses():
    for frames in (1, 2, 1952):
        samples = struct.pack(f"<{frames}f", *(math.sin(index * 1.7 + 1) for index in range(frames))).hex()
        for first in range(1948, 1954):
            for second in range(4):
                yield from ("new", "graph 0", "attach 0", f"clip 0 1 48000 {samples}", "player 0 0 spatial", f"load 0 0 1 {double(0)}", "play 0",
                            f"render {first}", f"render {second}", "pause 0", f"rate 0 {single(0.75)}", "play 0", "render 9")


def answers(program, lines):
    data = subprocess.run([program], input="\n".join(lines).encode(), stdout=subprocess.PIPE, check=True).stdout
    return sample_frames(data, program)


def compare(name, lines):
    old, new = answers(reference, lines), answers(crated, lines)
    asked = [index for index, line in enumerate(lines)
             if line.split(" ", 1)[0] in ("render", "synth", "filter", "bearing", "placement", "head")]
    if not len(old) == len(new) == len(asked):
        raise SystemExit(f"{name}: {len(asked)} answers expected, Swift gave {len(old)}, Rust {len(new)}")
    for index, first, second in zip(asked, old, new):
        if first == second:
            continue
        (out / "difference.txt").write_text("\n".join(lines[:index + 1]) + "\n")
        size = min(len(first), len(second)) // 4
        swift, rust = (struct.unpack(f"<{size}f", part[:size * 4]) for part in (first, second))
        places = [place for place in range(size) if first[place * 4:place * 4 + 4] != second[place * 4:place * 4 + 4]]
        largest = max((abs(swift[place] - rust[place]) for place in places), default=0)
        start = places[0] if places else size
        raise SystemExit(f"{name}: line {index + 1} ({lines[index][:60]}) differs in {len(places)} of {size} values, first at {start}, "
                         f"by at most {largest}: Swift {swift[start:start + 4]}, Rust {rust[start:start + 4]}; see {out / 'difference.txt'}")
    return old


reference, crated = build()
computed = compare("computing", list(computing(random.Random(args.seed))))
print(f"{len(computed)} sounds, tables, bearings, placements and plans, {sum(map(len, computed)) // 4} values: the same bits")
paused = list(pauses())
values = sum(map(len, compare("pauses", paused))) // 4
print(f"{paused.count('new')} sounds that pause where the window ends, {values} samples: the same bits")
samples = heard = full = 0
for number in range(args.scripts):
    strange = (0, 0, 0.02, 0.2)[number % 4]
    script = Script(args.seed + number, strange)
    script = script.turn(200) if number % 5 == 4 else script.play(120)
    for answer in compare(f"script {args.seed + number}", script):
        values = struct.unpack(f"<{len(answer) // 4}f", answer)
        samples += len(values)
        heard += sum(value != 0 for value in values)
        full += sum(abs(value) == 1 for value in values)
print(f"{args.scripts} scripts, {samples} samples, {heard} of them not silent, {full} at the limit: the same bits")
