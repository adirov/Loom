import argparse
import os
import subprocess
import sys
from pathlib import Path

parser = argparse.ArgumentParser(description="Draw the same random and heavy pictures with Swift and Rust and compare every pixel. "
                                 "Pictures and shapes are drawn in Rust only, their answers were recorded with Swift.")
parser.add_argument("out", type=Path, help="directory for build products")
parser.add_argument("--cases", type=int, default=4000, help="random cases for each seed")
parser.add_argument("--seeds", type=int, default=5)
parser.add_argument("--speed", action="store_true", help="measure the heavy pictures too")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
package = crate.parents[1]
suffix = ".exe" if os.name == "nt" else ""
driver = out / f"driver{suffix}"
rust = out / "target" / "release" / "examples" / f"compare{suffix}"
env = dict(os.environ, LOOM_PORTABLE="1", CARGO_TARGET_DIR=str(out / "target"))

build = ["swift", "build", "-c", "release", "--package-path", package, "--scratch-path", out / ".build",
         "--target", "LoomUI", "-Xswiftc", "-enable-testing"]
subprocess.run(build, check=True, env=env)
products = Path(subprocess.run([*build, "--show-bin-path"], check=True, env=env, capture_output=True, text=True).stdout.strip())
unused = ("LoomCompiler", "LoomTiledImport", "loom")
library = Path(env.get("LOOM_RUST_LIBRARY", package / "rust" / "target" / "release"))
system = ["ws2_32", "userenv", "ntdll", "bcrypt", "dbghelp"] if os.name == "nt" else []
objects = [path for path in [*products.glob("*.o"), *products.glob("*.objlib/*.o"), *products.glob("*.build/**/*.o")]
           if not path.relative_to(products).parts[0].startswith(unused) and "-tool" not in str(path)]
files = out / "files"
files.write_text("\n".join(f'"{path.as_posix()}"' for path in [*sorted((crate / "reference").glob("*.swift")), *objects]))
linker = ["-use-ld=lld"] if os.name == "nt" else []
subprocess.run(["swiftc", "-O", "-wmo", *linker, "-I", products, "-I", products / "Modules", "-I", package / "rust" / "bridge" / "include",
                f"@{files}", "-L", library, "-lloom_bridge", *(f"-l{name}" for name in system), "-o", driver], check=True, env=env)
subprocess.run(["cargo", "build", "--release", "--offline", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
               check=True, env=env)

cases, answers = out / "cases", crate / "reference" / "answers.txt"
failed = False
for seed in range(1, args.seeds + 1):
    failed |= subprocess.run([driver, "random", cases, answers, str(args.cases), str(seed)]).returncode != 0
    failed |= subprocess.run([rust, cases]).returncode != 0
names = subprocess.run([driver, "names"], check=True, capture_output=True, text=True).stdout.split()
for name in names:
    runs = str(200 if name in ("icon", "avatar") or "small" in name else 7) if args.speed else "0"
    print(name, flush=True)
    failed |= subprocess.run([driver, "heavy", cases, answers, name, runs]).returncode != 0
    failed |= subprocess.run([rust, cases, runs]).returncode != 0
cases.unlink()
sys.exit(failed)
