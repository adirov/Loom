import gzip
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from pixels import page


def check(swift, native):
    for name, width, text in (("a field narrower than its prompt", 40, ""), ("a field narrower than its icon", 16, ""),
                              ("a narrow field with a query", 60, "abc"), ("a wide field", 140, "")):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "search.loom"
            bundle = root / "bundle"
            source.write_text(f'''state query = "{text}"

ZStack {{
    SearchField(text: $query, placeholder: "Search").frame(width: {width}, height: 30)
}}.frame(width: 160, height: 60).background("#ffffff")
''')
            subprocess.run([swift, "prepare", source, bundle], check=True)
            hosts = root / "hosts"
            hosts.touch()
            events = subprocess.check_output([swift, "project", bundle, hosts])
            (root / "steps.gz").write_bytes(gzip.compress(events))
            row = dict(recorded=True, page=str(source), bundle=str(bundle), projection=str(root))
            result = page(row, swift, native, 60, root)
            if result["status"] != "equal" or not all(result[str(scale)]["nonuniformFrames"] for scale in (1, 2)):
                raise ValueError(f"{name}: {json.dumps(result)}")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
