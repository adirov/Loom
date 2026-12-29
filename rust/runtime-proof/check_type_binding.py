import json
from pathlib import Path
import subprocess
import sys
import tempfile

from replay import compare, host_environment, prepare


def check(swift, rust):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        page, bundle = root / "username.loom", root / "bundle"
        page.write_text('''import api
state username = ""
state reply = "" from api.lookup(username)
state atChange = ""
VStack {
    if username == "@ada" { Text("Checking") }
    TextField("Username", text: $username).id("name").onChange {
        atChange = reply
        username = newValue == "@ada" ? "ada" : newValue
    }
}
''')
        page.with_suffix(".libraries.json").write_text(json.dumps(dict(
            name="api", summary="API", functions=[dict(
                name="api.lookup", parameters=["name"], optional=0,
                kind="source", access="public", summary="Check name")])))
        replies = {"": "empty", "@ada": "raw", "ada": "normalized", "ada1": "appended"}
        page.with_suffix(".mock.json").write_text(json.dumps(
            dict(libraries={"api.lookup": {"byArgument": replies}})))
        page.with_suffix(".test.loom").write_text('''test "each spelling is checked once" {
    type("name", "@ada")
    expect(username == "ada")
    expect(atChange == "raw" && reply == "normalized")
    expectCall("api.lookup", args: ["@ada"], count: 1)
    expectCall("api.lookup", args: ["ada"], count: 1)
    type("name", "1")
    expect(username == "ada1")
    expect(atChange == "appended" && reply == "appended")
    expectCall("api.lookup", args: ["ada1"], count: 1)
}
''')
        subprocess.run([swift, "prepare", page, bundle], check=True)
        reference = subprocess.run([swift, "record", bundle], capture_output=True, check=True)
        if b"ASSERT " in reference.stderr:
            raise ValueError(reference.stderr.decode())
        result = dict(page=str(page), bundle=str(bundle))
        prepare(swift, result, root, root / "telegram/profile")
        compare(rust, root, result, host_environment(swift, bundle, root))
        if not result["same"] or result["steps"] != int((bundle / "steps").read_text()):
            raise ValueError(result)


if __name__ == "__main__":
    check(*(Path(arg).resolve() for arg in sys.argv[1:]))
