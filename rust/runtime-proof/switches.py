"""Plays the events of switches-swift.txt in LoomDesktop and writes down what the Swift engine did.

python3 -B rust/runtime-proof/switches.py dist/LoomDesktop dist/loom-runtime-record

A line is an event and the line of text the page shows after it: what the handlers were called with and the states.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile

from presses import FIXTURES, options, scripts


def answer(program, steps):
    with tempfile.TemporaryDirectory() as temp:
        tree = Path(temp) / "tree.json"
        command = [program, FIXTURES / "switches.loom", "--size", "300x320", "--scale", "1", *steps, "--shot", Path(temp) / "shot.png", "--tree", tree]
        subprocess.run(command, check=True, stdout=subprocess.DEVNULL)
        return next(view["text"] for view in json.loads(tree.read_text(encoding="utf-8")) if view.get("id") == "log")


def main(program, recorder=None):
    path = FIXTURES / "switches-swift.txt"
    played = list(scripts(path.read_text(encoding="utf-8")))
    compiled = None
    if recorder:
        with tempfile.TemporaryDirectory() as temp:
            bundle = Path(temp) / "page"
            subprocess.run([recorder, "prepare", FIXTURES / "switches.loom", bundle], check=True)
            compiled = (bundle / "page.loomb").read_bytes().hex() + "\n"
    with ThreadPoolExecutor(os.cpu_count()) as pool:
        lines = []
        for name, events in played:
            steps = [sum(map(options, events[:count + 1]), []) for count in range(len(events))]
            answers = pool.map(lambda one: answer(program, one), steps)
            lines += [f"# {name}", *(f"{event} |{text}" for event, text in zip(events, answers))]
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    if compiled is not None:
        (FIXTURES / "switches.txt").write_text(compiled, encoding="utf-8")


if __name__ == "__main__":
    main(*(Path(argument).resolve() for argument in sys.argv[1:3]))
