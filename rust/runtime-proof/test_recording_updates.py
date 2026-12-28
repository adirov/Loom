from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import presses
import switches


class RecordingUpdates(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def fixture(self, name, trace=b"# case\nmove 10 10 | old | - | -\nup 10 10 | old | - | -\n"):
        self.binary = self.root / f"{name}.txt"
        self.trace = self.root / f"{name}-swift.txt"
        self.original_binary = b"001122\n"
        self.original_trace = trace
        self.binary.write_bytes(self.original_binary)
        self.trace.write_bytes(self.original_trace)

    def prepare(self, command, **kwargs):
        self.assertEqual(command[:2], ["recorder", "prepare"])
        output = command[-1]
        output.mkdir()
        (output / "page.loomb").write_bytes(b"new compiled page")

    def assert_original(self):
        self.assertEqual(self.binary.read_bytes(), self.original_binary)
        self.assertEqual(self.trace.read_bytes(), self.original_trace)

    def record(self, module, answer, recorder="recorder"):
        with (patch.object(module, "FIXTURES", self.root),
              patch.object(module, "answer", side_effect=answer),
              patch.object(module.subprocess, "run", side_effect=self.prepare) as run):
            if module is presses:
                presses.record("desktop", recorder, "presses")
            else:
                switches.main("desktop", recorder)
            self.assertEqual(run.call_count, int(recorder is not None))

    def answers(self, module, fail_at=None, invalid_prefix=False):
        def answer(*args):
            index = len(args[-1]) // 2
            if index == fail_at:
                raise subprocess.CalledProcessError(7, "desktop")
            if module is switches:
                return "first" if index == 1 else "second"
            if index == 1:
                return "A", "row", "-"
            return "B" if invalid_prefix else "AB", "-", "row"
        return answer

    def test_failed_desktop_capture_keeps_both_fixture_files(self):
        for module in (presses, switches):
            for step in (1, 2):
                with self.subTest(module=module.__name__, step=step):
                    self.fixture(module.__name__)
                    with self.assertRaises(subprocess.CalledProcessError):
                        self.record(module, self.answers(module, fail_at=step))
                    self.assert_original()

    def test_invalid_press_trace_keeps_both_fixture_files(self):
        self.fixture("presses")
        with self.assertRaises(AssertionError):
            self.record(presses, self.answers(presses, invalid_prefix=True))
        self.assert_original()

    def test_incomplete_cases_are_rejected_before_capture(self):
        event = b"up 10 10 | old\n"
        case = b"# valid\n" + event
        invalid = (b"", event, event + case, b"#  \n" + event, b"# empty\n" + case, case + b"# empty\n", case + b" | old\n")
        for module in (presses, switches):
            for trace in invalid:
                with self.subTest(module=module.__name__, trace=trace):
                    self.fixture(module.__name__, trace)
                    with patch.object(self, "prepare", wraps=self.prepare) as prepare:
                        with self.assertRaises(ValueError):
                            self.record(module, self.answers(module))
                        prepare.assert_not_called()
                    self.assert_original()

    def test_hash_in_recorded_output_does_not_start_a_case(self):
        trace = "# first\nmove 10 10 |item # 1\n# second\nup 10 10 | done\n"
        self.assertEqual(list(presses.scripts(trace)), [("first", ["move 10 10"]), ("second", ["up 10 10"])])

    def test_successful_replay_updates_the_pair(self):
        expected = {
            presses: b"# case\nmove 10 10 |A | row | -\nup 10 10 |B | - | row\n",
            switches: b"# case\nmove 10 10 |first\nup 10 10 |second\n",
        }
        for module in (presses, switches):
            with self.subTest(module=module.__name__):
                self.fixture(module.__name__)

                def answer(*args):
                    self.assert_original()
                    return self.answers(module)(*args)

                self.record(module, answer)
                self.assertEqual(self.trace.read_text(encoding="utf-8"), expected[module].decode())
                self.assertEqual(self.binary.read_text(encoding="utf-8"), b"new compiled page".hex() + "\n")

    def test_switch_replay_without_recorder_preserves_compiled_fixture(self):
        self.fixture("switches")
        self.record(switches, self.answers(switches), recorder=None)
        self.assertEqual(self.binary.read_bytes(), self.original_binary)
        self.assertEqual(self.trace.read_text(encoding="utf-8"), "# case\nmove 10 10 |first\nup 10 10 |second\n")


if __name__ == "__main__":
    unittest.main()
