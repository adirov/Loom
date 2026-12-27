import argparse
import io
import math
import os
import random
import struct
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare the poses, bounds, normals and morphs of Rust and Swift bit by bit.")
parser.add_argument("out", type=Path, help="directory for build products and inputs")
parser.add_argument("--models", type=int, default=6000, help="number of random models")
parser.add_argument("--first", type=int, default=0, help="number of the first random model")
parser.add_argument("--jobs", type=int, default=4)
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
swift_base = "d190a4e6e413d63fc66375c9331dc7fefa5fc6b2"
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
suffix = ".exe" if os.name == "nt" else ""
swift_program, rust_program = out / f"swift-reference{suffix}", out / f"target/release/examples/compare{suffix}"
BATCH = 100
LARGEST = struct.unpack("<f", struct.pack("<I", 0x7f7fffff))[0]
EXTREMES = [0.0, -0.0, 1e-45, -1e-40, 1e-20, 1e-7, 1e-6, 1.0, -1.0, 1e6, 1e9, -1e9, 1e19, -1e25, LARGEST, -LARGEST]


def build():
    folders = [f"Sources/{name}" for name in ("LoomPortableSIMD", "LoomSIMD", "LoomWireBytes", "LoomModelPayload", "Loom3D/Portable")]
    archive = subprocess.check_output(["git", "archive", swift_base, *folders], cwd=crate.parents[1])
    with tarfile.open(fileobj=io.BytesIO(archive)) as files:
        files.extractall(out / "reference", filter="data")
    sources = out / "reference/Sources"
    swiftc = os.environ.get("SWIFTC", "swiftc")
    flags = ["-O", "-wmo", "-swift-version", "5", "-package-name", "loom", "-I", out]
    if sys.platform == "darwin":
        found = subprocess.run(["xcrun", "--find", "swiftc"], check=True, capture_output=True, text=True).stdout.strip()
        flags += ["-Xlinker", "-rpath", "-Xlinker", Path(found).parents[1] / "lib/swift-6.2/macosx"]
    objects = []
    for module in [*([] if sys.platform == "darwin" else ["LoomPortableSIMD"]), "LoomSIMD", "LoomWireBytes", "LoomModelPayload"]:
        objects.append(out / f"{module}.o")
        subprocess.run([swiftc, *flags, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", module, "-emit-module-path",
                        out / f"{module}.swiftmodule", "-o", objects[-1], *sorted((sources / module).glob("*.swift"))], check=True)
    folder = sources / "Loom3D/Portable"
    asset = (folder / "ModelAsset3D.swift").read_text(encoding="utf-8")
    for line in ("import LoomCore\n", "import protocol LoomUI.LoomModelAssetSource\n"):
        asset = asset.replace(line, "")
    copy = out / "ModelAsset3D.swift"
    copy.write_text(asset.split("public enum ModelLibrary {")[0], encoding="utf-8", newline="\n")
    names = ("Math3D", "MorphPose3D", "MorphTargets3D")
    subprocess.run([swiftc, *flags, "-module-name", "reference", copy, *(folder / f"{name}.swift" for name in names),
                    crate / "reference/main.swift", *objects, "-o", swift_program], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "--offline", "-j", "4", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
                   check=True, env=env)


def words(*values):
    return struct.pack(f"<{len(values)}I", *(v & 0xffffffff for v in values))


def floats(values):
    return struct.pack(f"<{len(values)}f", *values)


def text(value):
    data = value.encode()
    return words(len(data)) + data


def bits(value):
    return "-" if value is None else f"{struct.unpack('<I', struct.pack('<f', value))[0]:x}"


def single(value):
    return struct.unpack("<f", struct.pack("<f", value))[0]


class Maker:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.wild = self.r.random() < 0.3

    def some(self, chance):
        return self.r.random() < chance

    def value(self, size=1.0, largest=LARGEST):
        if self.wild and self.some(0.08):
            return max(-largest, min(largest, self.r.choice(EXTREMES)))
        if self.some(0.1):
            return float(self.r.randrange(-2, 3))
        return self.r.uniform(-size, size)

    def rotation(self, near=None):
        if self.some(0.1):
            return self.r.choice([(0, 0, 0, 1), (0, 0, 0, -1), (1, 0, 0, 0), (0, -1, 0, 0), (0.5, 0.5, 0.5, 0.5), (-0.0, 0.0, -0.0, 1)])
        spread = self.r.choice([0.001, 0.02, 0.3, 2])
        q = [self.r.gauss(0, spread) + n for n in near] if near else [self.r.gauss(0, 1) for _ in range(4)]
        length = math.sqrt(sum(v * v for v in q)) or 1
        size = self.r.uniform(0.981, 1.019) if self.some(0.2) else 1
        return tuple(v / length * size for v in q) if length > 1e-3 else (0, 0, 0, 1)

    def joints(self, count):
        order = list(range(count))
        if self.some(0.4):
            self.r.shuffle(order)
        self.parents = [-1] * count
        for at, joint in enumerate(order[1:], 1):
            if not self.some(0.05):
                self.parents[joint] = order[max(0, at - self.r.choice([1, 1, 2, 5, 40]))]
        self.rotations = [self.rotation() for _ in range(count)]
        data = b""
        for i in range(count):
            scale = [1, 1, 1] if self.some(0.7) else [self.value(2) for _ in range(3)]
            matrix = [float(k % 5 == 0) for k in range(16)] if self.some(0.2) else [self.value(1) if k % 4 < 3 else float(k == 15) for k in range(16)]
            if self.some(0.05):
                matrix = [self.value(1) for _ in range(16)]
            data += text(f"j{i}") + words(self.parents[i]) + floats([self.value() for _ in range(3)] + list(self.rotations[i]) + scale + matrix)
        return data

    def times(self, duration):
        keys = self.r.choice([1, 2, 2, 3, 5, 9, 31])
        kind = self.r.randrange(4)
        if kind == 0:
            times = [duration * i / max(1, keys - 1) for i in range(keys)]
        else:
            times = sorted(self.r.uniform(0, duration) for _ in range(keys))
        if kind == 2:
            times = [self.r.choice(times) for _ in times]
        if kind == 3:
            times = [t + i * 5e-8 if self.some(0.5) else times[0] for i, t in enumerate(times)]
        return sorted(min(single(duration), single(t)) for t in times)

    def clip(self, name, joints):
        duration = self.r.choice([0, 1e-7, 1e-6, 0.4, 1, 1, 2.5, 600])
        self.durations[name] = duration
        tracks = [j for j in range(joints) if self.some(self.r.choice([1, 1, 0.5]))] if self.some(0.9) else []
        if self.some(0.3):
            self.r.shuffle(tracks)
        shared = self.times(duration)
        same = self.some(0.6)
        flags = self.r.choice([0, 0, 2, 7])
        data = text(name) + floats([duration]) + words(len(tracks), 0)
        for joint in tracks:
            times = shared if same or self.some(0.3) else self.times(duration)
            has = flags or self.r.randrange(1, 8)
            data += words(joint, len(times), has) + floats(times)
            if has & 1:
                data += floats([self.value() for _ in range(len(times) * 3)])
            if has & 2:
                near = self.rotations[joint]
                for _ in times:
                    near = self.rotation(near) if self.some(0.95) else self.rotation()
                    data += floats(near)
            if has & 4:
                data += floats([self.value(2) if self.some(0.5) else 1 for _ in range(len(times) * 3)])
        return data

    def mesh(self, joints, morphs):
        columns, rows = self.r.randrange(1, 6), self.r.randrange(1, 6)
        vertices = (columns + 1) * (rows + 1)
        size = self.r.choice([1, 1, 1, 1e-12, 1e-22, 3e5, 1e9]) if self.wild else 1
        place = lambda v: max(-1e9, min(1e9, v * size))
        positions = [v for y in range(rows + 1) for x in range(columns + 1) for v in (place(x), place(y * 1.5), place(self.value(0.3, 1)))]
        if self.some(0.2):
            for _ in range(vertices // 3):
                a, b = self.r.randrange(vertices), self.r.randrange(vertices)
                positions[a * 3:a * 3 + 3] = positions[b * 3:b * 3 + 3]
        if self.wild and self.some(0.3):
            positions = [self.value(1, 2e9 if self.some(0.02) else 1e9) for _ in positions]
        indices = []
        for y in range(rows):
            for x in range(columns):
                a, b, c, d = (y * (columns + 1) + x + k for k in (0, 1, columns + 1, columns + 2))
                indices += [a, b, c, b, d, c]
        if self.some(0.3):
            indices = [self.r.randrange(vertices) for _ in indices]
        targets = self.r.choice([1, 2, 3, 8, 64]) if morphs else 0
        flags = (1 if self.some(0.5) else 0) | (2 if self.some(0.5) else 0) | (4 if joints and self.some(0.8) else 0)
        flags |= (16 if self.some(0.2) else 0) | (32 if self.some(0.2) else 0) | (64 if targets else 0)
        data = words(vertices, len(indices) // 3, flags, -1) + floats(positions)
        if flags & 1:
            data += floats([0 if self.some(0.02) else self.value(1, 1e18) for _ in positions])
        if flags & 2:
            data += floats([self.value() for _ in range(vertices * 2)])
        if flags & 4:
            data += struct.pack(f"<{vertices * 4}H", *(self.r.randrange(joints) for _ in range(vertices * 4)))
            for _ in range(vertices):
                if self.some(0.3):
                    data += floats([1, 0, 0, 0])
                    continue
                parts = [self.r.random() + 0.01 if self.some(0.7) else 0 for _ in range(4)]
                parts[0] += 0.01
                total = sum(parts) * (self.r.uniform(0.985, 1.015) if self.some(0.1) else 1)
                data += floats([min(1.01, p / total) for p in parts])
        if flags & 16:
            data += floats([0 if self.some(0.3) else self.r.uniform(-30, 30) for _ in range(vertices * 2)])
        if flags & 32:
            data += self.r.randbytes(vertices * 4)
        if targets:
            rest = [self.r.choice([0, 0, 1, 0.1, -0.5]) for _ in range(targets)]
            data += words(targets) + floats(rest)
            for _ in range(targets):
                has = self.r.randrange(4) if flags & 1 else self.r.randrange(2)
                data += words(has)
                share = self.r.choice([0, 0.2, 0.9, 1])
                for flag in (1, 2):
                    if has & flag:
                        data += floats([self.value(0.3, 1e9) if self.some(share) else 0 for _ in range(vertices) for _ in range(3)])
        self.targets.append(targets)
        return data + words(*indices)

    def morph_clip(self, name):
        duration = self.r.choice([0, 0.4, 1, 2.5])
        self.durations[name] = max(duration, self.durations.get(name, 0))
        meshes = [i for i, targets in enumerate(self.targets) if targets]
        self.r.shuffle(meshes)
        meshes = meshes[:self.r.randrange(1, len(meshes) + 1)]
        data = text(name) + floats([duration]) + words(len(meshes))
        for mesh in meshes:
            times = self.times(duration)
            weights = [self.r.choice([0, 1, 0.1, -0.5, self.r.random(), self.r.uniform(-1000, 1000) if self.wild else 0.3]) for _ in range(len(times) * self.targets[mesh])]
            data += words(mesh, len(times)) + floats(times) + floats(weights)
        return data

    def model(self):
        joints = self.r.choice([0, 1, 2, 3, 5, 9, 17, 33, 70])
        clips = self.r.randrange(0, 5) if joints else 0
        meshes, morphs = self.r.randrange(1, 4), self.some(0.5)
        self.targets, self.durations = [], {}
        body = b"".join(self.mesh(joints, morphs and self.some(0.7)) for _ in range(meshes))
        self.count = joints
        body += self.joints(joints)
        body += b"".join(self.clip(f"c{i}", joints) for i in range(clips))
        if any(self.targets):
            names = [f"c{i}" for i in range(5) if self.some(0.6)] + [f"m{i}" for i in range(2) if self.some(0.4)]
            body += words(len(names)) + b"".join(self.morph_clip(name) for name in names)
        return words(0x334d4754, 3, 0, 0, meshes, joints, clips, 0) + body

    def name(self):
        return self.r.choice([*self.durations, *self.durations, "none"]) if self.durations else "none"

    def moment(self, name):
        duration = self.durations.get(name, 1)
        return self.r.choice([None, 0, duration, duration / 2, self.r.uniform(-2, 2) * duration, self.r.uniform(0, 1) * duration, math.nan, math.inf, 1e30])

    def weight(self):
        return self.r.choice([0, 1, 0.5, 1e-7, 2, -1, math.nan, self.r.random(), self.r.random(), self.r.random()])

    def steps(self):
        lines = []
        for _ in range(self.r.randrange(4, 14)):
            for _ in range(self.r.randrange(1, 4)):
                kind = self.r.randrange(12)
                if kind < 4:
                    name = self.name()
                    blend, speed = self.r.choice([0, 0.3, 1, 5, 20, 1e-5, -1, math.nan]), self.r.choice([None, None, 1, -1, 0, 0.7, 50, math.inf])
                    lines.append(f"play {name} {int(self.some(0.7))} {bits(blend)} {bits(speed)} {bits(self.moment(name))}")
                elif kind < 7:
                    layers = []
                    for _ in range(self.r.choice([0, 1, 2, 4, 4, 6])):
                        joint = self.r.choice(["-", "-", "none", *(f"j{self.r.randrange(self.count)}" for _ in range(4) if self.count)])
                        layers.append(f"{self.name()} {bits(self.weight())} {joint} {int(self.some(0.4))} {int(self.some(0.7))} {int(self.some(0.4))}")
                    lines.append(" ".join(["layers", *layers]))
                elif kind == 7:
                    lines.append(f"walk {self.r.randrange(-1, 8)} {bits(self.weight())}")
                elif kind == 8:
                    lines.append(f"speed {bits(self.r.choice([0, 1, -1, 2.5, 100, math.nan]))}")
                elif kind == 9:
                    lines.append(f"time {bits(self.moment(self.name()) or 0)}")
                elif kind == 10 and self.some(0.3):
                    lines.append("stop")
            for _ in range(self.r.randrange(4)):
                lines.append(f"advance {bits(self.r.choice([1 / 60, 1 / 60, 1 / 120, 0.1, 0.35, 0, 7, -1, 1e30 if self.wild else 1 / 60, LARGEST if self.wild else 0.2]))}")
            lines += ["pose", f"bounds {self.r.randrange(8) if self.some(0.3) else 0}"]
            if any(self.targets) or self.some(0.1):
                lines.append("morph")
        return "\n".join(lines)


def check_replies(cases, lines, language):
    seen = {name: set() for name in cases}
    for line in lines:
        fields = line.split()
        if len(fields) == 2 and fields[1] == "refused":
            name, label = fields
        elif len(fields) >= 4 and fields[-2].isdigit() and 0 < len(fields[-1]) <= 16 and all(c in "0123456789abcdef" for c in fields[-1]):
            name, label = fields[0], " ".join(fields[1:-2])
            if label == "refused":
                raise SystemExit(f"{language}: invalid refusal for {name}")
        else:
            raise SystemExit(f"{language}: invalid reply {line!r}")
        if name not in seen:
            raise SystemExit(f"{language}: unexpected model {name}")
        if label in seen[name]:
            raise SystemExit(f"{language}: duplicate reply {name} {label}")
        seen[name].add(label)
    for name, (payload, encoded_steps) in cases.items():
        labels = seen[name]
        if labels == {"refused"}:
            continue
        if "refused" in labels:
            raise SystemExit(f"{language}: refusal mixed with replies for {name}")
        mesh_count, joint_count = struct.unpack_from("<II", payload, 16)
        required = {"bounds", "clips", *(f"submesh{i}" for i in range(mesh_count))}
        optional = {f"part{i}" for i in range(joint_count)}
        for at, step in enumerate(encoded_steps.decode().splitlines()):
            operation = step.split()[0]
            prefix = f"{at} {operation}"
            required.add(f"{prefix} state")
            if operation in ("pose", "bounds"):
                required.add(prefix)
            elif operation == "morph":
                required.update(f"{prefix}{i}" for i in range(mesh_count))
        missing = required - labels
        if missing:
            raise SystemExit(f"{language}: incomplete replies for {name}: missing {', '.join(sorted(missing))}")
        extra = labels - required - optional
        if extra:
            raise SystemExit(f"{language}: unexpected replies for {name}: {', '.join(sorted(extra))}")


def run(batch):
    path = out / f"batch{batch}.bin"
    first = args.first + batch * BATCH
    makers = {f"r{seed}": Maker(seed) for seed in range(first, min(first + BATCH, args.first + args.models))}
    cases = {name: (maker.model(), maker.steps().encode()) for name, maker in makers.items()}
    path.write_bytes(b"".join(words(len(part)) + part for name, case in cases.items() for part in (name.encode(), *case)))
    results = []
    for program, language in ((swift_program, "swift"), (rust_program, "rust")):
        subprocess.run([program, path], check=True)
        result = Path(f"{path}.{language}.txt")
        lines = result.read_text(encoding="utf-8").splitlines()
        check_replies(cases, lines, language)
        results.append(lines)
        result.unlink()
    swift, rust = results
    wrong = [pair for pair in zip(swift, rust) if pair[0] != pair[1]]
    if not wrong and len(swift) == len(rust):
        path.unlink()
        return len(swift), sum(line.endswith(" refused") for line in swift), sum(int(line.split()[-2]) for line in swift if not line.endswith(" refused"))
    raise SystemExit(f"{len(wrong)} differences in {path}, {len(swift)} and {len(rust)} results\n" + "\n".join(f"Swift {a}\nRust  {b}" for a, b in wrong[:6]))


build()
with ThreadPoolExecutor(args.jobs) as pool:
    totals = [sum(column) for column in zip(*pool.map(run, range(math.ceil(args.models / BATCH))))]
print(f"{args.models} random models, {totals[0]} identical results with {totals[2]} numbers, {totals[1]} models refused, zero differences")
