from contextlib import redirect_stderr
import io
import sys
import unittest
from unittest.mock import patch

import bench
import budget
import compare_profile
import query
import run


class ProofPartTests(unittest.TestCase):
    def test_bad_or_empty_parts_never_launch_either_program(self):
        for command in (bench, budget, compare_profile, query, run):
            for part in ("1/1", "-1/2", "0/0", "0/-1", "x/2", "0", "0/1/2", "999999/1000000"):
                with self.subTest(command=command.__name__, part=part):
                    argv = [command.__name__, sys.executable, sys.executable, f"--part={part}"]
                    errors = io.StringIO()
                    with (
                        patch.object(sys, "argv", argv),
                        redirect_stderr(errors),
                        patch.object(command, "documents", return_value=[]),
                        patch("subprocess.run", side_effect=AssertionError("unexpected program launch")),
                        self.assertRaises(SystemExit) as caught,
                    ):
                        command.main()
                    self.assertEqual(caught.exception.code, 2)
                    self.assertIn("--part", errors.getvalue())

    def test_parts_keep_the_default_cases_in_round_robin_order(self):
        work = list(range(8))

        def selected(*args):
            with patch.object(sys, "argv", ["proof", sys.executable, sys.executable, *args]):
                _, select = bench.comparison()
                return select(work)

        self.assertEqual(selected(), work)
        self.assertEqual(selected("--part", "0/1"), work)
        self.assertEqual([selected("--part", f"{i}/3") for i in range(3)], [[0, 3, 6], [1, 4, 7], [2, 5]])
        self.assertEqual(selected("--part", "7/10"), [7])


if __name__ == "__main__":
    unittest.main()
