import base64
import gzip
import json
from pathlib import Path, PureWindowsPath
import struct
from tempfile import TemporaryDirectory
import unittest

from picture_catalog import catalog_for, prepare, prepare_recording
from first_causes import page_name


class PictureCatalogTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.output = self.folder / "catalog"
        self.shared = self.folder / "shared"
        self.key = "peer:1".encode().hex()
        self.packet = struct.pack("<4sIId4B", b"LPIB", 1, 1, 2, 0, 0, 1, 255)
        for mode in ("day", "night"):
            directory = self.shared / mode
            directory.mkdir(parents=True)
            (directory / self.key).write_bytes(self.packet)
        (self.folder / "host").write_bytes(self.packet[:-2] + bytes([2, 255]))
        self.entry = dict(mode="day", scale=1, name="peer:1", file="host")

    def test_overrides_are_local_to_one_bundle_appearance_and_scale(self):
        prepare(self.output, [self.shared], self.folder, {"12": [self.entry]})
        for bundle in ("12", "13"):
            for scale in (1, 2):
                catalog = catalog_for(self.output, Path(bundle), scale)
                for mode in ("day", "night"):
                    image = catalog / mode / self.key
                    expected = 2 if (bundle, scale, mode) == ("12", 1, "day") else 1
                    self.assertEqual(image.read_bytes()[-2], expected)
        self.assertEqual((self.shared / "day" / self.key).read_bytes(), self.packet)

    def test_same_bitmap_requested_at_two_layout_sizes_has_one_binding(self):
        data = (self.folder / "host").read_bytes()
        (self.folder / "second").write_bytes(data)
        rows = [self.entry, dict(self.entry, file="second")]
        prepare(self.output, [], self.folder, {"12": rows})
        catalog = catalog_for(self.output, Path("12"), 1)
        self.assertEqual((catalog / "day" / self.key).read_bytes(), data)

    def test_variants_use_requested_point_bits_before_photo_decode(self):
        (self.folder / "other").write_bytes(self.packet)
        rows = [dict(self.entry, width=77 + 1 / 3, height=77),
                dict(self.entry, width=320, height=338, file="other")]
        prepare(self.output, [self.shared], self.folder, {"12": rows})
        day = catalog_for(self.output, Path("12"), 1) / "day"
        for width, height, value in [(77 + 1 / 3, 77, 2), (320, 338, 1)]:
            key = b"\x1f" + struct.pack(">d", width).hex().encode() + b"x" + struct.pack(">d", height).hex().encode() + b"\x1fpeer:1"
            self.assertEqual((day / key.hex()).read_bytes()[-2], value)
        self.assertEqual((day / self.key).read_bytes(), self.packet)

    def test_rejects_incomplete_invalid_and_conflicting_variant_requests(self):
        (self.folder / "other").write_bytes(self.packet)
        entry = dict(self.entry, width=22.25, height=22)
        for rows in ([dict(self.entry, width=22)], [dict(entry, height=0)], [dict(entry, width=True)],
                     [dict(entry, height=float("inf"))], [dict(entry, width=float("nan"))],
                     [dict(entry, name="a" * 120)], [entry, dict(entry, file="other")]):
            with self.assertRaises(ValueError):
                prepare(self.output, [], self.folder, {"12": rows})
            self.assertFalse(self.output.exists())

    def test_recording_maps_compressed_host_packets_by_source_path(self):
        (self.folder / "stored.gz").write_bytes(gzip.compress(self.packet))
        pages = {"generated/a.loom": dict(bundle="12", images=[dict(self.entry, file="stored")])}
        records = [dict(recorded=False), dict(page="/new/generated/a.loom", bundle="/bundles/42", recorded=True)]
        self.assertEqual(prepare_recording(self.output, [], self.folder, pages, records), 1)
        self.assertEqual((self.output / "bundles/42/1/day" / self.key).read_bytes(), self.packet)
        self.assertFalse((self.output / "bundles/12").exists())

    def test_windows_recording_maps_page_and_bundle_to_canonical_catalog(self):
        page = str(PureWindowsPath("C:/new/generated/a.loom"))
        bundle = str(PureWindowsPath("C:/proof/bundles/42"))
        pages = {"generated/a.loom": dict(images=[self.entry])}
        records = [dict(page=page, bundle=bundle, recorded=True)]
        self.assertEqual(prepare_recording(self.output, [], self.folder, pages, records), 1)
        packet = self.output / "bundles/42/1/day" / self.key
        self.assertEqual(packet.read_bytes(), (self.folder / "host").read_bytes())

    def test_recording_rejects_duplicate_bundle_across_path_formats(self):
        pages = {"generated/a.loom": dict(images=[self.entry])}
        records = [dict(page="/new/generated/a.loom", bundle="/proof/bundles/42", recorded=True),
                   dict(page=str(PureWindowsPath("C:/new/generated/a.loom")),
                        bundle=str(PureWindowsPath("C:/proof/bundles/42")), recorded=True)]
        with self.assertRaisesRegex(ValueError, "duplicate recording bundle"):
            prepare_recording(self.output, [], self.folder, pages, records)
        self.assertFalse(self.output.exists())

    def test_unmapped_recording_bundle_still_reserves_its_identifier(self):
        first = dict(page="/first/generated/a.loom", bundle="/first/bundles/42", recorded=True)
        second = dict(page="/second/generated/b.loom",
                      bundle=str(PureWindowsPath("C:/second/bundles/42")), recorded=True)
        for pages in ({}, {"generated/b.loom": dict(images=[self.entry])}):
            for records in ([first, second], [second, first]):
                with self.subTest(pages=pages, records=records):
                    with self.assertRaisesRegex(ValueError, "duplicate recording bundle"):
                        prepare_recording(self.output, [], self.folder, pages, records)
                    self.assertFalse(self.output.exists())

    def test_unrecorded_rows_do_not_reserve_bundle_identifiers(self):
        page = "generated/b.loom"
        pages = {page: dict(images=[self.entry])}
        records = [dict(recorded=False, page="generated/a.loom", bundle="/first/bundles/42"),
                   dict(recorded=True, page=page, bundle="/second/bundles/42"),
                   dict(recorded=True, page="generated/c.loom", bundle="/second/bundles/43")]
        self.assertEqual(prepare_recording(self.output, [], self.folder, pages, records), 1)
        self.assertEqual((self.output / "bundles/42/1/day" / self.key).read_bytes(),
                         (self.folder / "host").read_bytes())
        self.assertFalse((self.output / "bundles/43").exists())

    def test_page_names_keep_marker_priority_and_posix_paths(self):
        paths = [
            (str(PureWindowsPath("C:/work/telegram/packages/ChatUI/Sources/Loom/a.loom")),
             "telegram/packages/ChatUI/Sources/Loom/a.loom"),
            (str(PureWindowsPath("//server/share/generated/a.loom")), "generated/a.loom"),
            ("C:/work/generated/a.loom", "generated/a.loom"),
            ("generated/a.loom", "generated/a.loom"),
            ("/work/generated/literal\\name.loom", "generated/literal\\name.loom"),
            ("/work/custom/a.loom", "/work/custom/a.loom"),
        ]
        for path, expected in paths:
            with self.subTest(path=path):
                self.assertEqual(page_name(path), expected)

    def test_sample_images_extend_the_recording_without_replacing_a_host_binding(self):
        samples = self.folder / "samples"
        samples.mkdir()
        (samples / "host.gz").write_bytes(gzip.compress(self.packet))
        page = "generated/a.loom"
        records = [dict(page="/new/" + page, bundle="/bundles/42", recorded=True)]
        original = {page: dict(images=[self.entry])}
        index = samples / "page-keys.json"
        index.write_text(json.dumps(original))
        with self.assertRaisesRegex(ValueError, "conflicting host images"):
            prepare_recording(self.output, [], self.folder, original, records, [samples])
        self.assertFalse(self.output.exists())
        index.write_text(json.dumps({page: dict(images=[dict(self.entry, name="peer:2")])}))
        self.assertEqual(prepare_recording(self.output, [], self.folder, original, records, [samples]), 1)
        folder = self.output / "bundles/42/1/day"
        self.assertEqual((folder / self.key).read_bytes(), (self.folder / "host").read_bytes())
        self.assertEqual((folder / "peer:2".encode().hex()).read_bytes(), self.packet)

    def test_named_samples_follow_projected_images_only(self):
        samples = Path(__file__).with_name("samples")
        images = json.loads((samples / "images.json").read_text())
        name = "duck-frost:duck-blue-rest@121.0x121.0"
        records = []
        for bundle, icon in (("42", name), ("43", "other")):
            directory = self.folder / "bundles" / bundle
            directory.mkdir(parents=True)
            (directory / "steps").write_text("1")
            projection = self.folder / "projection" / bundle
            projection.mkdir(parents=True)
            frame = b"0\t@1\tdisplay.2\t[image,[" + b",".join([b"d405e400000000000"] * 4) + b"]]\n"
            frame += b"0\t@1\tpaint.image\ts" + base64.b64encode(icon.encode()) + b"\n"
            (projection / "steps.gz").write_bytes(gzip.compress(struct.pack("<II", 0, len(frame)) + frame))
            records.append(dict(page="generated/" + bundle, bundle=str(directory), recorded=True))
        self.assertEqual(prepare_recording(self.output, [], samples, images, records), 1)
        self.assertFalse((self.output / "bundles/43").exists())
        for scale in (1, 2):
            folder = catalog_for(self.output, Path("42"), scale)
            for mode in ("day", "night"):
                packet = (folder / mode / name.encode().hex()).read_bytes()
                self.assertEqual(struct.unpack_from("<4sIId", packet), (b"LPIB", 121 * scale, 121 * scale, scale))
                alpha = packet[23::4]
                self.assertEqual((min(alpha), max(alpha)), (0, 255))

        shared = self.shared / "day" / name.encode().hex()
        shared.write_bytes(self.packet)
        output = self.folder / "extended"
        prepare_recording(output, [self.shared], self.folder, {}, records, [samples])
        catalog = catalog_for(output, Path("42"), 1)
        self.assertEqual((catalog / "day" / shared.name).read_bytes(), self.packet)
        self.assertEqual((catalog / "night" / shared.name).read_bytes(),
                         (self.output / "bundles/42/1/night" / shared.name).read_bytes())

    def test_recording_rejects_ambiguous_bundles_and_escaping_paths(self):
        record = dict(page="/new/generated/a.loom", bundle="/bundles/42", recorded=True)
        for count, file in [(2, "host"), (1, "../host"), (1, "/host")]:
            pages = {"generated/a.loom": dict(images=[dict(self.entry, file=file)])}
            with self.assertRaises(ValueError):
                prepare_recording(self.output, [], self.folder, pages, [record] * count)
            self.assertFalse(self.output.exists())

    def test_rejects_conflicting_images_and_truncated_rows_atomically(self):
        (self.folder / "another").write_bytes(self.packet)
        (self.folder / "broken").write_bytes(self.packet[:-1])
        for rows in ([self.entry, dict(self.entry, file="another")], [dict(self.entry, file="broken")]):
            with self.assertRaises(ValueError):
                prepare(self.output, [], self.folder, {"12": rows})
            self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
