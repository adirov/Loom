import argparse
import json
import random
import re
import shutil
import subprocess
import sys
from collections import Counter
from pathlib import Path

from lsp import frame

INSERTED = [".", "$", "(", "\"", "pa", ".fr", " Te", ", ", "== .", "await ", "on"]


class Client:
    def __init__(self, command, environment=None):
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=environment)
        self.count = 0
        self.notices = []

    def read(self):
        length = 0
        while (line := self.process.stdout.readline()) != b"\r\n":
            if not line:
                raise EOFError(f"the server ended with {self.process.wait()}")
            length = int(line.split(b":", 1)[1])
        return json.loads(self.process.stdout.read(length))

    def send(self, method, params):
        self.process.stdin.write(frame({"jsonrpc": "2.0", "method": method, "params": params}))
        self.process.stdin.flush()

    def ask(self, method, params):
        self.count += 1
        message = {"jsonrpc": "2.0", "id": self.count, "method": method, "params": params}
        self.process.stdin.write(frame(message))
        self.process.stdin.flush()
        while True:
            reply = self.read()
            if reply.get("id") == self.count:
                return reply
            self.notices.append(reply)

    def diagnostics(self, uri, version):
        while True:
            reply = self.notices.pop(0) if self.notices else self.read()
            params = reply.get("params", {})
            if params.get("uri") == uri and params.get("version") == version:
                return reply

    def close(self):
        self.ask("shutdown", None)
        self.send("exit", None)
        self.process.stdin.close()
        return self.process.wait(timeout=30)


def place(text, offset):
    before = text[:offset].replace("\r\n", "\n").replace("\r", "\n")
    line = before.rsplit("\n", 1)[-1]
    return {"line": before.count("\n"), "character": len(line.encode("utf-16-le")) // 2}


def variants(text, random):
    yield "whole", text
    yield "crlf", text.replace("\r\n", "\n").replace("\n", "\r\n")
    yield "emoji", "/* 🙂é */ " + text.replace("Text(\"", "Text(\"🙂é ", 3)
    yield "cut", text[: random.randrange(len(text) + 1)]
    at = random.randrange(len(text) + 1)
    yield "hole", text[:at] + text[at + random.randrange(1, 40) :]


def without_system_errors(reply):
    for item in reply.get("params", {}).get("diagnostics", []):
        if missing := re.match(r"(.*?\.loom: )(Error Domain=NS|No such file|The file )", item["message"]):
            item["message"] = missing[1] + "missing"
    return reply


class Comparison:
    def __init__(self, shown):
        self.equal = Counter()
        self.total = Counter()
        self.shown = shown

    def add(self, kind, a, b, where):
        self.total[kind] += 1
        if a == b:
            self.equal[kind] += 1
        elif self.total[kind] - self.equal[kind] <= self.shown:
            print(f"--- {kind} {where}\n{difference(a, b)}")


def difference(a, b, path=""):
    if isinstance(a, dict) and isinstance(b, dict):
        for key in sorted({*a, *b}):
            if a.get(key) != b.get(key):
                return difference(a.get(key), b.get(key), f"{path}.{key}")
    if isinstance(a, list) and isinstance(b, list):
        labels = [[x.get("label", x.get("message")) if isinstance(x, dict) else x for x in s] for s in (a, b)]
        for i, (x, y) in enumerate(zip(a, b)):
            if x != y:
                return difference(x, y, f"{path}[{i}]") + f"\n  lists {labels[0][:12]} {len(a)}\n        {labels[1][:12]} {len(b)}"
        return f"{path}: lengths {len(a)} {len(b)}, {labels[0][len(b):][:9]} {labels[1][len(a):][:9]}"
    if isinstance(a, str) and isinstance(b, str):
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
        a, b = (s[max(0, at - 60) : at + 160] for s in (a, b))
    return f"{path}:\n  swift {a!r}\n  rust  {b!r}"


def compare(clients, path, asked, random, result):
    source = path.read_bytes().decode()
    uri = path.resolve().as_uri()
    document = {"uri": uri}
    for name, text in variants(source, random):
        where = f"{path} {name}"
        opened = {"textDocument": {**document, "version": 1, "languageId": "loom", "text": text}}
        for client in clients:
            client.send("textDocument/didOpen", opened)
        result.add("diagnostics", *(without_system_errors(c.diagnostics(uri, 1)) for c in clients), where)

        def ask(method, params, spot=where):
            replies = [c.ask(method, params) for c in clients]
            result.add(method.split("/")[-1], *replies, spot)
            return replies

        ask("textDocument/documentSymbol", {"textDocument": document})
        ask("textDocument/formatting", {"textDocument": document, "options": {"tabSize": 4, "insertSpaces": True}})
        version = 1
        places = [random.randrange(len(text) + 1) for _ in range(asked)] if asked else range(len(text) + 1)
        for i, at in enumerate(places):
            position = place(text, at)
            params = {"textDocument": document, "position": position}
            spot = f"{where} at {position}: {text[max(0, at - 50):at]!r} | {text[at:at + 20]!r}"
            for method in ("hover", "definition", "signatureHelp"):
                ask(f"textDocument/{method}", params, spot)
            if i % 8 == 0:
                ask("textDocument/references", params, spot)
            typed = random.choice(INSERTED) if i % 2 else ""
            if typed:
                version += 1
                change = {"textDocument": {**document, "version": version}}
                change["contentChanges"] = [{"range": {"start": position, "end": position}, "text": typed}]
                for client in clients:
                    client.send("textDocument/didChange", change)
            end = {"line": position["line"], "character": position["character"] + len(typed)}
            spot = f"{where} at {end}: {text[max(0, at - 50):at] + typed!r} | {text[at:at + 20]!r}"
            here = {"textDocument": document, "position": end}
            swift, _ = ask("textDocument/completion", here, spot)
            for item in random.sample(swift["result"]["items"], min(2, len(swift["result"]["items"]))):
                ask("completionItem/resolve", item, spot)
            if typed:
                ask("textDocument/signatureHelp", here, spot)
                if i % 4 == 1:
                    result.add("diagnostics", *(without_system_errors(c.diagnostics(uri, version)) for c in clients), spot)
                version += 1
                change = {"textDocument": {**document, "version": version}}
                change["contentChanges"] = [{"range": {"start": position, "end": end}, "text": ""}]
                for client in clients:
                    client.send("textDocument/didChange", change)
        for client in clients:
            client.send("textDocument/didClose", {"textDocument": document})


def documents(folders):
    for folder in map(Path, folders):
        if folder.is_file():
            yield folder
            continue
        if not folder.is_dir():
            sys.exit(f"{folder}: expected a file or directory")
        files = sorted(path for path in folder.rglob("*.loom") if path.is_file())
        if not files:
            sys.exit(f"{folder}: no .loom files found")
        yield from files


def server_command(binary, options):
    executable = shutil.which(binary)
    command = [executable] if executable else binary.split()
    return [*command, "lsp", *options]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description="Compare the answers of two language servers on whole documents")
    p.add_argument("swift")
    p.add_argument("rust")
    p.add_argument("documents", nargs="+")
    p.add_argument("--asked", type=int, default=12, help="places in each document, 0 for all")
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--shown", type=int, default=3)
    p.add_argument("--option", action="append", default=[], help="an argument of both servers")
    args = p.parse_args()
    paths = list(documents(args.documents))
    result = Comparison(args.shown)
    clients = [Client(server_command(binary, args.option)) for binary in (args.swift, args.rust)]
    for client in clients:
        client.ask("initialize", {})
    for path in paths:
        compare(clients, path, args.asked, random.Random(f"{args.seed} {path}"), result)
    codes = [client.close() for client in clients]
    for kind, total in sorted(result.total.items()):
        print(f"{kind}: {result.equal[kind]} of {total} equal")
    print(f"{len(paths)} documents, exit codes {codes}")
    sys.exit(result.equal != result.total or codes[0] != codes[1])
