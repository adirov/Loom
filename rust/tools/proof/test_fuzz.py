import pathlib
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import fuzz


class PackageCountsTests(unittest.TestCase):
    def check_case(self, swift_mode="complete", rust_mode="complete", only=("json",)):
        def offsets(start, count, mode):
            if mode == "empty":
                return range(start, start)
            if mode == "short":
                return range(start + 1, start + count)
            if mode == "extra":
                return range(start, start + count + 1)
            return range(start, start + count)

        with tempfile.TemporaryDirectory() as temp:
            root = pathlib.Path(temp)
            (root / "Tests/LoomFuzzTests").mkdir(parents=True)

            def run(args, **kwargs):
                if args[0] == "swift":
                    env = kwargs["env"]
                    lines = []
                    for job in env["LOOM_FUZZ_JOBS"].split(","):
                        if not job:
                            continue
                        target, seed, start, count = job.split(":")
                        lines += [f"{target}\t{seed}\t{i}\t61\n" for i in offsets(int(start), int(count), swift_mode)]
                    pathlib.Path(env["LOOM_FUZZ_DUMP"]).write_text("".join(lines), encoding="utf-8")
                    return subprocess.CompletedProcess(args, 0, b"", b"")
                target, seed, start, count = args[2:]
                lines = [f"{i}\t61\n" for i in offsets(int(start), int(count), rust_mode)]
                if rust_mode == "different":
                    lines = [line.replace("\t61", "\t62") for line in lines]
                return subprocess.CompletedProcess(args, 0, "".join(lines).encode("utf-8"), b"")

            with patch.object(fuzz.subprocess, "run", side_effect=run):
                return fuzz.compare_package("rust", root, root / "scratch", 2, list(only))

    def test_complete_equal_inputs_pass(self):
        self.assertTrue(self.check_case())

    def test_empty_rust_output_fails(self):
        self.assertFalse(self.check_case(rust_mode="empty"))

    def test_matching_incomplete_outputs_fail(self):
        self.assertFalse(self.check_case(swift_mode="short", rust_mode="short"))

    def test_matching_empty_outputs_fail(self):
        self.assertFalse(self.check_case(swift_mode="empty", rust_mode="empty"))

    def test_matching_extra_outputs_fail(self):
        self.assertFalse(self.check_case(swift_mode="extra", rust_mode="extra"))

    def test_changed_input_fails(self):
        self.assertFalse(self.check_case(rust_mode="different"))

    def test_unknown_package_target_fails(self):
        self.assertFalse(self.check_case(only=("not-a-target",)))


if __name__ == "__main__":
    unittest.main()
