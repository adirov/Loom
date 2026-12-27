import argparse
from contextlib import chdir
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch

from bench import executable


class BenchPathsTests(unittest.TestCase):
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
