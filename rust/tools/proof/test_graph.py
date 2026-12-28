import contextlib
import io
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

import graph


class GraphProofTests(unittest.TestCase):
    def compare(self, override=None, side=None):
        def run(args, **kwargs):
            query = args[2]
            structured = "--json" in args
            if override and args[2:4] == ["alpha", "--repo"] and structured and (not side or args[0].name == side):
                return subprocess.CompletedProcess(args, *override)
            if query == "broken" or any(value in args for value in ("0", "-1", "1.5", str(2**63-1)+"0")):
                if structured:
                    return subprocess.CompletedProcess(args, 1, b'{"ok":false,"error":"invalid"}\n', b"")
                return subprocess.CompletedProcess(args, 1, b"", b"invalid\n")
            reply = {"screen" if query in ("alpha", "beta", "nested", "simple") else "query": query}
            if structured:
                reply["ok"] = True
            return subprocess.CompletedProcess(args, 0, json.dumps(reply).encode(), b"")

        with patch.object(graph, "subprocess") as process, contextlib.redirect_stdout(io.StringIO()):
            process.run.side_effect = run
            return graph.compare(Path("swift"), Path("rust"))

    def test_graph_results_and_expected_errors(self):
        self.assertTrue(self.compare())
        self.assertFalse(self.compare((0, b'{"ok":true,"screen":"alpha"}', b""), side="rust"))

    def test_matching_failures_and_missing_graphs(self):
        for output in (b"", b'{"ok":true,', b"{}", b'{"ok":false,"screen":"alpha"}', b'{"ok":true,"screen":"beta"}'):
            with self.subTest(output=output):
                self.assertFalse(self.compare((0, output, b"")))
        self.assertFalse(self.compare((1, b"", b"could not start\n")))


if __name__ == "__main__":
    unittest.main()
