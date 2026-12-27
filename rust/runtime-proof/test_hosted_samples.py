import base64
import gzip
import json
from pathlib import Path
import struct
import tempfile
import unittest

from hosted_samples import prepare_samples
from picture_catalog import picture_key, validate


class HostedSampleTests(unittest.TestCase):
    def test_only_audited_visible_media_get_sized_samples(self):
        def element(index, kind, name, width):
            rect = b",".join(b"d" + struct.pack(">d", n).hex().encode() for n in (3, 4, width, 20))
            path = f"0\t@{index}\t".encode()
            return (path + b"display.0\t[s" + base64.b64encode(kind) + b",[" + rect + b"],n]\n" +
                    path + b"paint.image\ts" + base64.b64encode(name) + b"\n")

        frame = (element(0, b"media", b"child", 40) + element(1, b"media", b"child", 50) +
                 element(2, b"media", b"live", 80) + element(3, b"image", b"child", 90) +
                 element(4, b"media", b"child", 0) + element(5, b"media", b"small", 10))
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            with gzip.open(root / "steps.gz", "wb") as stream:
                stream.write(struct.pack("<II", 0, len(frame)) + frame)
            (root / "steps").write_text("1")
            result = dict(page="/test/generated/parent.loom", bundle=str(root), projection=str(root),
                          status="equal", **{s: dict(status="equal", unboundMedia=["child"]) for s in "12"})
            result["1"]["unboundMedia"].append("small")
            pack = root / "pack"
            prepare_samples([result], pack)
            images = json.loads((pack / "page-keys.json").read_text())["generated/parent.loom"]["images"]
            self.assertEqual(len(images), 10)
            self.assertEqual({(e["mode"], e["scale"], picture_key(e)) for e in images},
                             {(mode, scale, picture_key(dict(name="child", width=w, height=20)))
                              for mode in ("day", "night") for scale in (1, 2) for w in (40, 50)} |
                             {(mode, 1, picture_key(dict(name="small", width=10, height=20)))
                              for mode in ("day", "night")})
            for entry in images:
                file = pack / entry["file"]
                validate(file)
                data = file.read_bytes()
                self.assertGreater(len(set(data[i:i+4] for i in range(20, len(data), 4))), 1)
