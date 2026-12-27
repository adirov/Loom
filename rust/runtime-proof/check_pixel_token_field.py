from pathlib import Path
import json
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare


PEOPLE = '[["id": 1, "title": "Alice"], ["id": 2, "title": "Bob"], ["id": 3, "title": "Christopher"], ["id": 4, "title": "Dora"]]'
PAGES = (
    (340, 60, '''state query = ""
state name = "Alice"
VStack(spacing: 0) {
    TokenField("Search", text: $query, tokens: []).frame(height: 30).fillWidth()
    TokenField("To", text: $name, tokens: []).frame(height: 30).fillWidth()
}
'''),
    (200, 160, f'''state query = ""
VStack(spacing: 20) {{
    TokenField("To", text: $query, tokens: {PEOPLE}).frame(height: 32).fillWidth()
    TokenField("To", text: $query, tokens: {PEOPLE}).frame(height: 44).fillWidth()
}}.background("#242424")
'''),
)


def check(swift, native):
    for width, height, text in PAGES:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "recipients.loom"
            source.write_text(text)
            source.with_suffix(".mock.json").write_text(json.dumps(dict(
                width=width, height=height, scenarios={"rtl": {"direction": "rtl"}})))
            bundle = root / "bundles/0"
            folder = root / "projection/0"
            folder.mkdir(parents=True)
            subprocess.run([swift, "prepare", source, bundle], check=True)
            row = dict(page=str(source), recorded=True, bundle=str(bundle))
            prepare(swift, row, folder, root / "telegram/profile")
            result = page(row, swift, native, 120, root)
            if result["status"] != "equal" or not visible(result):
                raise ValueError(result)


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
