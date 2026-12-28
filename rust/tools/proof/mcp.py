import argparse
import json
import subprocess


def frame(method, params=None, identifier=1):
    request = {"jsonrpc": "2.0", "method": method, "id": identifier}
    if params is not None:
        request["params"] = params
    return json.dumps(request).encode() + b"\n"


def probes():
    init = frame("initialize", {"protocolVersion": "2025-11-25"})
    yield [b"{\n", b"[]\n", b"{}\n", b"0\n", b"null\n", b"\n"], 6
    yield [frame("ping", identifier=i) for i in (None, False, {}, "a", 2)], 5
    yield [frame("tools/list"), frame("ping"), frame("initialize"), init, init, frame("foo")], 6
    yield [frame("initialize", {"protocolVersion": "future", "clientInfo": {"name": "🙂"}}), frame("tools/list")], 2
    yield [init, frame("tools/list"), frame("tools/list")], 3
    yield [b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n', frame("ping")[:-1]], 0
    yield [b"x" * ((8 << 20) + 1) + b"\n", frame("ping")], 2
    for name, args in [("check", {}), ("check", {"screen": "chatlist.list", "fix": "yes"}),
                       ("check", {"project": "p", "screen": "chatlist.list"}), ("pair", {}), ("logs", {"project": "p", "since": True}), ("read_file", {"path": 1}),
                       ("docs", []), ("docs", {}), ("goto", {"version": -1}), ("undo", {"steps": True}),
                       ("edit_screen", {"edits": [{"old": False}]}), ("skin_import", {"files": {"a": 1}}),
                       ("graph", {"offset": 1.5}), ("previews", {"variants": []}), ("read_screen", {"id": "../a"})]:
        yield [init, frame("tools/call", {"name": "loom_" + name, "arguments": args})], 2


def run(program, stream):
    result = subprocess.run([program, "mcp"], input=stream, capture_output=True, timeout=20)
    return result.returncode, result.stdout.splitlines(keepends=True), result.stderr


def decoded(result):
    return result[0], list(map(json.loads, result[1])), result[2]


def complete(number, driver, result, expected):
    code, lines, _ = result
    if code or len(lines) != expected or any(not line.endswith(b"\n") for line in lines):
        print(number, driver, "expected", expected, "newline-terminated replies and exit 0, got",
              len(lines), "lines and exit", code)
        return False
    return True


def compare(swift, rust):
    exact = same = stable = total = 0
    for number, (messages, expected) in enumerate(probes()):
        stream = b"".join(messages)
        left, right = run(swift, stream), run(rust, stream)
        total += 1
        repeat = run(swift, stream)
        if not (complete(number, "Swift", left, expected) and complete(number, "Rust", right, expected)
                and complete(number, "Swift repeat", repeat, expected)):
            continue
        exact += left == right
        stable += left == repeat
        same += decoded(left) == decoded(right)
        if decoded(left) != decoded(right):
            print(number, "diff", [(len(v[1]), v[0], v[2][:128]) for v in (left, right)])
            for a, b in zip(left[1], right[1]):
                if json.loads(a) != json.loads(b):
                    print(a[:180], b[:180])
    print(f"{exact}/{total} exact, {same}/{total} equal decoded messages, exits and stderr, {stable}/{total} repeatable Swift byte streams")
    return exact == total


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("swift")
    parser.add_argument("rust")
    parser.add_argument("--benchmark")
    args = parser.parse_args()
    ok = compare(args.swift, args.rust)
    if ok and args.benchmark:
        from release import measure
        stream = frame("initialize", {"protocolVersion": "2025-11-25"})
        stream += b"".join(frame("tools/list", identifier=i) for i in range(2, 130))
        measure(args.swift, args.rust, args.benchmark, ["mcp"], 7, stream)
    raise SystemExit(not ok)
