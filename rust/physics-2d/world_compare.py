import argparse
import subprocess
import sys
from pathlib import Path
from struct import unpack_from

sys.dont_write_bytecode = True

from build_reference import build_world
from world_random import mixed
from world_scenes import scenes
from world_script import Op


HEADER = "bodyCount awakeCount contactCount jointCount stepCount sleeping touching onePoint bundles bundleLanes".split()
BODY = """
    id type userData shapeCount position.x position.y angle center.x center.y velocity.x velocity.y
    angularVelocity awake rotation.x rotation.y mass inertia
""".split()
POINT = "id anchorA.x anchorA.y anchorB.x anchorB.y separation normalImpulse tangentImpulse maxNormalImpulse".split()
CONTACT = "shapeA shapeB bodyA bodyB flags color pointCount normal.x normal.y".split()
CONTACT += [f"p{i}.{field}" for i in range(2) for field in POINT]
JOINT = """
    id type bodyA bodyB impulse reaction.x reaction.y linearImpulse.x linearImpulse.y
    angularImpulse springImpulse motorImpulse lowerImpulse upperImpulse
""".split()
EVENT = "shapeA shapeB bodyA bodyB point.x point.y speed impulse".split()
IMPULSE = "bodyA bodyB impulse".split()
FIELDS = {
    Op.BODY: ["id"],
    Op.SHAPE: ["id", "body", "sensor", "userData"],
    Op.JOINT: ["id"],
    Op.GROUND: ["id"],
    Op.DESTROY_BODY: ["alive"],
    Op.DESTROY_SHAPE_OWNER: ["owner"],
    Op.DESTROY_JOINT: ["alive"],
    Op.POINT: ["body"],
    Op.RAY: "hit shape body point.x point.y normal.x normal.y fraction".split(),
    Op.CAST: "hit body fraction".split(),
    Op.BOX_CAST: "hit fraction normal.x normal.y body velocity.x velocity.y oneWay".split(),
    Op.INTERPOLATE: "position.x position.y rotation.x rotation.y".split(),
}


def word(record, index):
    if index >= len(record) // 4:
        raise ValueError(f"missing word {index}")
    return unpack_from("<I", record, index * 4)[0]


def snapshot(record, names, index=None):
    if len(record) < len(HEADER) * 4:
        raise ValueError("missing snapshot header")
    bodies, _, contacts, joints = unpack_from("<4I", record)
    offset = len(HEADER)
    if index is not None and index < offset:
        return HEADER[index]
    groups = (
        ("body", bodies, BODY), ("contact", contacts, CONTACT), ("joint", joints, JOINT),
        ("begin", None, EVENT), ("end", None, EVENT), ("sensorBegin", None, EVENT),
        ("sensorEnd", None, EVENT), ("contactImpulse", None, IMPULSE),
    )
    for name, count, fields in groups:
        if count is None:
            if index == offset:
                return name + ".count"
            count = word(record, offset)
            offset += 1
        end = offset + count * len(fields)
        if index is not None and offset <= index < end:
            row, field = divmod(index - offset, len(fields))
            start = offset + row * len(fields)
            if name == "body":
                slot = word(record, start)
                target = f"body[{slot}] ({names.get(slot, 'implicit ground')})"
            elif name == "joint":
                target = f"joint[{word(record, start)}]"
            else:
                first = start if name == "contactImpulse" else start + 2
                target = f"{name}[{row}] (bodies {word(record, first)}, {word(record, first + 1)})"
            return f"{target}.{fields[field]}"
        offset = end
    if offset * 4 != len(record):
        raise ValueError(f"expected {offset} snapshot words, got {len(record) // 4}")
    return "recordLength"


def describe(op, record, names, index=None):
    if op in (Op.STEP, Op.SNAPSHOT):
        return snapshot(record, names, index)
    if op == Op.REGION:
        expected = 1 + word(record, 0)
        label = "count" if not index else f"body[{index - 1}]"
    else:
        fields = FIELDS.get(op, ())
        expected = len(fields)
        if op in (Op.RAY, Op.CAST, Op.BOX_CAST) and word(record, 0) == 0:
            expected = 1
        label = fields[index] if index is not None and index < expected else "recordLength"
    if expected * 4 != len(record):
        raise ValueError(f"expected {expected} words, got {len(record) // 4}")
    return label


def take(data, offset, language):
    if offset + 4 > len(data):
        raise ValueError(f"{language} record missing")
    size = unpack_from("<I", data, offset)[0]
    end = offset + 4 + size * 4
    if end > len(data):
        raise ValueError(f"{language} record truncated")
    return data[offset + 4:end], end


def check(scene, swift, rust=None):
    offset = 0
    names = {}
    for number, cmd in enumerate(scene.commands):
        try:
            ref, end = take(swift, offset, "Swift")
            describe(cmd.op, ref, names)
            if rust is not None:
                new, _ = take(rust, offset, "Rust")
                if ref != new:
                    for i in range(min(len(ref), len(new)) // 4):
                        a, b = word(ref, i), word(new, i)
                        if a != b:
                            field = describe(cmd.op, ref, names, i)
                            raise ValueError(f"{field} (word {i}): Swift 0x{a:08x}, Rust 0x{b:08x}")
                    raise ValueError(f"recordLength: Swift {len(ref)}, Rust {len(new)} bytes")
            if cmd.op in (Op.BODY, Op.GROUND):
                slot = word(ref, 0)
                if slot != 0xffffffff:
                    names[slot] = cmd.label.split(" ", 1)[1]
            offset = end
        except ValueError as error:
            context = f"scene {scene.name}, step {cmd.step}, command {number} {cmd.label}"
            raise ValueError(f"{context}, field {error}") from error
    if offset != len(swift) or (rust is not None and offset != len(rust)):
        raise ValueError(f"scene {scene.name}, step {scene.number}, field recordCount: trailing output")
    return offset // 4 - len(scene.commands)


def replay(program, source, target):
    subprocess.run([program, source, target], cwd=source.parent, check=True, timeout=60)
    return target.read_bytes()


def main():
    parser = argparse.ArgumentParser(description="Generate or replay the Loom 2D world comparison scripts.")
    parser.add_argument("out", type=Path)
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--scene", action="append", help="select a named scene, repeatable")
    parser.add_argument("--random", type=int, default=0, metavar="COUNT", help="add COUNT random scenes")
    parser.add_argument("--seed", type=int, default=1000, help="seed of the first random scene")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--generate-only", action="store_true", help="write scripts without invoking either driver")
    mode.add_argument("--rust", type=Path, help="compare a Rust replay executable against Swift")
    args = parser.parse_args()
    out = args.out.resolve()
    folder = out / f"world-{args.workers}"
    folder.mkdir(parents=True, exist_ok=True)
    extra = (mixed(args.workers, seed) for seed in range(args.seed, args.seed + args.random))
    scripts = {s.name: s for s in (*scenes(args.workers), *extra)}
    if args.scene:
        for name in args.scene:
            if name not in scripts:
                parser.error(f"unknown scene {name}")
        scripts = {name: scripts[name] for name in args.scene}
    program = None if args.generate_only else build_world(out)
    steps = commands = words = 0
    for name, scene in scripts.items():
        source = folder / (name + ".bin")
        scene.write(source)
        steps += scene.number
        commands += len(scene.commands)
        if program:
            swift = replay(program, source, folder / (name + ".swift.bin"))
            rust = replay(args.rust.resolve(), source, folder / (name + ".rust.bin")) if args.rust else None
            try:
                words += check(scene, swift, rust)
            except ValueError as error:
                raise SystemExit(str(error)) from error
    summary = f"{len(scripts)} scenes, {commands:,} commands, {steps:,} step requests"
    if args.generate_only:
        print(f"{summary}, scripts written to {folder}")
    else:
        result = "zero differences" if args.rust else "Swift records validated"
        print(f"{summary}, {words:,} data words, {result}")


if __name__ == "__main__":
    main()
