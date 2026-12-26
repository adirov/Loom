import hashlib
import os
import subprocess
from pathlib import Path

crate = Path(__file__).resolve().parent
sources = crate.parents[1] / "Sources"
exe = ".exe" if os.name == "nt" else ""
obj = ".obj" if os.name == "nt" else ".o"
swiftc = os.environ.get("SWIFTC", "swiftc")
clang = os.environ.get("CLANG", "clang")


def environment():
    env = os.environ.copy()
    if os.name == "nt":
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Environment") as key:
                env["SDKROOT"] = winreg.QueryValueEx(key, "SDKROOT")[0]
        except OSError:
            pass
    return env


def build_swift(out, driver=True):
    env = environment()
    atomics = sources / "Loom2DAtomics"
    header = atomics / "include" / "Loom2DAtomics.h"
    module_map = out / "atomics" / "module.modulemap"
    module_map.parent.mkdir(parents=True, exist_ok=True)
    contents = f'module Loom2DAtomics {{\n header "{header.as_posix()}"\n export *\n}}\n'
    if not module_map.exists() or module_map.read_text(encoding="utf8") != contents:
        module_map.write_text(contents, encoding="utf8")
    flags = ["-O", "-wmo", "-j", "6", "-driver-force-response-files", "-module-cache-path", "modules",
             "-package-name", "loom", "-I", "atomics", "-I", "."]
    version = subprocess.check_output([swiftc, "--version"], cwd=out, env=env, timeout=20)
    signature = hashlib.sha256(version + env.get("SDKROOT", "").encode() + header.read_bytes() + contents.encode())

    def compile_unit(name, compiler, options, inputs, outputs):
        response = out / (name + ".rsp")
        args = [s.as_posix() if isinstance(s, Path) else s for s in [*options, *inputs]]
        text = "".join('"' + arg.replace('"', '\\"') + '"\n' for arg in args)
        signature.update(compiler.encode() + text.encode())
        for path in inputs:
            signature.update(path.read_bytes())
        stamp = out / (name + ".sha256")
        if stamp.exists() and stamp.read_text() == signature.hexdigest() and all(p.exists() for p in outputs):
            return
        print("Building", name, flush=True)
        response.write_text(text, encoding="utf8")
        subprocess.run([compiler, "@" + response.name], cwd=out, env=env, check=True, timeout=60)
        stamp.write_text(signature.hexdigest())

    objects = [out / ("Atomics" + obj)]
    compile_unit("Atomics", clang, ["-O2", "-c", "-I", header.parent, "-o", objects[0]],
                 [atomics / "Atomics.c"], objects)
    core = "World Solver Joints Collision Geometry ShapeCast Tree Math Admission SIMDOps"
    for name in ("LoomWorkers", "LoomPortableSIMD", "LoomSIMD", "Loom2DCore"):
        if name == "Loom2DCore":
            inputs = [sources / "Loom2D" / "Portable" / (s + ".swift") for s in core.split()]
        else:
            inputs = sorted((sources / name).glob("*.swift"))
        module = out / (name + ".swiftmodule")
        product = out / (name + obj)
        options = [*flags, "-parse-as-library", "-emit-module", "-emit-object", "-module-name", name,
                   "-emit-module-path", module, "-o", product]
        if os.name == "nt":
            options.append("-static")
        if name == "Loom2DCore":
            options.append("-enable-testing")
        compile_unit(name, swiftc, options, inputs, [module, product])
        objects.append(product)
    if driver:
        program = out / ("swift-reference" + exe)
        inputs = sorted((crate / "reference").glob("*.swift"))
        compile_unit("reference", swiftc, [*flags, *objects, "-o", program], inputs, [program])
        return program


def build_rust(out):
    target = out / "target"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target))
    subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml",
                    "--example", "compare"], env=env, check=True, timeout=60)
    return target / "release" / "examples" / ("compare" + exe)
