import argparse
import json
import os
from pathlib import Path
import struct
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[2] / "runtime-proof"))
import check_software as software


def check(swift, native, root):
    os.environ.update(TZ="UTC", LC_ALL="C", SWIFT_DETERMINISTIC_HASHING="1",
                      LOOM_PROOF_DRAWING_HOSTS="1", LOOM_CAPTURE_RETAIN_RESOURCES="1",
                      LOOM_PROOF_PICTURE_CATALOG=str(root))
    tile = struct.pack("<4sIId", b"LPIB", 12, 12, 1.) + bytes((255, 0, 0, 255, 0, 255, 0, 255)) * 72
    for folder in ("day", "night"):
        (root / folder).mkdir()
        for key in ("tile", "tile:1"):
            (root / folder / key.encode().hex()).write_bytes(tile)
    software.LOOKS = (("light", "ltr"), ("dark", "ltr"), ("light", "rtl"), ("dark", "rtl"))
    settings = [(theme, direction, scale) for theme, direction in software.LOOKS for scale in (1, 2)]
    failures = 0
    count = 0
    for case in (HERE / "rich_text.txt").read_text(encoding="utf-8").strip().split("\n\n"):
        header, content = case.split("\n", 1)
        name, *expected = header.split()
        state, _, view = content.rpartition("\n")
        source = root / (name + ".loom")
        source.write_text(state + "\nZStack { " + view + " }.frame(width: 128, height: 64).background(.background)\n",
                          encoding="utf-8")
        source.with_suffix(".mock.json").write_text(json.dumps(dict(width=128, height=64)))
        bundle = root / name
        values = software.measure(swift, native, source, bundle)
        pixels = (bundle / "frame").read_bytes()[20:]
        if pixels == pixels[:4] * (len(pixels) // 4):
            raise ValueError(f"{name} has a blank Swift reference")
        for key, value, limit in zip(settings, values, expected, strict=True):
            count += 1
            got = f"{value.changed}/{value.peak}" if isinstance(value, software.Drawn) else value
            if got != limit:
                print(name, *key, "expected", limit, "got", got)
                failures += 1
    print(count, "frames,", failures, "differences from the recorded counts")
    return failures == 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Compare the changed pixel count and peak RGBA difference with Swift on GPUI CPU.")
    parser.add_argument("swift", type=Path, help="loom-runtime-record with LOOM_PIXEL_PROOF=1")
    parser.add_argument("native", type=Path, help="loom-proof-software from runtime-proof/native/build.py")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        sys.exit(0 if check(args.swift, args.native, Path(folder)) else 1)
