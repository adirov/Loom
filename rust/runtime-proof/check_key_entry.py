from pathlib import Path
import sys
import tempfile

from check_resize import encoded, record, replay

PAGE = '''VStack {
    KeyEntry(text: "123", selection: 3).accessibility("Amount", value: "In stars", help: "Type here").id("amount")
    KeyEntry(text: "Ann", selection: 3).accessibility("Name", value: "", help: "Type here").id("name")
}
'''


def check(swift, rust):
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        frame, = record(swift, root, PAGE, (240, 136), [])
        for name, value, hint in [("amount", "123", "In stars"), ("name", "Ann", "Type here")]:
            node, = [path for (path, key), data in frame.items() if key == "id" and data == encoded(name)]
            spoken = frame[node, "access.value"], frame[node, "access.help"]
            if spoken != (encoded(value), encoded(hint)):
                raise ValueError(f"{name} read {spoken}, expected {value} and {hint}")
        replay(swift, rust, root, 1)


if __name__ == "__main__":
    check(*(Path(arg).resolve() for arg in sys.argv[1:]))
