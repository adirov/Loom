import sys
import unittest
from pathlib import Path
from subprocess import CompletedProcess

sys.path.insert(0, str(Path(__file__).parent))

from compare_runner import ProtocolError, ensure_comparisons, run_lines


class CompareRunnerTests(unittest.TestCase):
    program = Path('/fake/driver')

    def test_clean_process_must_return_one_response_per_request(self):
        for stdout in ('', 'one\n'):
            with self.subTest(stdout=stdout):
                with self.assertRaises(ProtocolError):
                    run_lines(
                        self.program,
                        ['a', 'b'],
                        run=lambda *_args, **_kwargs: CompletedProcess([], 0, stdout=stdout),
                    )

    def test_clean_process_rejects_extra_responses(self):
        with self.assertRaises(ProtocolError):
            run_lines(
                self.program,
                ['a'],
                run=lambda *_args, **_kwargs: CompletedProcess([], 0, stdout='one\ntwo\n'),
            )

    def test_nonzero_after_all_responses_is_a_protocol_error(self):
        with self.assertRaises(ProtocolError):
            run_lines(
                self.program,
                ['a', 'b'],
                run=lambda *_args, **_kwargs: CompletedProcess([], 7, stdout='one\ntwo\n'),
            )

    def test_partial_nonzero_exit_retries_after_the_faulting_request(self):
        responses = iter([
            CompletedProcess([], 7, stdout='one\ntwo\n'),
            CompletedProcess([], 0, stdout='four\n'),
        ])
        self.assertEqual(
            run_lines(
                self.program,
                ['a', 'b', 'c', 'd'],
                run=lambda *_args, **_kwargs: next(responses),
            ),
            ['one', 'two', None, 'four'],
        )

    def test_zero_comparisons_are_rejected(self):
        with self.assertRaises(ProtocolError):
            ensure_comparisons(6, 6)
        ensure_comparisons(6, 5)
        ensure_comparisons(0, 0)


if __name__ == '__main__':
    unittest.main()
