import math
from struct import pack


CIRCLE, CAPSULE, BOX, POLYGON, SEGMENT = range(5)
NAMES = ("circle", "capsule", "box", "polygon", "segment")
EXTREMES = (
    0.0, -0.0, 2**-149, -(2**-149), 2**-126, 1e-12, 1e-9, 1e-6, 1e-5, 1.000001e-5, 0.005, -1.0,
    1e12, -1e12, 1e12 + 65536, -1e12 - 65536, 3.402823466e38, -3.402823466e38, math.inf, -math.inf, math.nan,
)
PROFILES = (
    (1.0, (0, 0)),
    (0.25, (-0.75, 0, 0.75, 0)),
    (0.0, (1, 0.5, 0, 0, 0)),
    (0.0, (-1, 0, -0.5, -1, 0.5, -1, 1, 0, 0, 1)),
    (0.0, (-1, 0, 1, 0)),
)
HALF_HEIGHTS = (1.0, 0.25, 0.5, 1.0, 0.0)


def geometry(kind, radius, values):
    header = pack("<If", kind, radius)
    if kind == POLYGON:
        header += pack("<I", len(values) // 2)
    return header + pack(f"<{len(values)}f", *values)


def ring(n, radius, angle):
    points = []
    for i in range(n):
        direction = angle + math.tau * i / n
        points.extend((radius * math.cos(direction), radius * math.sin(direction)))
    return points


def random_shape(rng, kind):
    uniform = rng.uniform
    if kind == CIRCLE:
        return uniform(0.02, 1.8), (uniform(-0.4, 0.4), uniform(-0.4, 0.4))
    if kind in (CAPSULE, SEGMENT):
        radius = uniform(0.01, 1.0) if kind == CAPSULE else 0.0
        return radius, (uniform(-2, -0.01), uniform(-1, 1), uniform(0.01, 2), uniform(-1, 1))
    radius = uniform(0, 0.5) if rng.random() < 0.5 else 0.0
    if kind == BOX:
        return radius, (uniform(0.01, 2), uniform(0.01, 2), uniform(-0.4, 0.4), uniform(-0.4, 0.4), uniform(-3, 3))
    n = rng.randint(3, 16)
    if rng.random() < 0.5:
        return radius, ring(n, uniform(0.05, 2), uniform(-3, 3))
    return radius, [uniform(-1.5, 1.5) for _ in range(2 * n)]


def degenerate_polygon(rng, step):
    mode = step % 6
    if mode == 0:
        n = rng.choice((0, 1, 2, 3, 8, 9, 255, 256, 257))
        return ring(n, 1.0, rng.uniform(-1, 1))
    n = rng.randint(3, 32)
    if mode == 1:
        return [rng.choice((0.0, -0.0)) for _ in range(2 * n)]
    if mode == 2:
        return [rng.randint(-2, 2) for _ in range(2 * n)]
    if mode == 3:
        return [c for i in range(n) for c in (i, i * i)]
    slope = rng.choice((-1, 0, 1))
    spread = 0 if mode == 4 else 1e-9
    return [c for i in range(n) for c in (i, slope * i + rng.uniform(-spread, spread))]


def shape_cases(rng, kind):
    radius, values = PROFILES[kind]
    for i in range(len(values) + 1):
        for edge in EXTREMES:
            fields = [radius, *values]
            fields[i] = edge
            yield "boundary", geometry(kind, fields[0], fields[1:]), (1, 0, 0)
    for step in range(6000):
        radius, values = random_shape(rng, kind)
        sample = rng.uniform(0.01, 10), rng.uniform(-5, 5), rng.uniform(-5, 5)
        mode = step % 10
        name = "random"
        if kind == POLYGON and mode < 3:
            name = "degenerate"
            values = degenerate_polygon(rng, step // 10)
            radius = rng.choice((0.0, -0.0, -1.0, 0.2))
        elif kind in (SEGMENT, CAPSULE) and mode < 2:
            name = "short"
            x, y = values[:2]
            values = (x, y, x + rng.uniform(-1.5e-5, 1.5e-5), y) if mode else (x, y, x, y)
        elif mode == 3:
            name = "scale"
            scale = rng.choice((1e-12, 1e-5, 1e4, 1e8, 1e11, 1e12))
            values = [v * scale for v in values]
            radius *= scale
        elif mode == 4:
            name = "coordinate"
            values = list(values)
            values[rng.randrange(len(values))] = rng.choice(EXTREMES)
        elif mode == 5:
            name = "radius"
            radius = rng.choice(EXTREMES)
        elif mode == 6:
            name = "mass"
            sample = list(sample)
            sample[rng.randrange(3)] = rng.choice(EXTREMES)
        yield name, geometry(kind, radius, values), sample


def boundary_pairs(a, b):
    shapes = geometry(a, *PROFILES[a]) + geometry(b, *PROFILES[b])
    height = HALF_HEIGHTS[a] + HALF_HEIGHTS[b]
    epsilon = 2**-22
    gaps = (-2, -1, -epsilon, 0, epsilon, 0.0005, 0.005 - epsilon, 0.005, 0.005 + epsilon,
            0.02 - epsilon, 0.02, 0.02 + epsilon, 1)
    for gap in gaps:
        for y in (0, height - epsilon, height, height + epsilon):
            for angle in (0.0, -0.0, -epsilon, epsilon, math.pi / 2, math.pi):
                yield "touch", shapes, (0, 0, 0, 2 + gap, y, angle, 2, 0, 1, 0.5, 1, 0)
    for limit in (0.0, 0.5 - epsilon, 0.5, 0.5 + epsilon, 1.0):
        for y in (0, height - epsilon, height, height + epsilon):
            for x in (-2, -0.0, 2, 1e8):
                yield "cast", shapes, (0, 0, 0, 3, y, 0, x, 0, limit, 1, 0, 0)
    for i in range(12):
        for edge in EXTREMES:
            fields = [0, 0, 0, 1, 0, 0, 2, 0, 1, 0.5, 0, 0]
            fields[i] = edge
            yield "boundary", shapes, fields


def random_pairs(rng, a, b):
    uniform = rng.uniform
    for step in range(3600):
        shapes = geometry(a, *random_shape(rng, a)) + geometry(b, *random_shape(rng, b))
        ax, ay = uniform(-8, 8), uniform(-8, 8)
        angle_a, angle_b = uniform(-math.pi, math.pi), uniform(-math.pi, math.pi)
        dx, dy = uniform(-2.5, 2.5), uniform(-2.5, 2.5)
        tx, ty = uniform(-6, 6), uniform(-6, 6)
        limit = uniform(0, 1.5)
        name = "random"
        mode = step % 8
        if mode == 0:
            name = "overlap"
            dx, dy = uniform(-0.1, 0.1), uniform(-0.1, 0.1)
        elif mode == 1:
            name = "parallel"
            angle_b = angle_a + rng.choice((0.0, 1e-7, -1e-7))
        elif mode == 2:
            name = "sweep"
            dx, dy = uniform(-100, 100), uniform(-100, 100)
            tx, ty = dx * 2, dy * 2
            limit = 1.0
        elif mode == 3:
            name = "rest"
            tx, ty = 0.0, -0.0
        elif mode == 4:
            name = "far"
            ax, ay = uniform(-1e12, 1e12), uniform(-1e12, 1e12)
        shrink = uniform(-0.5, 1.5)
        probe = uniform(-2, 2), uniform(-2, 2)
        yield name, shapes, (ax, ay, angle_a, ax + dx, ay + dy, angle_b, tx, ty, limit, shrink, *probe)


def cases(rng):
    for kind, label in enumerate(NAMES):
        for step, (name, shape, sample) in enumerate(shape_cases(rng, kind)):
            yield 4, f"{label}/{name}", step, shape + pack("<3f", *sample)
    for a, first in enumerate(NAMES):
        for b, second in enumerate(NAMES):
            for pairs in (boundary_pairs(a, b), random_pairs(rng, a, b)):
                for step, (name, shapes, fields) in enumerate(pairs):
                    yield 5, f"{first}-{second}/{name}", step, shapes + pack("<12f", *fields)
