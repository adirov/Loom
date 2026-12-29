import argparse
import base64
import functools
import gzip
import json
import os
import re
import shutil
import struct
import subprocess
import tempfile
import threading
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import ExitStack, contextmanager
from pathlib import Path

from corpus import uses_telegram
from first_causes import first_cause, page_name, projection_directory, visible
from picture_catalog import catalog_for
from swift_frames import UncacheableAssetTree, cache_path, default_store, linked_libraries, populate


@contextmanager
def capture(command, timeout, env, source=None):
    with tempfile.TemporaryFile() as errors:
        process = subprocess.Popen(command, stdin=subprocess.PIPE if source else subprocess.DEVNULL,
                                   stdout=subprocess.PIPE, stderr=errors, env=env)
        failures = []

        def feed():
            try:
                with process.stdin as pipe, gzip.open(source, "rb") as archive:
                    shutil.copyfileobj(archive, pipe)
            except BrokenPipeError:
                pass
            except (OSError, EOFError) as exc:
                failures.append(exc)

        feeder = threading.Thread(target=feed) if source else None
        if feeder:
            feeder.start()
        expired = threading.Event()

        def stop():
            expired.set()
            process.kill()

        timer = threading.Timer(timeout, stop)
        timer.start()
        try:
            yield process.stdout
            code = process.wait()
            if feeder:
                feeder.join()
            if failures:
                raise ValueError(f"projection input: {failures[0]}")
            if code != 0:
                raise ValueError(f"{command[0].name} capture failed")
        except (ValueError, OSError) as exc:
            if expired.is_set():
                raise ValueError(f"{command[0].name} capture exceeded {timeout}s") from exc
            try:
                process.wait(timeout=0.1)
            except subprocess.TimeoutExpired:
                raise exc
            length = errors.seek(0, os.SEEK_END)
            errors.seek(max(0, length - 4096))
            detail = errors.read(4096).decode(errors="replace").strip()
            if detail:
                raise ValueError(f"{exc}: {detail}") from exc
            raise
        finally:
            timer.cancel()
            process.kill()
            process.stdout.close()
            process.wait()
            if feeder:
                feeder.join()
            timer.join()


def read(stream, count, side, step):
    data = stream.read(count)
    if len(data) != count:
        raise ValueError(f"incomplete {side} pixel stream at checkpoint {step}")
    return data


def frame_header(stream, side, step):
    absent = Counter()
    total = 0
    magic = read(stream, 4, side, step)
    while magic == b"SLT1":
        length, = struct.unpack("<I", read(stream, 4, side, step))
        total += length + 8
        if not 0 < length <= 4096 or total > 4 << 20:
            raise ValueError(f"{side} slot manifest exceeds limit at step {step}")
        absent[read(stream, length, side, step).decode()] += 1
        magic = read(stream, 4, side, step)
    return absent, struct.unpack("<4sIIII", magic + read(stream, 16, side, step))


def dimensions(header, signature, step, scale, side):
    magic, index, factor, width, height = header
    if magic != signature or index != step or factor != (scale if scale in (1, 2) else scale * 100):
        raise ValueError(f"{side} frame header at step {step}")
    if not (0 < width <= 8192 and 0 < height <= 8192 and width * height <= 16777216):
        raise ValueError(f"{side} dimensions at step {step}: {width}x{height}")
    return width, height


def save_frames(stream, output, steps, scale, signature):
    class Recorder:
        def read(self, length):
            data = stream.read(length)
            output.write(data)
            return data

    source = Recorder()
    for step in range(steps):
        _, header = frame_header(source, "Swift", step)
        width, height = dimensions(header, signature, step, scale, "Swift")
        for y in range(0, height, 32):
            read(source, min(32, height - y) * width * 4, "Swift", step)
    if stream.read(1):
        raise ValueError("extra pixel frames")


def compare(left, right, steps, scale, sizes, signature=b"LPX1", *, count_pixels=False):
    varied = 0
    unbound = set()
    differences = []
    for step in range(steps):
        frames = []
        for side, stream in (("Swift", left), ("Rust", right)):
            absent, header = frame_header(stream, side, step)
            if side == "Swift":
                expected = absent
            elif expected != absent:
                name = next(iter((expected - absent) or (absent - expected)))
                raise ValueError(f"hosted slot {name} at step {step}: Swift unbound {expected[name]}, Rust unbound {absent[name]}")
            unbound.update(absent)
            frames.append(dimensions(header, signature, step, scale, side))
        if frames[0] != frames[1]:
            return dict(status="different", step=step, swiftSize=frames[0], rustSize=frames[1])
        width, height = frames[0]
        if scale == 1:
            sizes.append((width, height))
        elif step < len(sizes) and any(abs(a - scale * b) > 1 for a, b in zip(frames[0], sizes[step])):
            raise ValueError(f"inconsistent {scale}x dimensions at step {step}")
        first_pixel = None
        solid = True
        difference = None
        colors = Counter() if count_pixels and not differences else None
        for y in range(0, height, 32):
            length = min(32, height - y) * width * 4
            a, b = read(left, length, "Swift", step), read(right, length, "Rust", step)
            if first_pixel is None:
                first_pixel = a[:4]
            if solid and a.count(first_pixel) != length // 4:
                solid = False
            if a == b:
                continue
            if difference is None:
                pos = next(i for i in range(length) if a[i] != b[i]) // 4
                offset = pos * 4
                difference = dict(step=step, x=pos % width, y=y + pos // width,
                                  swiftRGBA=list(a[offset:offset+4]), rustRGBA=list(b[offset:offset+4]))
                if not count_pixels:
                    return dict(status="different", **difference)
                difference["pixels"] = 0
                differences.append(difference)
            pairs = zip(memoryview(a).cast("I"), memoryview(b).cast("I"))
            if colors is None:
                difference["pixels"] += sum(x != y for x, y in pairs)
            else:
                colors.update((x, y) for x, y in pairs if x != y)
        if colors:
            difference["pixels"] = sum(colors.values())
            pair, _ = colors.most_common(1)[0]
            difference["commonRGBA"] = [list(struct.pack("=I", color)) for color in pair]
        varied += not solid
    if left.read(1) or right.read(1):
        raise ValueError("extra pixel frames")
    result = dict(status="equal", steps=steps, nonuniformFrames=varied)
    if differences:
        result.update(status="different", differences=differences, **differences[0])
    if unbound:
        result["unboundMedia"] = sorted(unbound)
    return result


@functools.lru_cache(maxsize=1)
def animation_defaults(root):
    policy = root / "packages/LocalAnimations/Sources/LocalAnimations/LocalAnimatedStickerPolicy.swift"
    if not policy.is_file():
        return ""
    names = []
    for options, playback in re.findall(r"case\s+([^:]+):\s*return\s+\.(\w+)", policy.read_text()):
        if playback in ("once", "onceEnd"):
            names.extend(re.findall(r"\.(\w+)", options))
    return ",".join(names)


def projected_ink(source):
    containers = (b"spacer", b"vstack", b"hstack", b"zstack", b"group", b"conditional", b"forEach")
    empty = {b"s" + base64.b64encode(name) for name in containers}
    operation = re.compile(rb"\tdisplay\.\d+\t\[([^,\]]+)[,\]]")
    with gzip.open(source, "rb") as stream:
        while length := stream.read(4):
            stream.seek(struct.unpack("<I", length)[0], 1)
            size, = struct.unpack("<I", stream.read(4))
            if size > 64 << 20:
                return True
            if any(op[1] not in empty for op in operation.finditer(stream.read(size))):
                return True
    return False


def page(row, swift, rust, timeout, corpus, store=None, libraries=None, scales=(1, 2), *, count_pixels=False):
    bundle = Path(row["bundle"])
    result = dict(page=row["page"], bundle=str(bundle), status="unavailable")
    if not row["recorded"]:
        return dict(result, recorded=False, error=row.get("error", "bundle was not recorded"))
    try:
        steps = int((bundle / "steps").read_text())
        scripts = json.loads((bundle / "script.json").read_text())["scripts"]
        if not 0 < steps == sum(1 + len(s["steps"]) for s in scripts):
            raise ValueError("invalid expected frame count")
    except (OSError, ValueError, KeyError) as exc:
        return dict(result, error=str(exc))
    corpus = Path(row.get("corpus", corpus))
    directory = projection_directory(row, corpus)
    result["projection"] = str(directory.absolute())
    profile = corpus / "telegram/profile"
    env = dict(os.environ, TZ="UTC", LC_ALL="C", SWIFT_DETERMINISTIC_HASHING="1")
    env["LOOM_PROOF_SLOT_AUDIT"] = "1"
    env["LOOM_CAPTURE_RETAIN_RESOURCES"] = "1"
    env.setdefault("TG_RUST_TOKENS", "1")
    if uses_telegram(Path(row["page"]), bundle, profile):
        env["LOOM_PROOF_PROFILE"] = str(profile)
        env["LOOM_PROOF_STRINGS"] = str(corpus / "projection/strings")
    if (directory / "clusters").is_file():
        env["LOOM_PROOF_CLUSTERS"] = str(directory / "clusters")
    assets = Path(__file__).resolve().parents[4] / "Resources/tgs"
    if assets.is_dir():
        env.setdefault("LOOM_PROOF_SLOT_ROOT", str(assets))
        env.setdefault("LOOM_PROOF_SLOT_ONCE", animation_defaults(assets.parents[1]))
    scenarios = Path(__file__).resolve().parents[2] / "Benchmarks/LoomLayoutBench/Scenes/Scenarios"
    page_path = Path(row["page"])
    if page_path.parent == corpus / "generated" and (scenarios / page_path.name).is_file():
        env["LOOM_PROOF_BENCH_PICTURES"] = "1"
    env.pop("LOOM_PROOF_WHITE_HOST", None)
    source = directory / "steps.gz"
    projection_hosts = directory / "hosts"
    try:
        desktop_ink = projection_hosts.is_file() and b"text.ink\x05\x04\0\0\0pure" in projection_hosts.read_bytes()
        document = bundle / "page.loomb"
        code = document.read_bytes() if document.is_file() else b""
        view_size = any(key in code for key in (b"widthState", b"heightState"))
        measured = any(key in code for key in (b"text.measure", b"text.size", b"text.drawingSize", b"text.clusters"))
    except OSError as exc:
        return dict(result, error=str(exc))

    def cache_for(command, environment):
        if store:
            try:
                return cache_path(store, command, environment, libraries)
            except UncacheableAssetTree:
                # The recorder can resolve its own resources; do not cache an
                # incomplete fingerprint or scan outside the declared trees.
                pass

    def drawing_replies(scale, environment, hosts, mode):
        command = [swift, mode, bundle, str(scale), hosts] if mode == "pixels" else [swift, mode, bundle, hosts]

        def record(output):
            hosts.touch()
            with capture(command, timeout, environment) as stream:
                while stream.read(256 * 1024):
                    pass
            if not hosts.stat().st_size:
                raise ValueError("empty drawing host recording")
            if output:
                with hosts.open("rb") as source:
                    shutil.copyfileobj(source, output)

        if key := cache_for([swift, "pixels", bundle, str(scale)], environment):
            cached = key.with_suffix(f".{mode}.gz")
            populate(cached, record)
            if not hosts.exists():
                with gzip.open(cached, "rb") as source, hosts.open("wb") as output:
                    shutil.copyfileobj(source, output)
        else:
            record(None)

    def project_events(folder, environment, hosts):
        hosts.touch()
        events = Path(folder) / "steps.gz"
        with capture([swift, "project", bundle, hosts], timeout, environment) as stream:
            with gzip.open(events, "wb", compresslevel=1) as output:
                shutil.copyfileobj(stream, output)
        return events

    def compare_drawing(scale, sizes, environment, hosts, drawn):
        start = len(sizes)
        result = compare_hosts(scale, sizes, environment, hosts, source, drawn)
        if not drawn and "unrecorded host call " in result.get("error", ""):
            del sizes[start:]
            with tempfile.TemporaryDirectory() as folder:
                captured = Path(folder) / "hosts"
                drawing_replies(scale, environment, captured, "pixels")
                retried = compare_drawing(scale, sizes, environment, captured, True)
                return dict(retried, drawingError=result["error"])
        if "unsupported event move with coordinates" not in result.get("error", ""):
            return result
        del sizes[start:]
        with tempfile.TemporaryDirectory() as folder:
            events = project_events(folder, environment, Path(folder) / "projection-hosts")
            retried = compare_hosts(scale, sizes, environment, hosts, events, drawn)
            return dict(retried, eventError=result["error"])

    def replay(scale, sizes, environment):
        if catalog := environment.get("LOOM_PROOF_PICTURE_CATALOG"):
            folder = catalog_for(Path(catalog), bundle, scale)
            environment = dict(environment, LOOM_PROOF_PICTURE_CATALOG=str(folder))
        start = len(sizes)
        if desktop_ink:
            try:
                with tempfile.TemporaryDirectory() as folder:
                    hosts = Path(folder) / "hosts"
                    drawing_replies(scale, environment, hosts, "drawing-hosts")
                    original = compare_hosts(scale, sizes, environment, hosts, source)
            except (OSError, EOFError, ValueError) as exc:
                return dict(status="unavailable", error=f"drawing-hosts: {exc}")
        else:
            original = compare_hosts(scale, sizes, environment, projection_hosts, source)
        if original["status"] == "different" and (view_size or measured) and not desktop_ink:
            del sizes[start:]
            mode = "drawing-hosts" if view_size else "pixels"
            try:
                with tempfile.TemporaryDirectory() as folder:
                    hosts = Path(folder) / "hosts"
                    drawing_replies(scale, environment, hosts, mode)
                    original = compare_drawing(scale, sizes, environment, hosts, not view_size)
            except (OSError, EOFError, ValueError) as exc:
                return dict(status="unavailable", error=f"{mode}: {exc}")
            if not (view_size and measured and "standard library function" in original.get("error", "")):
                return original
        if original["status"] != "unavailable":
            return original
        stale_move = "unsupported event move with coordinates" in original["error"]
        drawing = any(word in original["error"] for word in ("host arguments ", "unrecorded host call ", "UnboundFunction("))
        if measured and ("standard library function" in original["error"] or not view_size and "MissingReply(" in original["error"]):
            drawing = True
        if not stale_move and not drawing and "MissingReply(" not in original["error"]:
            return original
        del sizes[start:]
        mode = "project" if stale_move else "pixels" if drawing else "drawing-hosts"
        try:
            with tempfile.TemporaryDirectory() as folder:
                hosts = Path(folder) / "hosts"
                if stale_move:
                    events = project_events(folder, environment, hosts)
                    result = compare_hosts(scale, sizes, environment, hosts, events)
                else:
                    drawing_replies(scale, environment, hosts, mode)
                    result = compare_drawing(scale, sizes, environment, hosts, drawing)
                return dict(result, projectionError=original["error"])
        except (OSError, EOFError, ValueError) as exc:
            return dict(status="unavailable", error=f"{original['error']}, {mode}: {exc}")

    def compare_hosts(scale, sizes, environment, hosts, events, drawn=False):
        try:
            command = [swift, "pixels", bundle, str(scale)]
            signature = b"LPXW" if "LOOM_PROOF_WHITE_HOST" in environment else b"LPX1"

            def record(output):
                with capture(command, timeout, environment) as stream:
                    save_frames(stream, output, steps, scale, signature)

            cached = cache_for(command, environment)
            if cached:
                populate(cached, record)
            with ExitStack() as stack:
                right = stack.enter_context(capture([rust, bundle, hosts, str(scale)], timeout, dict(environment, LOOM_PROOF_DRAWING_HOSTS="1") if drawn else environment, events))
                if not right.peek(1):
                    raise ValueError("Rust emitted no frame")
                left = stack.enter_context(gzip.open(cached, "rb") if cached else capture(command, timeout, environment))
                outcome = compare(left, right, steps, scale, sizes, signature, count_pixels=count_pixels)
                if outcome["status"] == "different" and "differences" not in outcome:
                    raise Difference(outcome)
            return outcome
        except Difference as exc:
            return exc.args[0]
        except (OSError, EOFError, ValueError) as exc:
            return dict(status="unavailable", error=str(exc))

    sizes = []
    names = [str(scale) for scale in scales]
    for scale in scales:
        result[str(scale)] = replay(scale, sizes, env)
    if (all(result[s]["status"] == "equal" for s in names)
            and any(not result[s]["nonuniformFrames"] for s in names)
            and projected_ink(source)):
        light_sizes = []
        for scale in scales:
            original = result[str(scale)]
            light = replay(scale, light_sizes, dict(env, LOOM_PROOF_WHITE_HOST="1"))
            if light["status"] == "equal":
                original["whiteHost"] = light
            else:
                result[str(scale)] = dict(light, host="white", original=original)
    statuses = {result[s]["status"] for s in names}
    result["status"] = "different" if "different" in statuses else "equal" if statuses == {"equal"} else "unavailable"
    return result


class Difference(Exception):
    pass


def select_pages(rows, previous, causes, corpus=None):
    with previous.open(encoding="utf-8") as source:
        prior = {page_name(row["page"]): row for row in map(json.loads, source)
                 if row.get("recorded") is not False}
    selected = []
    missing = set(causes)
    for row in rows:
        if not row["recorded"]:
            continue
        old = prior.get(page_name(row["page"]))
        if old is None:
            raise ValueError(f"no prior result for {row['page']}")
        label = first_cause(old, Path(row["bundle"]), projection_directory(row, corpus))
        if label in causes:
            selected.append(row)
            missing.discard(label)
    if missing:
        raise ValueError(f"no pages for {', '.join(sorted(missing))}")
    return selected


def main():
    parser = argparse.ArgumentParser()
    for name in ("manifest", "swift", "rust", "output"):
        parser.add_argument(name, type=Path)
    cache = parser.add_mutually_exclusive_group()
    cache.add_argument("--swift-frames", type=Path, default=os.environ.get("LOOM_SWIFT_FRAMES", default_store()))
    cache.add_argument("--no-swift-frames", dest="swift_frames", action="store_const", const=None)
    parser.add_argument("--picture-catalog", type=Path, default=os.environ.get("LOOM_PROOF_PICTURE_CATALOG"))
    parser.add_argument("--cause", action="append", help="exact first-causes.tsv label, repeat for multiple groups")
    parser.add_argument("--previous", type=Path, help="prior full pixel results JSONL for --cause")
    parser.add_argument("--jobs", type=int, default=2)
    parser.add_argument("--timeout", type=int, default=240)
    args = parser.parse_args()
    if bool(args.cause) != bool(args.previous):
        parser.error("use --cause with --previous RESULTS.jsonl")
    if args.picture_catalog is not None:
        catalog = args.picture_catalog.resolve()
        if not all((catalog / variant).is_dir() for variant in ("day", "night")):
            parser.error("picture catalog must contain day and night directories")
        os.environ["LOOM_PROOF_PICTURE_CATALOG"] = str(catalog)
    if args.swift.samefile(args.rust):
        parser.error("the pixel proof requires independent Swift and Rust executables")
    if args.timeout < 1:
        parser.error("timeout must be positive")
    if not 1 <= args.jobs <= 5:
        parser.error("jobs must be between 1 and 5")
    counts = dict(equal=0, different=0, unavailable=0)
    unrecorded = nonuniform = 0
    swift, rust = args.swift.resolve(), args.rust.resolve()
    corpus = args.manifest.resolve().parent

    @functools.cache
    def libraries():
        return linked_libraries(swift, os.environ)

    def run(row):
        result = page(row, swift, rust, args.timeout, corpus, args.swift_frames, libraries)
        if row["recorded"] and (label := first_cause(result, Path(row["bundle"]))):
            result["firstCause"] = label
        return result

    with args.manifest.open(encoding="utf-8") as source:
        rows = list(map(json.loads, source))
    if args.cause:
        try:
            rows = select_pages(rows, args.previous, args.cause, corpus)
        except ValueError as error:
            parser.error(str(error))
    with args.output.open("x", encoding="utf-8", buffering=1) as output, ThreadPoolExecutor(args.jobs) as workers:
        for result in workers.map(run, rows):
            print(json.dumps(result, ensure_ascii=False), file=output)
            counts[result["status"]] += 1
            if result.get("recorded") is False:
                unrecorded += 1
            elif result["status"] == "equal" and visible(result):
                nonuniform += 1
    total = sum(counts.values()) - unrecorded
    print(f'{nonuniform}/{total} recorded pages equal at both scales with nonuniform drawing, '
          f'{counts["equal"] - nonuniform} equal without visible drawing at both scales, {counts["different"]} different, '
          f'{counts["unavailable"] - unrecorded} unavailable, {unrecorded} inputs not recorded')
    return 0 if nonuniform and nonuniform == len(rows) else 1


if __name__ == "__main__":
    raise SystemExit(main())
