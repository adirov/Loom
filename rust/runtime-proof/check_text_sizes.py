import os
from pathlib import Path
import subprocess
import sys
import tempfile

from replay import compare, host_environment, prepare


def check(recorder, session):
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        page = folder / "sizes.loom"
        bundle = folder / "bundle"
        page.write_text('''import text

state title = "one two three"
state room = 48
func bounded() = text.measure(title, 13, room)
func limited() = text.size(title, ["size": 13], room, 2)
func drawn() = text.drawingSize(title, 13)
func styled() = text.size([["text": title], ["text": "!"]], 13)
on shorten() { title = "one" }
on clear() { title = "" }
VStack {
    Rect().width(bounded()[0]).height(bounded()[1]).id("bounded")
    Rect().width(limited()[0]).height(limited()[1]).id("limited")
    Rect().width(drawn()[0]).height(drawn()[1]).id("drawn")
    Rect().width(styled()[0]).height(styled()[1]).id("styled")
    Text("\\(bounded()[2]) \\(limited()[2]) \\(len(drawn()))").id("lines")
}
''')
        page.with_suffix(".test.loom").write_text('''test "sizes" {
    expect(bounded()[0] > 0 && bounded()[1] > 0 && bounded()[2] > 1)
    expect(limited()[2] == 2 && len(drawn()) == 2)
    handle("shorten")
    expect(bounded()[2] == 1 && drawn()[0] < room)
    handle("clear")
    expect(bounded()[0] == 0 && bounded()[1] == 0 && bounded()[2] == 0)
}
''')
        subprocess.run([recorder, "prepare", page, bundle], check=True)
        env = dict(os.environ, LOOM_PROOF_TEXT_MEASURE_FALLBACK="1")
        reference = subprocess.run([recorder, "record", bundle], env=env, check=True, capture_output=True)
        if b"ASSERT " in reference.stderr:
            raise ValueError(reference.stderr.decode())
        result = dict(page=str(page), bundle=str(bundle))
        prepare(recorder, result, folder, folder / "telegram/profile")
        compare(session, folder, result, host_environment(recorder, bundle, folder))
        if not result["same"] or result["steps"] != int((bundle / "steps").read_text()):
            raise ValueError(result)
        print(result["steps"], "steps the same")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
