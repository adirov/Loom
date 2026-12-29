import json
from pathlib import Path
import subprocess
import sys
import tempfile

from replay import compare, host_environment, prepare


def check(recorder, session):
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        page = folder / "turns.loom"
        bundle = folder / "bundle"
        page.write_text('''import api
state first = 0
state second = 0
state shown = []
state answers = []
state answer = nil from api.sum(first + second)
on change(name) {
    if name == "answer" { answers = answers + [answer] }
}
Text("\\(first) \\(second) \\(answer)").id("text").onChange(of: first) { shown = shown + [second] }
''')
        page.with_suffix(".libraries.json").write_text(json.dumps(dict(name="api", summary="API", functions=[
            dict(name="api.sum", parameters=["value"], optional=0, kind="source", access="public", summary="Sum")])))
        answers = {"0": "none", "1": "one", "21": "both"}
        page.with_suffix(".mock.json").write_text(json.dumps(dict(libraries={
            "api.sum": dict(byArgument={key: dict(value=value) for key, value in answers.items()})})))
        page.with_suffix(".test.loom").write_text('''test "a source reads the values in between" {
    set(second: 20, first: 1)
    expectCall("api.sum", count: 3)
    expectCall("api.sum", args: [1], count: 1)
    expect(answers == ["none", "one", "both"])
}
test "an onChange of an element runs once after the last value" {
    set(second: 20, first: 1)
    expect(shown == [20])
}
test "a value that stays the same asks nothing" {
    set(second: 0, first: 1)
    expectCall("api.sum", count: 2)
    expect(shown == [0])
}
''')
        subprocess.run([recorder, "prepare", page, bundle], check=True)
        reference = subprocess.run([recorder, "record", bundle], check=True, capture_output=True)
        if b"ASSERT " in reference.stderr:
            raise ValueError(reference.stderr.decode())
        result = dict(page=str(page), bundle=str(bundle))
        prepare(recorder, result, folder, folder / "telegram/profile")
        compare(session, folder, result, host_environment(recorder, bundle, folder))
        if not result["same"] or result["steps"] != int((bundle / "steps").read_text()):
            raise ValueError(result)


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
