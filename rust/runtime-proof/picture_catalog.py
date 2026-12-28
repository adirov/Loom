"""Freeze shared and page-specific host images for the two pixel recorders."""

import argparse
import filecmp
from collections import defaultdict
import gzip
import json
import math
import os
from pathlib import Path, PurePosixPath
import shutil
import struct
import tempfile


def validate(path):
    with path.open("rb") as stream:
        header = stream.read(20)
        if len(header) != 20:
            raise ValueError(f"incomplete picture header in {path}")
        magic, width, height, scale = struct.unpack("<4sIId", header)
        if (magic != b"LPIB" or not (1 <= width <= 4096 and 1 <= height <= 4096)
                or not 0.125 <= scale <= 16 or path.stat().st_size != 20 + width * height * 4):
            raise ValueError(f"invalid picture {path}")


def catalog_for(root, bundle, scale):
    local = root / "bundles" / bundle.name / str(scale)
    return local if local.is_dir() else root


def picture_key(entry):
    name = entry["name"].encode()
    if not 0 < len(name) <= 120 or b"\0" in name:
        raise ValueError("invalid picture name")
    if "width" in entry or "height" in entry:
        def bits(value):
            if type(value) not in (int, float) or not 0 < value < math.inf:
                raise ValueError("invalid requested picture dimension")
            try:
                return struct.unpack(">Q", struct.pack(">d", value))[0]
            except (OverflowError, struct.error) as error:
                raise ValueError("invalid requested picture dimension") from error
        width, height = bits(entry.get("width")), bits(entry.get("height"))
        name = f"\x1f{width:x}x{height:x}\x1f".encode() + name
        if len(name) > 120:
            raise ValueError("oversized picture variant")
    return name.hex()


def prepare(root, shared, packets, rows):
    if root.exists():
        raise ValueError("output already exists")
    root.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=root.parent) as temp:
        staged = Path(temp) / "catalog"
        sources = {}
        for mode in ("day", "night"):
            folder = staged / mode
            folder.mkdir(parents=True)
            for catalog in shared:
                for source in (catalog / mode).iterdir():
                    name = bytes.fromhex(source.name)
                    if not 0 < len(name) <= 120 or name.hex() != source.name:
                        raise ValueError("invalid shared image name")
                    validate(source)
                    shutil.copyfile(source, folder / source.name)

        for bundle, entries in rows.items():
            if not bundle.isascii() or not bundle.isdecimal():
                raise ValueError("invalid bundle identifier")
            pictures = defaultdict(set)
            for entry in entries:
                mode, scale = entry["mode"], entry["scale"]
                if mode not in ("day", "night") or type(scale) is not int or scale not in (1, 2):
                    raise ValueError("invalid picture variant")
                path = (packets / entry["file"]).resolve(strict=True)
                if not path.is_relative_to(packets.resolve()):
                    raise ValueError("picture outside the packet directory")
                pictures[scale, mode, picture_key(entry)].add(path)
            for (scale, mode, key), paths in pictures.items():
                source, *alternatives = sorted(paths)
                if source not in sources:
                    validate(source)
                for other in alternatives:
                    validate(other)
                    if not filecmp.cmp(source, other, shallow=False):
                        raise ValueError(f"conflicting host images for bundle {bundle} at {scale}x, {mode}, {key}")
                dest = staged / "bundles" / bundle / str(scale)
                if not dest.exists():
                    for variant in ("day", "night"):
                        shutil.copytree(staged / variant, dest / variant, copy_function=os.link)
                image = dest / mode / key
                image.unlink(missing_ok=True)
                if source in sources:
                    os.link(sources[source], image)
                else:
                    shutil.copyfile(source, image)
                    sources[source] = image
        staged.rename(root)


def unpack_packet(packets, name, output):
    if not name or Path(name).name != name or name in (".", ".."):
        raise ValueError("invalid packet filename")
    source = packets / name
    if source.is_file():
        if not source.resolve().is_relative_to(packets.resolve()):
            raise ValueError("picture outside the packet directory")
        validate(source)
        shutil.copyfile(source, output)
    else:
        compressed = (packets / (name + ".gz")).resolve(strict=True)
        if not compressed.is_relative_to(packets.resolve()):
            raise ValueError("picture outside the packet directory")
        with gzip.open(compressed, "rb") as stream:
            data = stream.read((64 << 20) + 21)
        if len(data) > (64 << 20) + 20:
            raise ValueError("oversized compressed image")
        output.write_bytes(data)


def prepare_recording(root, shared, packets, pages, manifest, samples=(), corpus=None):
    from first_causes import page_name, recording_path
    from picture_requests import page_requests

    catalogs = [(packets, pages)]
    for source in samples:
        index = source / "page-keys.json"
        if not index.exists():
            index = source / "images.json"
        catalogs.append((source, json.loads(index.read_text())))
    named = defaultdict(list)
    by_page = []
    for source, index in catalogs:
        if isinstance(index, dict):
            by_page.append((source, index))
            continue
        for entry in index:
            mode, key = entry["mode"], picture_key(entry)
            if mode not in ("day", "night"):
                raise ValueError("invalid picture variant")
            if not any((base / mode / key).is_file() for base in shared):
                named[entry["name"]].append((source, entry))
    rows = {}
    files = {}
    seen = set()
    for record in manifest:
        if not record["recorded"]:
            continue
        key = page_name(record["page"])
        bundle = PurePosixPath(recording_path(record["bundle"])).name
        if bundle in seen:
            raise ValueError("duplicate recording bundle")
        seen.add(bundle)
        entries = []
        for source, index in by_page:
            if key in index:
                rows[bundle] = []
                entries.extend((source, entry) for entry in index[key]["images"])
        if named:
            requests = page_requests(record, corpus or Path(record["bundle"]).parent.parent)
            names = {r["name"] for r in requests["requests"]}.union(requests["inline"])
            for name in sorted(names & named.keys()):
                entries.extend(named[name])
        for source, entry in entries:
            local = files.setdefault((source, entry["file"]), str(len(files)))
            rows.setdefault(bundle, []).append(dict(entry, file=local))
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        for (source, name), local in files.items():
            unpack_packet(source, name, folder / local)
        prepare(root, shared, folder, rows)
    return len(rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("packets", type=Path)
    parser.add_argument("index", type=Path)
    parser.add_argument("--shared", action="append", type=Path, default=[])
    parser.add_argument("--manifest", type=Path, help="match page keys or projected image names to local recording bundles")
    parser.add_argument("--samples", action="append", type=Path, default=[],
                        help="additional host packets with page-keys.json or images.json, repeatable")
    args = parser.parse_args()
    if args.samples and not args.manifest:
        parser.error("--samples requires --manifest")
    index = json.loads(args.index.read_text())
    if args.manifest:
        with args.manifest.open() as manifest:
            prepare_recording(args.output, args.shared, args.packets, index, map(json.loads, manifest),
                              args.samples, args.manifest.resolve().parent)
    else:
        prepare(args.output, args.shared, args.packets, index)


if __name__ == "__main__":
    main()
