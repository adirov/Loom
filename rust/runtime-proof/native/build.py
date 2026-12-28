import argparse
import os
from pathlib import Path
import shutil
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("output", type=Path)
args = parser.parse_args()
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
root = Path(__file__).resolve().parents[3]
gpui = root / "Devkit/gpui"
manifest = out / "Cargo.toml"
manifest.write_text(f"""[workspace]
[package]
name = "loom-proof-pixels"
version = "0.1.0"
edition = "2024"
[[bin]]
name = "loom-proof-pixels"
path = "{Path(__file__).with_name('main.rs').resolve().as_posix()}"
[[bin]]
name = "loom-proof-software"
path = "{Path(__file__).with_name('software.rs').resolve().as_posix()}"
[dependencies]
loom-gpui = {{ path = "{gpui.as_posix()}", features = ["capture","runtime-render"] }}
loom-render = {{ path = "{(root/'rust/render').as_posix()}" }}
loom-runtime = {{ path = "{(root/'rust/runtime').as_posix()}" }}
loom-wire-bytes = {{ path = "{(root/'rust/wire-bytes').as_posix()}" }}
""")
shutil.copyfile(gpui / "Cargo.lock", out / "Cargo.lock")
subprocess.run(["cargo", "build", "-j", "5", "--offline", "--release", "--manifest-path", manifest],
               cwd=gpui, check=True, env=dict(os.environ, CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR", str(out/"target"))))
