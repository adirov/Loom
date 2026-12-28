import unittest

from command_replies import budget_command_reply


class BudgetCommandReplyTests(unittest.TestCase):
    def report(self, regression):
        return {"kind": "screen", "limits": {"memoryMB": 32},
                "measured": {"cpuMs": 0, "frameMs": 0.1}, "samples": 3,
                "ok": False, "passed": False, "regressions": [regression],
                "scroll": False, "switch": "reopen"}

    def test_over_budget_measurement_is_a_successful_tool_reply(self):
        for regression in ("memoryMB unavailable", "frameMs 40 > 33.34"):
            with self.subTest(regression=regression):
                report = self.report(regression)
                value, code = budget_command_reply(report, 1)
                self.assertEqual((value, code), ({**report, "ok": True}, 0))
                self.assertFalse(report["ok"])
                self.assertFalse(value["passed"])

    def test_success_and_command_errors_are_not_rewritten(self):
        report = self.report("memoryMB unavailable")
        cases = [({**report, "passed": True, "ok": True, "regressions": []}, 0),
                 ({"ok": False, "error": "screen not found"}, 1),
                 ({**report, "error": "measurement failed"}, 1), (report, 2)]
        for value, code in cases:
            with self.subTest(value=value, code=code):
                self.assertEqual(budget_command_reply(value, code), (value, code))

    def test_incomplete_or_inconsistent_reports_are_not_successes(self):
        report = self.report("memoryMB unavailable")
        for key in ("ok", "passed", "limits", "measured", "regressions"):
            with self.subTest(key=key):
                incomplete = {k: v for k, v in report.items() if k != key}
                self.assertEqual(budget_command_reply(incomplete, 1), (incomplete, 1))
        for changed in ({"passed": True}, {"regressions": []}, {"measured": None}, {"limits": []}):
            with self.subTest(changed=changed):
                value = {**report, **changed}
                self.assertEqual(budget_command_reply(value, 1), (value, 1))


if __name__ == "__main__":
    unittest.main()
