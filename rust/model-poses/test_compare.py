import contextlib
import io
import runpy
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().with_name("compare.py")


class ReferenceArchive:
    def __enter__(self):
        return self

    def __exit__(self, *args):
        pass

    def extractall(self, out, *, filter):
        if filter != "data":
            raise AssertionError(filter)
        source = Path(out) / "Sources/Loom3D/Portable/ModelAsset3D.swift"
        source.parent.mkdir(parents=True)
        source.write_text("public enum ModelLibrary {}\n", encoding="utf-8")


def inputs(path):
    data = Path(path).read_bytes()
    offset = 0
    blocks = []
    while offset < len(data):
        size, = struct.unpack_from("<I", data, offset)
        offset += 4
        blocks.append(data[offset:offset + size])
        offset += size
    return [(name.decode(), *struct.unpack_from("<II", payload, 16), steps.decode().splitlines())
            for name, payload, steps in zip(blocks[::3], blocks[1::3], blocks[2::3])]


def complete(path, accepted=False):
    lines = []
    for name, mesh_count, joint_count, steps in inputs(path):
        if not accepted:
            lines.append(f"{name} refused")
            continue
        lines.extend(f"{name} {label} 0 cbf29ce484222325" for label in ("bounds", "clips", *(f"submesh{i}" for i in range(mesh_count))))
        if joint_count:
            lines.append(f"{name} part0 0 cbf29ce484222325")
        for at, step in enumerate(steps):
            operation = step.split()[0]
            prefix = f"{name} {at} {operation}"
            if operation in ("pose", "bounds"):
                lines.append(f"{prefix} 0 cbf29ce484222325")
            elif operation == "morph":
                lines.extend(f"{prefix}{i} 0 cbf29ce484222325" for i in range(mesh_count))
            lines.append(f"{prefix} state 0 cbf29ce484222325")
    return lines


class ComparisonTests(unittest.TestCase):
    def run_tool(self, change=lambda lines, language: lines, *, accepted=False, error=None):
        with tempfile.TemporaryDirectory() as out:
            def fixture_run(argv, **kwargs):
                program = Path(argv[0]).stem
                if program in ("swift-reference", "compare"):
                    language = "swift" if program == "swift-reference" else "rust"
                    lines = change(complete(argv[1], accepted), language)
                    Path(f"{argv[1]}.{language}.txt").write_text("\n".join(lines) + "\n" if lines else "", encoding="utf-8")
                return subprocess.CompletedProcess(argv, 0)

            stdout = io.StringIO()
            with patch.object(sys, "argv", [str(SCRIPT), out, "--models", "2", "--jobs", "1"]), \
                    patch("subprocess.check_output", return_value=b""), patch("subprocess.run", side_effect=fixture_run), \
                    patch("tarfile.open", return_value=ReferenceArchive()), contextlib.redirect_stdout(stdout):
                if error:
                    with self.assertRaisesRegex(SystemExit, error):
                        runpy.run_path(str(SCRIPT), run_name="__main__")
                    self.assertNotIn("zero differences", stdout.getvalue())
                else:
                    runpy.run_path(str(SCRIPT), run_name="__main__")
                    self.assertIn("zero differences", stdout.getvalue())

    def test_explicit_refusals_and_complete_accepted_models(self):
        self.run_tool()
        self.run_tool(accepted=True)

    def test_missing_and_duplicated_models(self):
        self.run_tool(lambda lines, _: lines[:1], error="incomplete replies for r1")
        self.run_tool(lambda lines, _: [lines[0], lines[0]], error="duplicate reply r0 refused")
        self.run_tool(lambda lines, _: [], error="incomplete replies for r0")

    def test_unknown_model(self):
        self.run_tool(lambda lines, _: [lines[0], "unknown refused"], error="unexpected model unknown")

    def test_missing_state_and_pose(self):
        for label in (" state ", " pose 0 ", " submesh0 ", " morph0 "):
            with self.subTest(label=label):
                def omit(lines, _):
                    index = next(i for i, line in enumerate(lines) if label in line)
                    return lines[:index] + lines[index + 1:]
                self.run_tool(omit, accepted=True, error="incomplete replies for r0")

    def test_unknown_reply_label(self):
        self.run_tool(lambda lines, _: lines + ["r0 bogus 0 cbf29ce484222325"], accepted=True, error="unexpected replies for r0")

    def test_mixed_refusal(self):
        self.run_tool(lambda lines, _: lines + ["r0 refused"], accepted=True, error="refusal mixed with replies for r0")

    def test_different_checksums_still_fail(self):
        def change(lines, language):
            if language == "rust":
                lines[0] = lines[0].rsplit(" ", 1)[0] + " 0"
            return lines
        self.run_tool(change, accepted=True, error="differences in")


if __name__ == "__main__":
    unittest.main()
