from pathlib import Path
import json
import subprocess
import sys
import tempfile

from pixels import page, visible
from replay import prepare


def rows(marked=None, mark="", text=False):
    colors = ["#cc3333", "#3366cc", "#33aa55", "#ddbb33"]
    return "VStack(spacing: 0) {\n" + "\n".join(
        (f'Text("Row {i} of the list")' if text else f'Rect().fill("{colors[i % 4]}")')
        + ".frame(width: 160, height: 14)" + (mark if i == marked else "")
        for i in range(24)) + "\n}"


def scroll(content, modifier=".bendsBottom()", height=72, name="s"):
    return f'ScrollView {{ {content} }}.id("{name}").frame(width: 160, height: {height}){modifier}'


def pages():
    corners = ".cornerRadius(16).clip()"
    inside = f"VStack(spacing: 0) {{ {scroll(rows())} }}{corners}"
    yield "rows", scroll(rows())
    yield "text", scroll(rows(text=True))
    yield "too low", scroll(rows(), height=20)
    yield "own corners", scroll(rows(), corners + ".bendsBottom()")
    yield "corners of a parent", inside
    yield "corners of two parents", f"VStack(spacing: 0) {{ {inside} }}.cornerRadius(24).clip()"
    yield "blurred row", scroll(rows(4, ".blur(4)"))
    yield "blurred parent", f"VStack(spacing: 0) {{ {scroll(rows())} }}.blur(4)"
    yield "shadow", scroll(rows() + ".shadow(radius: 3)")
    yield "bend inside a bend", scroll(
        'VStack(spacing: 0) { Rect().fill("#cc3333").frame(width: 160, height: 40) '
        + scroll(rows(), height=40, name="inner")
        + ' Rect().fill("#3366cc").frame(width: 160, height: 200) }')
    for kind in "fade", "slideBottom":
        leaving = ('if visible { Rect().fill("#111111").frame(width: 120, height: 10).cornerRadius(4)'
                   f'{".shadow(radius: 3)" if kind == "fade" else ""}.transition("{kind}/0.2/linear|{kind}/0.2/linear") }}')
        lines = rows().split("\n")
        yield f"leaving row, {kind}", scroll("\n".join(lines[:5] + [leaving] + lines[5:]))


def check(swift, native):
    for name, body in pages():
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "bend.loom"
            leaves = name.startswith("leaving")
            state = "state visible = true\non hide() { visible = false }\n" if leaves else ""
            source.write_text(f'{state}VStack(spacing: 0) {{ {body} }}.frame(width: 160, height: 100, alignment: .top)\n')
            source.with_suffix(".mock.json").write_text(json.dumps(dict(width=160, height=100, **(
                dict(actions=[dict(handle=dict(name="hide", args=[])), *(dict(advance=at) for at in (50, 100, 150, 200))])
                if leaves else {}))))
            if not leaves:
                source.with_suffix(".test.loom").write_text(f'''test "scroll" {{
    scroll(9, id: "s")
    scroll({27 if name.startswith("blurred") else 27.5}, id: "s")
    scroll(to: 400, id: "s")
}}
''')
            bundle = root / "bundles/0"
            folder = root / "projection/0"
            folder.mkdir(parents=True)
            subprocess.run([swift, "prepare", source, bundle], check=True)
            row = dict(page=str(source), recorded=True, bundle=str(bundle))
            prepare(swift, row, folder, root / "telegram/profile")
            result = page(row, swift, native, 120, root)
            if result["status"] != "equal" or not visible(result):
                raise ValueError(name, result)


if __name__ == "__main__":
    check(*map(Path, sys.argv[1:]))
