import struct
import unittest

from sample_frames import sample_frames


class SampleFrameTests(unittest.TestCase):
    def test_complete_frames_keep_all_sample_bits(self):
        samples = bytes.fromhex("000000800000c07f")
        self.assertEqual(sample_frames(b"", "Swift"), [])
        self.assertEqual(sample_frames(struct.pack("<II", 0, len(samples)) + samples, "Swift"), [b"", samples])

    def test_partial_final_frame_is_not_a_matching_shorter_frame(self):
        sample = struct.pack("<f", 0.5)
        self.assertEqual(sample_frames(struct.pack("<I", 4) + sample, "Swift"), [sample])
        with self.assertRaisesRegex(SystemExit, "Rust: .*needs 8 bytes, got 4"):
            sample_frames(struct.pack("<I", 8) + sample, "Rust")

    def test_short_header_after_a_complete_frame(self):
        for size in (1, 2, 3):
            with self.subTest(size=size), self.assertRaisesRegex(SystemExit, "header at byte 4"):
                sample_frames(bytes(4 + size), "Rust")

    def test_partial_sample_in_a_complete_frame(self):
        with self.assertRaisesRegex(SystemExit, "whole f32 samples"):
            sample_frames(struct.pack("<I", 3) + b"abc", "Swift")
