from pathlib import Path
import sys
import tempfile

from check_resize import encoded, record, replay

PAGE = '''state items = [
    ["id": "a", "name": "Alpha", "color": "#2ea6ff", "values": [10, 20]],
    ["id": "b", "name": "Beta", "color": "#ff4455", "values": [20, 10]]
]
VStack(spacing: 0) {
    ChartPreview(type: .line, series: items).frame(width: 240, height: 48).id("preview")
    ChartLegend(series: items).frame(width: 240, height: 40).id("legend")
    ChartPreview(type: .line, series: items).frame(width: 240, height: 48).disabled(true).id("disabled")
}
'''


def check(swift, rust):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        frame, = record(swift, root, PAGE, (240, 136), [])
        for name, actions in [
            ("preview", ["Shorter Period", "Longer Period", "Reset Range"]),
            ("legend", ["Alpha", "Beta"]),
            ("disabled", []),
        ]:
            node, = [path for (path, key), data in frame.items() if key == "id" and data == encoded(name)]
            offered = frame[node, "access.offered"]
            if offered != "[" + ",".join(map(encoded, actions)) + "]":
                raise ValueError(f"{name} offered {offered}, expected {actions}")
        replay(swift, rust, root, 1)


if __name__ == "__main__":
    check(*(Path(arg).resolve() for arg in sys.argv[1:]))
