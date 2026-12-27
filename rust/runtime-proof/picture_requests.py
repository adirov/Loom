"""Collect named image requests for a page's host from the recorded Swift projection."""

import argparse
import base64
import gzip
import json
import math
from pathlib import Path
import re
import struct


MAX_PACKET = 64 << 20
IMAGE = re.compile(rb"^\d+\t([^\t]+)\tdisplay\.\d+\t\[(?:saW1hZ2U=|image),\[((?:d[0-9a-f]{16},){3}d[0-9a-f]{16})\]", re.M)
MEDIA = re.compile(rb"^\d+\t([^\t]+)\tdisplay\.\d+\t\[(?:sbWVkaWE=|media),\[((?:d[0-9a-f]{16},){3}d[0-9a-f]{16})\]", re.M)
NAME = re.compile(rb"^\d+\t([^\t]+)\tpaint\.(image|text|checkmark)\ts([A-Za-z0-9+/=]+)$", re.M)


def packet(stream):
    header = stream.read(4)
    if len(header) != 4:
        raise ValueError("incomplete projection length")
    length, = struct.unpack("<I", header)
    if length > MAX_PACKET:
        raise ValueError("oversized projection packet")
    data = stream.read(length)
    if len(data) != length:
        raise ValueError("incomplete projection packet")
    return data


def frame_requests(frame, pattern=IMAGE):
    names = {}
    marks = {}
    for path, field, value in NAME.findall(frame):
        if field == b"checkmark":
            marks[path] = value
        elif field == b"image" or path not in names:
            names[path] = value
    for match in pattern.finditer(frame):
        requested = [value for value in (names.get(match[1]), marks.get(match[1])) if value]
        if not requested:
            continue
        dimensions = match[2].split(b",")[2:]
        width, height = (struct.unpack(">d", bytes.fromhex(value[1:].decode()))[0] for value in dimensions)
        if not math.isfinite(width) or not math.isfinite(height):
            raise ValueError("invalid image dimensions")
        if width > 0 and height > 0:
            for value in requested:
                yield base64.b64decode(value, validate=True).decode(), width, height


DISPLAY = re.compile(rb"^\d+\t[^\t]+\tdisplay\.\d+\t\[(?:text|group|sdGV4dA==|sZ3JvdXA=),[^\n]+", re.M)
SPAN_IMAGE = re.compile(rb"\[(saW1hZ2U=|sZW1vamk=),s([A-Za-z0-9+/=]+)\]")


def inline_names(frame):
    for command in DISPLAY.finditer(frame):
        for match in SPAN_IMAGE.finditer(frame, command.start(), command.end()):
            name = base64.b64decode(match[2], validate=True).decode()
            if match[1] == b"sZW1vamk=":
                if name in ("image:", "lottie:") or re.fullmatch(r"(emoji|sticker):[0-9]+", name):
                    continue
            yield name


def requests(projection, steps, inline=None, pattern=IMAGE):
    entries = set()
    with gzip.open(projection, "rb") as stream:
        for _ in range(steps):
            packet(stream)
            frame = packet(stream)
            entries.update(frame_requests(frame, pattern))
            if inline is not None:
                inline.update(inline_names(frame))
        if stream.read(1):
            raise ValueError("unexpected extra projection steps")
    for name, width, height in sorted(entries):
        for scale in (1, 2):
            yield dict(name=name, width=width, height=height, scale=scale)


def page_requests(row, corpus):
    bundle = Path(row["bundle"])
    root = Path(row.get("corpus", corpus))
    directory = Path(row.get("projection", root / "projection" / bundle.name))
    inline = set()
    images = list(requests(directory / "steps.gz", int((bundle / "steps").read_text()), inline))
    return dict(page=row["page"], bundle=str(bundle), requests=images, inline=sorted(inline))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    args = parser.parse_args()
    corpus = args.manifest.resolve().parent
    with args.manifest.open() as rows:
        for row in map(json.loads, rows):
            if not row["recorded"]:
                continue
            print(json.dumps(page_requests(row, corpus)))


if __name__ == "__main__":
    main()
