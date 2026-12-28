import argparse
from contextlib import chdir
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from bench import documents, executable


class BenchPathsTests(unittest.TestCase):
    def test_tracked_screens_keep_their_names_and_batches(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            self.assertEqual(list(documents(root)), [])
            pages = root / "Chat pages"
            pages.mkdir()
            screens = [pages / f"Экраны {i}.loom" for i in range(9)]
            for path in [*screens, pages / "Chat list.mock.loom", pages / "Chat list.test.loom"]:
                path.touch()
            subprocess.run(["git", "add", "--", pages.name], cwd=root, check=True)
            (pages / "untracked.loom").touch()
            names = list(map(str, screens))
            self.assertEqual(list(documents(root)), [names[:8], names[8:]])

    def test_program_is_absolute_before_entering_fixtures(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            name = "loom-test-bench" + Path(sys.executable).suffix
            program = root / "bin" / name
            program.parent.mkdir()
            shutil.copy2(sys.executable, program)
            with chdir(root), patch.dict(os.environ, {"PATH": "bin"}):
                for argument in (str(Path("bin") / name), str(program), name):
                    with self.subTest(argument=argument):
                        self.assertEqual(executable(argument), program)

    def test_missing_program_names_the_argument(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            missing = Path(folder) / "missing-loom-bench"
            with self.assertRaisesRegex(argparse.ArgumentTypeError, "missing-loom-bench"):
                executable(str(missing))


if __name__ == "__main__":
    unittest.main()
