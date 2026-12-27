import subprocess
import unittest
from unittest.mock import patch

from compare import run


class CompareDriverTests(unittest.TestCase):
    def test_complete_replies(self) -> None:
        with patch("compare.subprocess.run", return_value=subprocess.CompletedProcess(
            ["driver"], 0, "one\ntwo\n", ""
        )):
            self.assertEqual(run("driver", ["a\n", "b\n"], {}), ["one", "two"])

    def test_rejects_bad_record_counts(self) -> None:
        for output, reason in (
            ("one\ntwo\n", "2 replies for 1 inputs"),
            ("", "0 complete replies for 1 inputs"),
            ("one", "0 complete replies for 1 inputs"),
        ):
            with self.subTest(output=output), patch(
                "compare.subprocess.run",
                return_value=subprocess.CompletedProcess(["driver"], 0, output, ""),
            ), self.assertRaisesRegex(RuntimeError, reason):
                run("driver", ["a\n"], {})

    def test_rejects_failure_after_all_replies(self) -> None:
        with patch("compare.subprocess.run", return_value=subprocess.CompletedProcess(
            ["driver"], 3, "one\n", "failure after output"
        )), self.assertRaises(subprocess.CalledProcessError):
            run("driver", ["a\n"], {})

    def test_preserves_crash_and_retries_remaining_inputs(self) -> None:
        replies = [
            subprocess.CompletedProcess(["driver"], 3, "one\npartial", "crash"),
            subprocess.CompletedProcess(["driver"], 0, "three\n", ""),
        ]
        with patch("compare.subprocess.run", side_effect=replies) as subprocess_run:
            self.assertEqual(
                run("driver", ["a\n", "b\n", "c\n"], {}),
                ["one", "crash 3 crash", "three"],
            )
        self.assertEqual(subprocess_run.call_args_list[1].kwargs["input"], "c\n")
