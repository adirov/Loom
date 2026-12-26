import argparse
import random
import subprocess
import sys
from collections import Counter
from pathlib import Path
from struct import pack, unpack_from
from time import perf_counter

sys.dont_write_bytecode = True

import geometry_cases
import workers_cases
from build_reference import build_rust, build_swift


def fields(spec):
    names = []
    for name in spec.split():
        if name.endswith("[]"):
            names.extend((name[:-2] + ".x", name[:-2] + ".y"))
        else:
            names.append(name)
    return names


MATH = fields("""
    min max vmin[] vmax[] dot cross crossSV[] crossVS[] lengthSquared length leftPerp[] rightPerp[] normalize[]
    rotate[] invRotate[] mulRot[] invMulRot[] rotation[] angle integrateRotation[] relativeAngle nlerp[] even[]
    transform.angle apply[] invApply[] relative.p[] relative.q[] overlaps contains union.lower[] union.upper[] cost
    inflated.lower[] inflated.upper[] segment.c1[] segment.c2[] segment.f1 segment.f2 segment.distanceSquared
""")
OPS = "add sub mul div neg min max step clamp mad nmad transpose.x transpose.y transpose.z transpose.w"
LANES = [f"{op}[{i}]" for op in OPS.split() for i in range(4)] + ["biasRate", "massScale", "impulseScale"]
ADMISSION = fields("""
    valid validVector gravity[] contactHertz contactDampingRatio jointHertz jointDampingRatio contactPushMaxVelocity
    restitutionThreshold maxLinearSpeed sleepThreshold timeToSleep maxBodies workers enableSleep enableContinuous
""")
HULL = fields("valid count radius centroid[] mass center[] inertia minExtent maxExtent")
PAIR = fields("valid count normal[]")
for i in range(2):
    point = fields("anchorA[] anchorB[] separation normalImpulse tangentImpulse maxNormalImpulse id")
    PAIR += [f"p{i}.{name}" for name in point]
PAIR += fields("witnessA[] witnessB[] distance supportA supportB edgeA separationA edgeB separationB")
for i in range(8):
    HULL += fields(f"points[{i}][] normals[{i}][]")
    PAIR += fields(f"transformed[{i}][] rotated[{i}][] shrunk[{i}][]")
PAIR += fields("encloses hit fraction hitNormal[]")
NAMES = {1: MATH, 2: LANES, 3: ADMISSION, 4: HULL, 5: PAIR}
GROUPS = {1: "math", 2: "lanes", 3: "validation", 4: "geometry", 5: "pairs",
          10: "tree", 11: "map", 12: "buffer", 13: "islands"}


def numeric_cases(rng):
    edges = [*geometry_cases.EXTREMES, 1.0, -1e-12, 1 + 2**-23, 1 - 2**-23, 1e6, 1000, 0.5]
    for i, a in enumerate(edges):
        for j, b in enumerate(edges):
            step = i * len(edges) + j
            yield 1, "math/edge", step, pack("<9f", a, b, b, a, 0, -0.0, 1, -1, a)
            yield 2, "lanes/edge", step, pack("<16f", a, b, a, b, b, a, a, b, 0, 1, -1, b, 0, -0.0, a, b)
    for i in range(18000):
        mode = i % 6
        if mode == 0:
            raw = rng.randbytes(64)
            name = "bits"
        else:
            scale = (1, 10, 1e-6, 1e12, 1, 1)[mode]
            row = [rng.uniform(-scale, scale) for _ in range(16)]
            name = "random"
            if mode == 4:
                name = "boundary"
                row[rng.randrange(9)] = rng.choice(edges)
            if mode == 5:
                name = "degenerate"
                row[2:4] = row[:2]
                row[6:8] = row[4:6]
            raw = pack("<16f", *row)
        yield 1, f"math/{name}", i, raw[:36]
        yield 2, f"lanes/{name}", i, raw
        values = [rng.choice(edges) if rng.randrange(2) else rng.uniform(-10, 2000) for _ in range(11)]
        limits = rng.choice((-(2**31), -1, 0, 1, 2**20, 2**31 - 1)), rng.randrange(-8, 80)
        yield 3, "validation", i, pack("<11fiiII", *values, *limits, i & 1, (i >> 1) & 1)
    for i in range(4096):
        a = 1 + rng.randrange(1, 8192) * 2**-23
        b = 1 - rng.randrange(1, 8192) * 2**-23
        row = [a, 1.5, a, 1, b, 1 + 2**-23, 0.5, a, -1, 0, -0.5, 2**-24, 0, 1, -1, b]
        yield 2, "lanes/rounding", i, pack("<16f", *row)


def cases():
    for source in (numeric_cases, geometry_cases.cases):
        for tag, scene, step, payload in source(random.Random(360)):
            yield tag, scene, step, NAMES[tag], payload
    yield from workers_cases.cases(random.Random(360))


def word(data, index):
    return unpack_from("<I", data, 4 * index)[0]


def island_fields(data, payload):
    bodies, contacts = unpack_from("<II", payload)
    labels = []
    for step in range(2):
        bundles = word(data, len(labels))
        names = ["bundles", "points"] + [f"color[{i}]" for i in range(contacts)]

        def add_list(label):
            count = word(data, len(labels) + len(names))
            names.append(label + ".count")
            names.extend(f"{label}[{i}]" for i in range(count))

        add_list("solved")
        for i in range(bundles):
            names.extend(f"bundle[{i}].{s}" for s in ("offset", "count", "slot0", "slot1", "slot2", "slot3"))
        names.append("awakeCount")
        for name in ("awake", "solvedAfter", "active"):
            add_list(name)
        names.extend(f"body[{i}].{s}" for i in range(bodies) for s in ("parent", "flags", "moving", "sleepTime"))
        labels.extend(f"pass[{step}].{s}" for s in names)
    return labels


def difference(case, ref, new):
    tag, scene, step, labels, payload = case
    if tag == 4 and word(payload, 0) == geometry_cases.POLYGON:
        raw = ["convexHull.count"]
        for i in range(word(ref, 0)):
            raw += fields(f"convexHull[{i}][]")
        labels = raw + labels
    if tag == 13:
        labels = island_fields(ref, payload)
    prefix = f"scene {scene}, step {step}, field"
    for i in range(min(len(ref), len(new)) // 4):
        a, b = word(ref, i), word(new, i)
        if a != b:
            name = labels[i] if i < len(labels) else f"word[{i}]"
            return f"{prefix} {name} (word {i}): Swift 0x{a:08x}, Rust 0x{b:08x}"
    return f"{prefix} recordLength: Swift {len(ref)}, Rust {len(new)} bytes"


def compare_batch(out, programs, batch):
    source = out / "cases.bin"
    with source.open("wb") as stream:
        for tag, _, _, _, payload in batch:
            stream.write(pack("<II", tag, len(payload) // 4))
            stream.write(payload)
    results = []
    for program, label in zip(programs, ("swift", "rust")):
        target = out / (label + ".bin")
        subprocess.run([program, source, target], cwd=out, check=True, timeout=60)
        results.append(target.read_bytes())
    ref, new = results
    offset = 0
    for case in batch:
        for label, data in zip(("Swift", "Rust"), results):
            if offset + 4 > len(data):
                raise SystemExit(f"scene {case[1]}, step {case[2]}, field recordLength: {label} output missing")
        end_ref = offset + 4 + 4 * unpack_from("<I", ref, offset)[0]
        end_new = offset + 4 + 4 * unpack_from("<I", new, offset)[0]
        if end_ref > len(ref) or end_new > len(new):
            raise SystemExit(f"scene {case[1]}, step {case[2]}, field recordLength: truncated output")
        if end_ref != end_new or ref[offset:end_ref] != new[offset:end_new]:
            raise SystemExit(difference(case, ref[offset + 4:end_ref], new[offset + 4:end_new]))
        offset = end_ref
    if offset != len(ref) or offset != len(new):
        raise SystemExit("Unexpected extra records after batch")
    return offset // 4 - len(batch)


def main():
    parser = argparse.ArgumentParser(description="Compare Swift and Rust Loom 2D foundations bit for bit; any NaN equals any other NaN.")
    parser.add_argument("out", type=Path, help="directory for cached builds and binary comparisons")
    args = parser.parse_args()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    start = perf_counter()
    programs = build_swift(out), build_rust(out)
    totals = Counter()
    batch = []
    words = 0
    for case in cases():
        totals[GROUPS[case[0]]] += 1
        batch.append(case)
        if len(batch) >= 32768:
            words += compare_batch(out, programs, batch)
            batch.clear()
    if batch:
        words += compare_batch(out, programs, batch)
    print(", ".join(f"{count:,} {name}" for name, count in totals.items()))
    print(f"{sum(totals.values()):,} records, {words:,} words, zero differences in {perf_counter() - start:.2f}s")


if __name__ == "__main__":
    main()
