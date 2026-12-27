import argparse
import concurrent.futures
import functools
import io
import itertools
import json
import os
import random
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import unicodedata
from pathlib import Path

crate = Path(__file__).resolve().parent
sys.path.insert(0, str(crate.parent / "tools"))
from bench_time import measure_bytes

LAST_SWIFT = "83b4eb2e4452aebb6d22d0c10c5a703e28bef7ca"
suffix = ".exe" if os.name == "nt" else ""
NAMES = ["JSON", "PLUGIN_METADATA", "STORE_REGISTRY", "STORE_BLOB", "WIDGET_STATE", "WIDGET_CALLBACK", "WIDGET_RENDER_MESSAGE",
         "LOCAL_WIDGET_STORAGE"]
LIMITS = [(64 << 10, 8192, 24), (2 << 20, 65_536, 24), (4 << 20, 100_000, 16), ((4 << 20) + (64 << 10), 500_001, 17),
          (16 << 10, 4097, 17), (1 << 20, 16_384, 24), (4 << 20, 65_536, 24), (512 << 10, (512 << 10) + 2, 1)]
JSON, STORE, BLOB, VALUES, SAME = range(4), 4, 5, 6, 7
REGISTRY_CASE, BLOB_CASE = STORE << 3 | 2, BLOB << 3 | 3
SHARES = len(LIMITS)
REFUSED = 0xFFFF_FFFF
MARK = b"\xEF\xBB\xBF"
OPERATIONS = [0, 1 << 3 | 4, 2 << 3 | 1, 1 << 3 | 5]


def build(out):
    out.mkdir(parents=True, exist_ok=True)
    folders = [f"Sources/{name}" for name in ("LoomWireBytes", "LoomAssetWire", "LoomAssetCore")]
    archive = subprocess.run(["git", "archive", "--format=tar", LAST_SWIFT, *folders], check=True, cwd=crate.parents[1], stdout=subprocess.PIPE).stdout
    tarfile.open(fileobj=io.BytesIO(archive)).extractall(out / "last-swift", filter="data")
    sources = out / "last-swift/Sources"
    swift = [os.environ.get("SWIFTC", "swiftc"), "-O", "-suppress-warnings", "-package-name", "Loom", "-module-cache-path", out / "modules", "-I", out]
    objects = []
    for name, files in [("LoomWireBytes", sorted((sources / "LoomWireBytes").glob("*.swift"))),
                        ("LoomAssetWire", [sources / "LoomAssetWire/ValuePayload.swift"]),
                        ("LoomAssetCore", [sources / "LoomAssetCore" / f"{name}.swift" for name in ("JSONParser", "LegacyStoreParser")])]:
        objects.append(out / f"{name}{'.obj' if os.name == 'nt' else '.o'}")
        subprocess.run([*swift, "-whole-module-optimization", "-parse-as-library", "-emit-object", "-emit-module", "-module-name", name,
                        "-emit-module-path", out / f"{name}.swiftmodule", *files, "-o", objects[-1]], check=True, cwd=out)
    driver = "".join(f"import {name}\n" for name in ("LoomAssetCore", "LoomAssetWire")) + (crate / "compare.swift").read_text(encoding="utf-8")
    (out / "main.swift").write_text(driver, encoding="utf-8")
    subprocess.run([*swift, "main.swift", *objects, "-o", f"swift-reference{suffix}"], check=True, cwd=out)
    subprocess.run(["cargo", "build", "--release", "--locked", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
                   env=dict(os.environ, CARGO_TARGET_DIR=str(out / "target")), check=True)
    shutil.copy(out / "target/release/examples" / f"compare{suffix}", out / f"rust{suffix}")


def run(program, cases):
    data = b"".join(bytes([operation]) + struct.pack("<I", len(content)) + content for operation, content in cases)
    return subprocess.run([program], input=data, stdout=subprocess.PIPE, check=True).stdout


def replies(output, has_flag):
    place, result = 0, []
    driver = "Swift" if has_flag else "Rust"
    while place < len(output):
        if len(output) - place < 4:
            raise SystemExit(f"{driver}: incomplete reply length at byte {place}")
        size, = struct.unpack_from("<I", output, place)
        place += 4
        if size == REFUSED:
            result.append((None, True))
            continue
        if has_flag and (place == len(output) or output[place] not in (0, 1)):
            raise SystemExit(f"{driver}: missing or invalid order flag at byte {place}")
        flag = output[place] == 1 if has_flag else True
        place += has_flag
        if size > len(output) - place:
            raise SystemExit(f"{driver}: expected {size} reply bytes at byte {place}, got {len(output) - place}")
        result.append((output[place:place + size], flag))
        place += size
    return result


def check(out, cases):
    swift = replies(run(out / f"swift-reference{suffix}", cases), True)
    rust = replies(run(out / f"rust{suffix}", cases), False)
    if not len(swift) == len(rust) == len(cases):
        raise SystemExit(f"{len(cases)} inputs, {len(swift)} answers of Swift, {len(rust)} of Rust")
    loose = []
    for (operation, content), (expected, has_one_order), (result, _) in zip(cases, swift, rust):
        if None not in (expected, result) and not has_one_order and len(expected) == len(result):
            loose.append((SAME << 3 | operation & 7, expected + result))
        elif expected != result:
            (out / "difference.bin").write_bytes(content)
            raise SystemExit(f"difference in kind {operation >> 3}, {NAMES[operation & 7]}, {content[:300]!r}\nswift {expected and expected[:600].hex()}\nrust  {result and result[:600].hex()}")
    if loose and run(out / f"swift-reference{suffix}", loose) != struct.pack("<I", 1) * len(loose):
        raise SystemExit("difference in the values of a record that Swift can't sort in one way")
    accepted = sum(expected is not None for expected, _ in swift)
    return len(cases), accepted, len(loose)


def varint(number, padding=0):
    result = []
    while number > 127 or padding:
        result.append(number & 127 | 128)
        number >>= 7
        padding -= padding > 0 and number == 0
    return bytes([*result, number])


def stored_text(text):
    return varint(len(text)) + text


def stored(value):
    match value:
        case None: return b"\0"
        case bool(): return bytes([1 + value])
        case int(): return b"\3" + varint((value << 1 ^ value >> 63) & (1 << 64) - 1)
        case float(): return b"\4" + struct.pack("<d", value)
        case bytes(): return b"\5" + stored_text(value)
        case list(): return b"\6" + varint(len(value)) + b"".join(map(stored, value))
        case Record(): return b"\7" + stored_members(value)


def stored_members(record):
    return varint(len(record.members)) + b"".join(stored_text(key) + stored(value) for key, value in record.members)


def blob(record):
    return b"LST1" + stored_members(record)


class Record:
    def __init__(self, *members):
        self.members = members


def flat(value):
    nodes, edges, pool = [], [], bytearray()

    def text(content):
        pool.extend(content)
        return len(pool) - len(content), len(content)

    def add(value):
        match value:
            case None: node = 0, 0, 0, 0
            case bool(): node = 1 + value, 0, 0, 0
            case int(): node = 3, 0, 0, value & (1 << 64) - 1
            case float(): node = 4, 0, 0, struct.unpack("<Q", struct.pack("<d", value))[0]
            case bytes(): node = 5, *text(value), 0
            case list():
                children = [add(child) for child in value]
                node = 6, len(edges), len(children), 0
                edges.extend((child, 0, 0) for child in children)
            case Record():
                children = [add(child) for _, child in value.members]
                node = 7, len(edges), len(children), 0
                edges.extend((child, *text(key)) for child, (key, _) in zip(children, value.members))
        nodes.append(node)
        return len(nodes) - 1

    add(value)
    return (struct.pack("<4I", 0x3156414C, len(nodes), len(edges), len(pool)) + b"".join(struct.pack("<3IQ", *node) for node in nodes)
            + b"".join(struct.pack("<3I", *edge) for edge in edges) + pool)


def quoted(text, rng=None):
    if rng is None:
        return json.dumps(text.decode(), ensure_ascii=False).encode()
    return ('"' + "".join(json.dumps(c, ensure_ascii=rng.random() < 0.5)[1:-1] for c in text.decode()) + '"').encode()


def written(value, rng=None):
    space = (lambda: rng.choice([b"", b"", b"", b" ", b"\n\t", b"\r "])) if rng else lambda: b""
    match value:
        case None: return b"null"
        case bool(): return b"true" if value else b"false"
        case int() | float(): return repr(value).encode()
        case bytes(): return quoted(value, rng)
        case list(): parts, ends = [written(child, rng) for child in value], b"[]"
        case Record(): parts, ends = [quoted(key, rng) + space() + b":" + space() + written(child, rng) for key, child in value.members], b"{}"
    comma = b"," if rng and parts and rng.random() < 0.1 else b""
    return ends[:1] + space() + b",".join(part + space() for part in parts) + comma + space() + ends[1:]


def everywhere(value, rng=None):
    text = written(value, rng)
    yield from ((operation, text) for operation in OPERATIONS)
    yield from ((kind << 3 | 6, text) for kind in JSON)
    yield REGISTRY_CASE, stored(value)
    yield VALUES << 3 | 2, flat(value)
    if isinstance(value, Record):
        yield BLOB_CASE, blob(value)


def damaged(operation, data, rng):
    yield operation, data
    for place in range(len(data) + 1):
        yield operation, data[:place]
        for byte in (0, 0x20, 0x2C, 0x80, rng.randrange(256)):
            yield operation, data[:place] + bytes([byte]) + data[place:]
        if place < len(data):
            yield operation, data[:place] + data[place + 1:]
            for bit in range(8):
                yield operation, data[:place] + bytes([data[place] ^ 1 << bit]) + data[place + 1:]
            for byte in (0, 0x7F, 0xFF, rng.randrange(256)):
                yield operation, data[:place] + bytes([byte]) + data[place + 1:]


def small_files(rng, share):
    texts = re.findall(r'#"(.*?)"#', (crate.parents[1] / "Tests/LoomAssetTests/AssetValueTests.swift").read_text(encoding="utf-8"))
    texts += ["[1.0,-0.0,1e2,1e15,1e16,2.5,9223372036854775807,-9223372036854775808,18446744073709551615]", "[1,]", "[1 ,]", "[1,\n]\n", "[,]", "[1,,2]",
              "{,}", '{"a":1,,"b":2}', '{"b":{"d":1,"c":[{"f":2,"e":3}]},"a":[],"b":{"z":1}}', '"\\ud83d\\ude00\\n\\u00e9"', '{"\\u00e9":1,"e\u0301":2,"e":3}',
              '{"title":"Hi 🐈","n":3,"options":[true,null,2.5,{"":false}]}', '{"\ufeffa":1,"a":"\ufeffhello"}']
    for text in list(dict.fromkeys(texts))[share::SHARES]:
        content = text.encode()
        for operation in OPERATIONS + [3 << 3]:
            for lead in (MARK, MARK + MARK, b" " + MARK):
                yield operation, lead + content
            if len(content) < 100:
                yield from damaged(operation, content, rng)
        for encoding in ("utf-16-le", "utf-16-be"):
            yield 2 << 3, text.encode(encoding)
    values = [
        Record((b"a", 1.5), (b"b", [-2, "é".encode()]), (b"c", None)), Record((b"a", -1), (b"b", [True])), [[b"id", 0]], b"\xEF\xBB\xBFhi",
        [None, True, False, 1 << 62, -(1 << 63), (1 << 63) - 1, 5e-324, b"", [], Record()], Record((b"", Record((b"", Record((b"", b"")))))),
        Record(("é".encode(), 1), ("éa".encode(), [b"x", Record((b"y", b"z"))]), ("e\u0301e\u0301".encode(), 2)),
        Record(("éé".encode(), [b"one"]), ("ééa".encode(), 2), ("e\u0301e\u0301".encode(), [3, b"four"])),
    ]
    for value in values[share::SHARES]:
        yield from damaged(REGISTRY_CASE, stored(value), rng)
        yield from damaged(VALUES << 3, flat(value), rng)
        if isinstance(value, Record):
            yield from damaged(BLOB_CASE, blob(value), rng)
        words = flat(value)
        for place in range(0, len(words) - 3, 4):
            old, = struct.unpack_from("<I", words, place)
            for word in {0, 1, 2, 3, 4, 5, 6, 7, 8, old + 1, max(old, 1) - 1, 1 << 31, REFUSED, 0x7FF0_0000, 0xFFF8_0000}:
                yield VALUES << 3, words[:place] + struct.pack("<I", word & REFUSED) + words[place + 4:]


def kinds_together(rng, share):
    kinds = [None, True, False, 1, 0, 0.5, b"1", b"", [], Record(), [[], Record()], Record((b"a", Record((b"b", [None]))))]
    for a, b in [*itertools.product(kinds, repeat=2)][share::SHARES]:
        yield from everywhere(Record((b"list", [a, b]), (b"record", Record((b"x", b), (b"y", a)))))
        yield from everywhere(Record((b"record", Record((b"y", b), (b"x", a))), (b"list", [a, b])))


def edges_of_limits(rng, share):
    for limit, (size, nodes, depth) in [*enumerate(LIMITS)][share::SHARES]:
        jsons = [kind << 3 | limit for kind in JSON]
        for near in (-1, 0, 1):
            texts = [b"[" + b" " * (size - 2 + near) + b"]", b'{"a":"' + b"x" * (size - 8 + near) + b'"}', b'{"b":1,"a":"' + b"x" * (size - 14 + near) + b'"}']
            count = nodes + near
            texts += [b"[" + b",".join([b"1"] * (count - 1)) + b"]", b'{"a":[' + b",".join([b"[]"] * (count - 2)) + b"]}",
                      b"{" + b",".join([b'"a":0'] * (count - 1)) + b"}", b'{"b":[' + b"0," * (count - 3) + b'],"a":0}',
                      b"{" + b",".join(b'"%x":0' % i for i in range(count - 1)) + b"}"]
            for levels in (depth + near, depth + near + 1):
                for inside in (b"", b"0", b"[]", b"{}", b'"x"'):
                    texts += [b"[" * levels + inside + b"]" * levels, b'{"a":' + b"[" * (levels - 1) + inside + b"]" * (levels - 1) + b"}",
                              b'{"a":' * levels + (inside or b"null") + b"}" * levels, b'{"b":0,"a":' * levels + (inside or b"null") + b"}" * levels]
            yield from ((operation, text) for operation in jsons for text in texts)

            stores = [stored([None] * (count - 1)), stored([[None] * (count - 2)]), stored(b"x" * (min(size - 4, 1 << 20) + near)),
                      stored([b"x" * (1 << 20)] * (size >> 20)) + b"\0" * (near + 1), stored(Record(*((b"%06x" % i, None) for i in range(count - 1)))),
                      b"\6" + varint(count) + b"\0" * count, b"\7" + varint(count) + b"\0\0" * count]
            stores.append(stored([b"x" * (size // 5 - 5)] * 4 + [b"x" * (size - 4 * (size // 5) + 14 + near)]))
            full = stored([b"x" * (1 << 20)] * 3 + [b""])
            stores += [full[:-1] + stored_text(b"x" * (size - len(full) + extra + near)) for extra in range(-4, 0) if size > len(full)]
            for levels in filter(None, (depth + near, depth + near + 1)):
                for inside in ([], Record(), None, 7):
                    lists, records = inside, inside
                    for _ in range(levels):
                        lists, records = [lists], Record((b"a", records))
                    stores += [stored(lists), stored(records)]
                    yield BLOB << 3 | limit, blob(Record((b"a", lists)))
                    yield BLOB << 3 | limit, blob(records)
                    yield VALUES << 3 | limit, flat(lists)
                    yield VALUES << 3 | limit, flat(records)
            yield from ((STORE << 3 | limit, store) for store in stores)
            yield BLOB << 3 | limit, blob(Record((b"a", [None] * (count - 2))))
            yield BLOB << 3 | limit, blob(Record(*((b"%04x" % i, None) for i in range(5000 + near))))
            yield BLOB << 3 | limit, blob(Record((b"k" * (256 + near), None)))
            yield BLOB << 3 | limit, blob(Record((b"a", Record((b"k" * (256 + near), None)))))
            yield STORE << 3 | limit, stored(Record((b"k" * ((1 << 20) + near), None)))
            yield VALUES << 3 | limit, flat([None] * (count - 1))
            yield VALUES << 3 | limit, flat(b"x" * (size + near))
    if share:
        return
    for number in (0, 1, 127, 128, (1 << 63) - 1, 1 << 63, (1 << 64) - 1):
        for padding in range(12):
            yield REGISTRY_CASE, b"\3" + varint(number, padding)
            yield REGISTRY_CASE, b"\6" + varint(min(number, 1), padding) + b"\0"
            yield REGISTRY_CASE, b"\5" + varint(number, padding) + b"abc"
    for high in range(256):
        yield REGISTRY_CASE, b"\3" + b"\xFF" * 9 + bytes([high])
        yield REGISTRY_CASE, b"\3" + b"\x80" * 9 + bytes([high])
        yield REGISTRY_CASE, bytes([high])
        yield REGISTRY_CASE, bytes([high, 0])


LETTERS = ["a", "b", "e", "é", "e\u0301", "й", "и\u0306", "가", "\u1100\u1161", "각", "\u1100\u1161\u11a8", "가\u11a8", "Å", "\u212b", "A\u030a", "ṩ", "s\u0323\u0307",
           "s\u0307\u0323", "\u0301", "\u0323", "\ufeff", "\U0001F600", "\u0f73", "\u0f71\u0f72", "z", "Ω", "\u2126", "豈", "\uf900", "\U0002F800", "\u0344", "\u0308\u0301", "\0", " "]


def form(text):
    return unicodedata.normalize("NFC", text).encode()


def swift_less(a, b):
    if a.startswith(b) or b.startswith(a):
        return len(a) < len(b)
    first, second = form(a), form(b)
    if first.startswith(second) or second.startswith(first):
        return first != second and len(a.encode()) < len(b.encode())
    return first < second


def unicode_keys(rng, _):
    while True:
        letters = rng.sample(LETTERS, rng.randrange(1, 5))
        stem = "".join(rng.choices(letters, k=rng.choice([0, 0, 1, 3, 9])))
        keys = [stem + "".join(rng.choices(letters, k=rng.randrange(4))) for _ in range(rng.randrange(1, 9))]
        keys += [rng.choice([unicodedata.normalize("NFD", key), unicodedata.normalize("NFC", key), key + rng.choice(letters)]) for key in keys[:rng.randrange(4)]]
        rng.shuffle(keys)
        content = [rng.choice([i, key.encode(), [i, key.encode()], Record((key.encode(), i), (b"z", None))]) for i, key in enumerate(keys)]
        members = [(key.encode(), child) for key, child in zip(keys, content)]
        yield from everywhere(Record(*members), rng)
        chain = []
        for key in sorted(keys, key=functools.cmp_to_key(lambda a, b: swift_less(b, a) - swift_less(a, b))) + keys:
            if not chain or swift_less(chain[-1], key):
                chain.append(key)
        record = Record(*((key.encode(), rng.choice([i, [key.encode()]])) for i, key in enumerate(chain)))
        yield from everywhere(rng.choice([record, Record((b"a", record), (b"b", [record]))]))


def random_text(rng):
    kind = rng.random()
    if kind < 0.6:
        return bytes(rng.choices(b"abcdefXYZ_09 ", k=rng.randrange(12)))
    if kind < 0.7:
        return bytes(rng.choices(b'"\\/\n\t\0\x1f\x7f', k=rng.randrange(5)))
    return "".join(rng.choices(LETTERS, k=rng.randrange(5))).encode()


def random_value(rng, depth):
    kind = rng.randrange(10 if depth else 7)
    if kind < 7:
        return [None, True, False, rng.randrange(-99, 99), rng.getrandbits(64) - (1 << 63), rng.uniform(-9, 9) * 10 ** rng.randrange(-30, 30), random_text(rng)][kind]
    if kind == 7:
        return [random_value(rng, depth - 1) for _ in range(rng.randrange(7))]
    members = [(random_text(rng), random_value(rng, depth - 1)) for _ in range(rng.randrange(7))]
    return Record(*(sorted(members, key=lambda member: form(member[0].decode())) if kind == 8 else members))


def random_values(rng, _):
    while True:
        value = random_value(rng, rng.randrange(6))
        yield from everywhere(value if rng.random() < 0.6 else Record((b"k", value)), rng)


def random_damage(rng, _):
    for operation, data in random_values(rng, 0):
        for _ in range(4):
            changed = bytearray(data)
            for _ in range(rng.choice([1, 1, 1, 2, 5])):
                place = rng.randrange(len(changed) + 1)
                part = rng.choice([b"", rng.randbytes(1), rng.choice([b",", b":", b'"', b"\\u00e9", b"[", b"{", b"\xCC\x81", b"\0", b"\6", b"\7"]), data[place:place + rng.randrange(9)]])
                changed[place:place + rng.choice([0, 1, len(part)])] = part
            yield operation, bytes(changed)


def numbers(rng, _):
    def digits(longest):
        return "".join(rng.choices("0123456789", k=rng.randrange(1, longest)))
    while True:
        text = rng.choice(["", "-"]) + rng.choice(["0", digits(4), digits(22), "9007199254740993", "10000000000000000", "9223372036854775808", "00", ""])
        text += rng.choice(["", "", ".0", ".", f".{digits(20)}", ".5", ".000000000000000000000000"]) + rng.choice(["", "", "e5", "E+3", "e-3", "e", f"e{digits(4)}", f"e-{digits(4)}", "e99999999999999999999"])
        yield 0, text.encode()
        yield 0, b"[" + text.encode() + b"," + text[1:].encode() + b"]"


PARTS = {part.__name__: part for part in (small_files, kinds_together, edges_of_limits, unicode_keys, random_values, random_damage, numbers)}


def compare(out, name, share, seed, count):
    cases = itertools.islice(PARTS[name](random.Random(seed + share), share), count)
    totals = [0, 0, 0]
    batch, size = [], 0
    for case in cases:
        batch.append(case)
        size += len(case[1])
        if len(batch) == 10_000 or size > 32 << 20:
            totals = [*map(sum, zip(totals, check(out, batch)))]
            batch, size = [], 0
    if batch:
        totals = [*map(sum, zip(totals, check(out, batch)))]
    return name, totals


def files(rng):
    def item(i):
        return Record((b"count", i * 37 % 4001), (b"id", b"item-%07d" % i), (b"is_new", i % 3 == 0), (b"rate", i / 7), (b"title", b"A title of some length %d" % i))
    store = blob(Record(*((b"chat%05d" % i, [item(i * 10 + j) for j in range(10)]) for i in range(4500))))
    yield "store, 274,501 values", BLOB_CASE, store
    yield "store, 551 values", BLOB_CASE, blob(Record(*((b"chat%03d" % i, [item(i * 9 + j) for j in range(9)]) for i in range(10))))
    russian = [Record(*((key.encode(), "Привет, мир".encode()) for key in ("адрес", "имя", "тема"))) for _ in range(20_000)]
    yield "store, Russian, 80,001 values", REGISTRY_CASE, stored(russian)
    yield "store, 500,001 values, only null", BLOB_CASE, blob(Record((b"a", [None] * 499_999)))
    yield "store, 4 MB of text", REGISTRY_CASE, stored([b"x" * 1_000_000] * 4)

    def plugin(i):
        words = [b"name", b"id", b"version", b"author", b"about", b"size", b"is_on", b"rate", b"tags", b"icon", b"url"]
        return Record(*zip(words, [b"Plugin %d" % i, i, b"1.0.%d" % i, b"Somebody", b"What this plugin does, in some more words %d" % i, i * 991, i % 2 == 0,
                                   i / 7, [], None, b"https://example.com/%d" % i]))
    plugins = Record((b"plugins", [plugin(i) for i in range(5400)]))
    yield "JSON, unique keys, 64,802 values", 2 << 3 | 1, written(plugins)
    yield "JSON, small, 3,302 values", 0, written(Record((b"plugins", [plugin(i) for i in range(275)])))
    keys = [b"key%06d" % i for i in range(65_000)]
    yield "JSON, 65,000 keys in order", 2 << 3 | 1, written(Record(*((key, 1) for key in keys)))
    rng.shuffle(keys)
    yield "JSON, 65,000 keys, shuffled", 2 << 3 | 1, written(Record(*((key, 1) for key in keys)))
    back = [("e\u0301" * count).encode() for count in range(700, 1100)] + [("é" * 1100 + str(i)).encode() for i in range(900)]
    yield "JSON, keys that go back far", 6, written(Record(*((key, 1) for key in back[::-1])))
    starts = [("\u0f72" * count).encode() for count in range(600, 1000)] + [("\u0f72" * 1000 + f"\u0f71{i}").encode() for i in range(900)]
    yield "JSON, keys that begin with other keys", 6, written(Record(*((key, 1) for key in starts[::-1])))


def measure(program, operation, path, rounds):
    args = [program, str(operation), path, str(rounds)]
    if os.name == "nt":
        output, peak = subprocess.check_output(args), 0
    else:
        output, _, _, peak = measure_bytes(*args)
    peak /= 1 << 20
    lines = output.splitlines()
    if len(lines) != rounds:
        raise SystemExit(f"{program} returned {len(lines)} timings for {path}, expected {rounds}")
    times = []
    for line in lines:
        fields = line.split()
        if len(fields) != 2 or not fields[0].isdigit() or fields[1] != b"1":
            raise SystemExit(f"{program} refused {path} or returned an invalid timing: {line!r}")
        times.append(int(fields[0]) / 1e6)
    times.sort()
    return (times[len(times) // 2], times[len(times) * 95 // 100], peak) if times else (0, 0, peak)


def speed(out):
    print(f"{'usual ms, 95% ms, peak MiB, peak above the file':>78}")
    programs = [out / f"{name}{suffix}" for name in ("swift-reference", "rust")]
    for name, operation, content in files(random.Random(3947)):
        path = out / "input.bin"
        path.write_bytes(content)
        (out / "reply.bin").write_bytes(run(programs[1], [(operation, content)])[4:])
        for step, operation, path in (("", operation, path), (", read in the app", VALUES << 3 | operation & 7, out / "reply.bin")):
            results = []
            for program in programs:
                rounds = max(5, min(1000, int(250 / max(measure(program, operation, path, 3)[0], 0.01))))
                runs = [measure(program, operation, path, rounds) for _ in range(3)]
                peak, empty = measure(program, operation, path, 1)[2], measure(program, operation, path, 0)[2]
                results.append((*sorted(runs)[1][:2], peak, peak - empty))
            print(f"{name + step:<52}" + " | ".join("{:8.3f} {:8.3f} {:6.1f} {:6.1f}".format(*result) for result in results)
                  + f" | {results[0][0] / results[1][0]:5.1f} times", flush=True)


def main():
    parser = argparse.ArgumentParser(description="Give Swift and Rust the same stores, JSON and payloads and compare every reply and refusal.")
    parser.add_argument("out", type=Path, help="directory for build products and the Swift reference driver")
    parser.add_argument("--cases", type=int, default=100_000, help="inputs in every random part")
    parser.add_argument("--shares", type=int, default=4, help="pieces of every random part that run at the same time")
    parser.add_argument("--seed", type=int, default=3947)
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument("--speed", action="store_true", help="measure time and memory instead")
    args = parser.parse_args()
    out = args.out.resolve()
    build(out)
    if args.speed:
        return speed(out)
    fixed = ("small_files", "kinds_together", "edges_of_limits")
    jobs = [(name, share, args.seed, None) for name in fixed for share in range(SHARES)]
    jobs += [(name, share, args.seed, args.cases // args.shares) for name in PARTS if name not in fixed for share in range(args.shares)]
    sums = {}
    with concurrent.futures.ProcessPoolExecutor(args.jobs) as pool:
        try:
            for done in concurrent.futures.as_completed([pool.submit(compare, out, *job) for job in jobs]):
                name, totals = done.result()
                sums[name] = [*map(sum, zip(sums.get(name, [0] * 3), totals))]
        except BaseException:
            pool.shutdown(cancel_futures=True)
            raise
    for name, (count, accepted, loose) in [*sums.items(), ("all", [*map(sum, zip(*sums.values()))])]:
        print(f"{name}: {count} inputs, {accepted} accepted, {count - accepted} refused, {loose} without one order in Swift")
    print("zero differences")


if __name__ == "__main__":
    main()
