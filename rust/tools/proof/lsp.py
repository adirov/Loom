import argparse
import gzip
import hashlib
import io
import json
import subprocess
import sys
import tempfile
from pathlib import Path


def frame(message):
    data = json.dumps(message, ensure_ascii=False).encode()
    return f"Content-Length: {len(data)}\r\n\r\n".encode() + data


def unpack(data):
    stream = io.BytesIO(data)
    replies = []
    while header := stream.readline():
        length = int(header.split(b":", 1)[1].strip())
        if stream.readline() != b"\r\n":
            raise ValueError("invalid response frame")
        replies.append(json.loads(stream.read(length)))
    return replies


def settled(replies):
    notices = {r["params"]["uri"]: r for r in replies if "method" in r}
    return [r for r in replies if "method" not in r], notices


def run(binary, messages, args):
    return subprocess.run([binary, "lsp", *args], input=messages, capture_output=True, timeout=30)


def compare(rust, folder):
    start = {"id": 1, "method": "initialize"}
    stop = [{"id": 2, "method": "shutdown"}, {"method": "exit"}]
    doc = {"uri": "untitled:lsp.loom"}
    open_doc = {"method": "textDocument/didOpen", "params": {"textDocument": dict(doc, version=1, text='VStack {\nText("é")\n}')}}
    formatting = {"id": 3, "method": "textDocument/formatting", "params": {"textDocument": doc, "options": {"tabSize": 2}}}
    sessions = [[], [{"method": "exit"}], [start, *stop], [{"id": 9, "method": "shutdown"}, {"method": "exit"}],
                [start, start, *stop], [start, {"id": "A", "method": "absent"}, *stop], [start, formatting, *stop],
                [start, open_doc, formatting, *stop], [start, open_doc, {"method": "textDocument/didClose", "params": {"textDocument": doc}}, formatting, *stop]]
    def change(version, *changes):
        return {"method": "textDocument/didChange", "params": {"textDocument": dict(doc, version=version), "contentChanges": list(changes)}}

    def edit(a, b, c, d, text):
        return {"range": {"start": {"line": a, "character": b}, "end": {"line": c, "character": d}}, "text": text}

    def ask(method, line=0, character=0, id=3, **more):
        return {"id": id, "method": method, "params": {"textDocument": doc, "position": {"line": line, "character": character}, **more}}

    hover = ask("textDocument/hover", 1, 1)
    sessions += [
        [start, open_doc, hover, {"method": "$/cancelRequest", "params": {"id": 3}}, *stop],
        [start, open_doc, dict(hover, id="x"), {"method": "$/cancelRequest", "params": {"id": "x"}}, {"method": "$/cancelRequest", "params": {"id": 77}}, *stop],
        [start, {"method": "$/cancelRequest"}, {"method": "$/setTrace", "params": {"value": "off"}}, {"method": "initialized", "params": {}}, *stop],
        [start, open_doc, change(2, edit(1, 6, 1, 7, "🙂"), edit(1, 0, 1, 4, "Label")), hover, *stop],
        [start, open_doc, change(2, edit(1, 0, 1, 4, "Txt")), *stop],
        [start, open_doc, change(2, {"text": "Text(\"b\")"}), ask("textDocument/hover", 0, 1), *stop],
        [start, open_doc, change(2, edit(2, 0, 1, 0, "")), hover, *stop],
        [start, open_doc, change(2, {"range": {}, "text": "a"}), change(3, {"text": "Text(\"b\")"}), ask("textDocument/hover", 0, 1), *stop],
        [start, open_doc, change(2, {"range": None, "text": "Text(1)"}), change(3, {}), hover, *stop],
        [start, change(2, {"text": "a"}), hover, *stop],
        [start, open_doc, change(2, edit(90, 5, 99, 9, "\nText(\"c\")")), ask("textDocument/completion", 90, 90), *stop],
        [start, open_doc, ask("textDocument/hover", -1, 0), ask("textDocument/hover", 1, 1.5), ask("textDocument/hover", "a", 0), {"id": 4, "method": "textDocument/hover", "params": {"textDocument": doc}}, *stop],
        [start, {"id": 4, "method": "textDocument/hover"}, {"id": 5, "method": "textDocument/formatting", "params": []}, {"id": None, "method": "textDocument/hover"}, {"id": 1.5, "method": "a"}, *stop],
        [start, {"id": 4, "result": None}, {"id": 5, "error": {}}, {"id": 6}, {"jsonrpc": "2.0"}, {"method": 3, "id": 7}, *stop],
        [start, open_doc, {"id": 2, "method": "shutdown"}, hover, {"id": 5, "method": "shutdown"}, {"method": "exit"}],
        [start, open_doc, {"method": "exit"}], [start, open_doc, hover], [open_doc, hover, start, hover, *stop],
        [start, open_doc, open_doc, {"method": "textDocument/didSave", "params": {"textDocument": doc}}, *stop],
        [start, open_doc, dict(open_doc, params={"textDocument": {"uri": "untitled:two.loom", "text": "Text(1"}}), {"method": "workspace/didChangeWatchedFiles", "params": {"changes": []}}, *stop],
        [start, open_doc, {"id": 3, "method": "completionItem/resolve", "params": {"label": "a", "data": 0}}, {"id": 4, "method": "completionItem/resolve", "params": {}}, *stop],
        [start, open_doc, dict(formatting, params={"textDocument": doc, "options": {"insertSpaces": False}}), dict(formatting, params={"textDocument": doc, "options": {"tabSize": 99}}), dict(formatting, params={"textDocument": doc}), *stop],
        [start, open_doc, ask("textDocument/references", 1, 1, context={"includeDeclaration": False}), ask("textDocument/references", 1, 1, context=3), *stop],
        [start, {"method": "textDocument/didOpen", "params": {"textDocument": {"uri": "", "text": "a"}}}, {"method": "textDocument/didOpen", "params": {"textDocument": {"uri": "a"}}}, {"method": "textDocument/didOpen"}, *stop],
    ]
    streams = [b"".join(map(frame, messages)) for messages in sessions]
    streams += [b"Content-Length: -1\r\n\r\n", b"Content-Length: 1\r\n\r\n{", frame([])]
    opening = b"".join(map(frame, [start, open_doc]))
    ending = b"".join(map(frame, stop))
    for body in (b"{", b"[]", b"\xff", b"3", b"{\"id\": 1e999}", b"{\"id\": 1, \"id\": 2}", b"{\"method\": \"a\", \"id\": \"\\ud800\"}", b"[" * 500):
        streams.append(opening + b"Content-Length: %d\r\n\r\n%s" % (len(body), body) + frame(hover) + ending)
    for header in (b"Length: 1\r\n\r\n", b"content-length: 2\r\n\r\n{}", b"Content-Type: a\r\nContent-Length:2\r\n\r\n{}", b"Content-Length: 2\n\n{}", b"Content-Length: 104857600\r\n\r\n", b"Content-Le", b"\r\n\r\n", b"x" * 9000):
        streams.append(opening + header + ending)
    prelude = Path(folder) / "panel.loom"
    prelude.write_text('component PanelRow(title, value = "") { Text(title) }')
    first_query = len(streams)
    queries = [('completion','state count = 1\n/* 🙂 */ PanelR‸\nText("a")'),('hover','Text("a").pa‸dding(8)'),('signatureHelp','Text("a").padding(8)\nPanelRow(title: "a", ‸)'),('completion','Text("a").padd‸'),('completion','VSta‸'),('hover','Pan‸elRow(title: "a")'),('signatureHelp','Text("a").padding(‸)'),('completion','state total = 1\nText(tota‸)')]
    queries.extend([
        ("definition", 'state title = "hi"\nText(tit‸le)'),
        ("references", 'state title = "hi"\nText(tit‸le)'),
        ("definition", 'component Thing(value) { Text(value) }\nThi‸ng(value: "hi")'),
        ("references", 'component Thing(value) { Text(value) }\nThi‸ng(value: "hi")'),
        ("documentSymbol", 'state count = 1\nfunc twice(n) = n * 2\ncomponent Row() { Text("hi") }\nRow()‸'),
        ("documentSymbol", 'state value = 0\nText(str(value))‸'),
        ("hover", 'state label = "📝"\nText(lab‸el)'),
        ("completion", 'state visible = false\nText("x").opacity(vis‸)'),
        ("completion", 'Text("🙂").onTa‸'),
        ("signatureHelp", 'Text(str(max(1, ‸)))'),
        ("hover", 'state age: Int = 3\nText(str(ag‸e))'),
        ("hover", 'state count = 0 from time.tick(100)\nText(str(co‸unt))'),
        ("hover", 'func twice(n) = n * 2\nText(str(twi‸ce(5)))'),
        ("hover", 'component Thing(value) { Text(value) }\nThi‸ng(value: "hi")'),
        ("completion", 'func twice(n) = n * 2\nText(str(twi‸))'),
        ("signatureHelp", 'func twice(n) = n * 2\nText(str(twice(‸)))'),
    ])
    for method, source in queries:
        lines = source.split("‸")[0].split("\n")
        position = {"line": len(lines)-1, "character": len(lines[-1].encode("utf-16-le"))//2}
        opened = {"method": "textDocument/didOpen", "params": {"textDocument": dict(doc, text=source.replace("‸", ""))}}
        request = {"id": 3, "method": "textDocument/" + method, "params": {"textDocument": doc, "position": position}}
        streams.append(b"".join(map(frame, [start, opened, request, *stop])))
    recording = Path(__file__).with_name("lsp.json.gz")
    expected = json.loads(gzip.decompress(recording.read_bytes()))
    if len(expected) != len(streams):
        raise ValueError("LSP stream count differs from the recording")
    matches = 0
    for n, stream in enumerate(streams):
        digest, reply = expected[n]
        if digest != hashlib.sha256(stream).hexdigest():
            raise ValueError(f"LSP stream {n} differs from the recording")
        args = ["--prelude", prelude] if n >= first_query else []
        for attempt in range(5):
            result = run(rust, stream, args)
            actual = [result.returncode, *settled(unpack(result.stdout)), result.stderr.decode()]
            if actual == reply:
                matches += 1
                break
        else:
            print(n, "diff", reply, actual)
        if attempt:
            print(n, "depends on the time of a check or a cancelled request, attempts:", attempt + 1)
    print(f"{matches}/{len(streams)} equal decoded messages and exit/stderr")
    return matches == len(streams)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("rust")
    args = p.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        sys.exit(not compare(args.rust, folder))
