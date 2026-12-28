import contextlib
import io
import unittest
from unittest.mock import patch

import mcp


class MCPProofTests(unittest.TestCase):
    reply = b'{"jsonrpc":"2.0","id":1,"result":{}}\n'

    def compare(self, exchange, other=None, code=0):
        def run(program, stream):
            if stream.count(b'"tools/list"') == 2:
                output = other if program == "rust" and other is not None else exchange
                return code, output.splitlines(keepends=True), b""
            count = stream.count(b"\n") - stream.count(b"notifications/initialized")
            return 0, [self.reply] * count, b""

        with patch.object(mcp, "run", run), contextlib.redirect_stdout(io.StringIO()):
            return mcp.compare("swift", "rust")

    def test_complete_replies_and_silent_notification(self):
        full = self.reply * 3
        self.assertTrue(self.compare(full))
        self.assertFalse(self.compare(full, full.replace(b'"id":1', b'"id":2')))

    def test_identical_incomplete_exchanges_fail(self):
        full = self.reply * 3
        for output in (b"", self.reply * 2, full[:-1], full + self.reply):
            with self.subTest(output=output):
                self.assertFalse(self.compare(output))
        self.assertFalse(self.compare(full, code=1))


if __name__ == "__main__":
    unittest.main()
