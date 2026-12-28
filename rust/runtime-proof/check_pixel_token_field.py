from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare


PEOPLE = '[["id": 1, "title": "Alice"], ["id": 2, "title": "Bob"], ["id": 3, "title": "Christopher"], ["id": 4, "title": "Dora"]]'
PAGES = (
    (340, 60, [], '''state query = ""
state name = "Alice"
VStack(spacing: 0) {
    TokenField("Search", text: $query, tokens: []).frame(height: 30).fillWidth()
    TokenField("To", text: $name, tokens: []).frame(height: 30).fillWidth()
}
'''),
    (200, 160, [], f'''state query = ""
VStack(spacing: 20) {{
    TokenField("To", text: $query, tokens: {PEOPLE}).frame(height: 32).fillWidth()
    TokenField("To", text: $query, tokens: {PEOPLE}).frame(height: 44).fillWidth()
}}.background("#242424")
'''),
    (200, 140, [step for name in ("add", "remove", "remove") for step in
               ({"handle": {"name": name, "args": []}}, {"advance": 60}, {"advance": 60}, {"advance": 600})], f'''state query = ""
state people = {PEOPLE}
on add() {{ people = people + [["id": 5, "title": "Eve"]] }}
on remove() {{ people = filter(people, p => p.id != people[0].id) }}
TokenField("To", text: $query, tokens: people).frame(width: 200, height: 140)
'''),
)


def check(swift, native):
    for width, height, actions, text in PAGES:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "recipients.loom"
            source.write_text(text)
            source.with_suffix(".mock.json").write_text(json.dumps(dict(
                width=width, height=height, actions=actions, scenarios={"rtl": {"direction": "rtl"}})))
            bundle = root / "bundles/0"
            folder = root / "projection/0"
            folder.mkdir(parents=True)
            subprocess.run([swift, "prepare", source, bundle], check=True)
            row = dict(page=str(source), recorded=True, bundle=str(bundle))
            prepare(swift, row, folder, root / "telegram/profile")
            if actions:
                os.environ.pop("TG_RUST_TOKENS", None)
            else:
                os.environ["TG_RUST_TOKENS"] = "0"
            result = page(row, swift, native, 120, root)
            if result["status"] != "equal" or not visible(result):
                raise ValueError(result)


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
