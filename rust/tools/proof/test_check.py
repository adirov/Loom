from contextlib import redirect_stdout
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import call, patch

import check


class CheckManifestTests(unittest.TestCase):
    def test_empty_or_blank_input_keeps_the_report_and_skips_both_tools(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(check, "result") as run:
            report = Path(folder) / "differences"
            report.write_text("previous")
            for paths in ([], [""], [" \t"], ["page.loom", " "]):
                with self.subTest(paths=paths):
                    with self.assertRaisesRegex(SystemExit, "check manifest"):
                        check.compare("swift", "rust", paths, report)
                    run.assert_not_called()
                    self.assertEqual(report.read_text(), "previous")

    def test_matching_errors_count_in_all_modes_without_trimming_paths(self):
        path = " Screen title.loom"
        modes = ([], ["--json"], ["--fix", "--dry-run"], ["--fix", "--dry-run", "--json"])
        with (
            tempfile.TemporaryDirectory() as folder,
            patch.object(check, "result", return_value=(1, b"", b"error")) as run,
            redirect_stdout(io.StringIO()) as summary,
        ):
            report = Path(folder) / "differences"
            self.assertTrue(check.compare("swift", "rust", iter([path]), report))
            self.assertEqual(run.call_args_list, [call(tool, [path, *flags]) for flags in modes for tool in ("swift", "rust")])
            self.assertEqual(summary.getvalue(), "4/4 check transcripts equal\n")
            self.assertEqual(report.read_text(), "")


if __name__ == "__main__":
    unittest.main()
