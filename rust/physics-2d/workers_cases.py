from functools import lru_cache
from math import inf, nan
from struct import pack


ROUNDS = 12
POOL = 64
OPERATIONS = 192
EDGES = (0.0, -0.0, 2**-149, 1e12, -1e12, 3.402823466e38, -3.402823466e38, inf, -inf, nan)


@lru_cache(None)
def tree_fields(n):
    fields = [f"initial.proxy[{i}]" for i in range(n)]
    node = ("lower.x", "lower.y", "upper.x", "upper.y", "parent", "child1", "child2", "height", "data", "enlarged")
    for step in range(ROUNDS):
        fields += [f"round[{step}].{name}" for name in ("proxy", "root", "leaves")]
        fields += [f"round[{step}].query[{i}]" for i in range(n)]
        fields += [f"round[{step}].ray[{i}].{name}" for i in range(n) for name in ("id", "fraction")]
    fields += [f"node[{i}].{name}" for i in range(2 * n - 1) for name in node]
    return fields


def bounds(rng, mode):
    if mode == 0:
        return -0.0, 0, 0, -0.0
    if mode == 1:
        return tuple(rng.choice(EDGES) for _ in range(4))
    x, y = rng.uniform(-8, 8), rng.uniform(-8, 8)
    if mode <= 3:
        return int(x), int(y), int(x) + 1, int(y) + 1
    return x, y, x + rng.random() * 4, y + rng.random() * 4


def trees(rng):
    for scene in range(640):
        n = rng.choice((1, 2, 4, 8, 16, 32, 64))
        mode = scene % 12
        payload = bytearray(pack("<II", n, ROUNDS))
        for _ in range(n):
            payload += pack("<4f", *bounds(rng, mode))
        for step in range(ROUNDS):
            for _ in range(3):
                payload += pack("<I4f", rng.randrange(n), *bounds(rng, mode))
            query = (-inf, -inf, inf, inf) if step % 4 == 0 else bounds(rng, mode)
            ray = (-10, 0, 10, 0) if step % 3 == 0 else tuple(rng.uniform(-10, 10) for _ in range(4))
            limit = rng.choice(EDGES) if mode == 1 else rng.choice((0, 0.5, 1, 1, 1))
            payload += pack("<9fI", *query, *ray, limit, step % 5)
        yield 10, "tree", scene, tree_fields(n), payload


def maps(rng):
    fields = [f"key[{i}].{part}" for i in range(POOL) for part in ("high", "low")]
    fields += [f"op[{i}].{part}" for i in range(OPERATIONS) for part in ("before", "after", "bytes")]
    fields += [f"final[{i}]" for i in range(POOL)]
    for scene in range(192):
        payload = bytearray(pack("<III", rng.choice((0, 8, 16, 32)), POOL, OPERATIONS))
        for i in range(POOL):
            if i == 0 and scene % 4 == 0:
                a = b = -1
            elif scene % 3 == 0:
                a, b = rng.getrandbits(31), rng.getrandbits(31)
            else:
                a, b = rng.randrange(8), i
            payload += pack("<ii", a, b)
        for i in range(OPERATIONS):
            op = 0 if i < POOL // 2 else rng.randrange(3)
            key = i if i < POOL // 2 else rng.randrange(POOL)
            payload += pack("<III", op, key, rng.getrandbits(32))
        yield 11, "pair-map", scene, fields, payload


def buffers(rng):
    fields = [f"op[{i}].{part}" for i in range(OPERATIONS) for part in ("length", "bytes", "pop", "probe", "last")]
    for scene in range(256):
        payload = bytearray(pack("<II", rng.randrange(20), OPERATIONS))
        for _ in range(OPERATIONS):
            payload += pack("<III", rng.randrange(8), rng.randrange(64), rng.getrandbits(32))
        yield 12, "buffer", scene, fields, payload


def islands(rng):
    times = (0.0, -0.0, 0.1, 0.5, 1.0, 100)
    for scene in range(4096):
        bodies = rng.randint(2, 24)
        star = scene % 8 == 0
        contacts = 64 if star else rng.randint(0, 48)
        joints = rng.randrange(12)
        edge = scene % 5 == 0
        threshold = rng.choice(EDGES) if edge else 0.5
        payload = bytearray(pack("<IIIf", bodies, contacts, joints, threshold))
        for i in range(bodies):
            flags = 67 if star else rng.choice((1, 65, 67, 67, 67, 129, 131))
            time = rng.choice(EDGES if edge else times)
            payload += pack("<IIf", flags, rng.randrange(2), time)
        for _ in range(contacts):
            a = 0 if star else rng.randrange(bodies)
            b = (a + rng.randrange(1, bodies)) % bodies
            flags = 1 if star else rng.choice((0, 1, 1, 1, 3, 5, 9))
            payload += pack("<IIII", a, b, flags, rng.randrange(1, 3))
        for _ in range(joints):
            a, b = rng.randrange(bodies), rng.randrange(bodies)
            payload += pack("<IIII", a, b, rng.randrange(2), rng.randrange(2))
        yield 13, "color-islands", scene, ["layout / sleep"], payload


def cases(rng):
    yield from trees(rng)
    yield from maps(rng)
    yield from buffers(rng)
    yield from islands(rng)
