import runpy
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from lsp_documents import documents, server_command


class ServerCommandTests(unittest.TestCase):
    def test_executable_path_with_spaces_stays_one_argument(self):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder) / "Tools Folder" / ("loom tools" + Path(sys.executable).suffix)
            program.parent.mkdir()
            shutil.copy2(sys.executable, program)
            options = ["--profile", "Shop Demo"]
            self.assertEqual(server_command(str(program), options), [str(program), "lsp", *options])

    def test_launcher_arguments_stay_before_lsp(self):
        self.assertEqual(server_command("swift run loomc", ["--json"]), ["swift", "run", "loomc", "lsp", "--json"])


class DocumentTests(unittest.TestCase):
    def check_rejected(self, *inputs):
        args = ["proof", "one", "two", *map(str, inputs)]
        with patch.object(sys, "argv", args), patch("subprocess.Popen", side_effect=AssertionError("started server")):
            with self.assertRaises(SystemExit) as error:
                runpy.run_module("lsp_documents", run_name="__main__")
        self.assertIn(str(inputs[-1]), str(error.exception))

    def test_invalid_inputs_stop_before_either_server_starts(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            valid = root / "screen.loom"
            valid.touch()
            empty = root / "empty"
            empty.mkdir()
            other = root / "other"
            other.mkdir()
            (other / "notes.txt").touch()
            for bad in (root / "missing", empty, other):
                with self.subTest(path=bad):
                    self.check_rejected(bad)
                    self.check_rejected(valid, bad)

    def test_explicit_files_and_recursive_directories_in_order(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            nested = root / "a.loom"
            nested.mkdir()
            files = [root / "explicit.txt", nested / "screen.loom", root / "z.loom"]
            for path in files:
                path.touch()
            self.assertEqual(list(documents([files[0], root])), files)


if __name__ == "__main__":
    unittest.main()
