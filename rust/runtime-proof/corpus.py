import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import sys

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT.parent / "out"
DEMO = ROOT / "Tests/Fixtures/demos"


def uses_telegram(source, bundle, profile):
    return (profile.parent in source.parents or "/Devkit/desktop/fixtures/" in source.as_posix()
            or (bundle / "telegram-profile").is_file())


def prepare_fixture(swift, path, bundle, env, base):
    marker = bundle / "telegram-profile"
    marker.unlink(missing_ok=True)
    command = [swift, "prepare", path, bundle]
    try:
        subprocess.run(command, env=env, capture_output=True, check=True, timeout=120)
    except subprocess.CalledProcessError as error:
        if base is None:
            raise
        profile = base / "telegram/profile"
        if (base / "generated/gallery" not in path.parents or not profile.is_dir()
                or "LOOM_PROOF_PROFILE" in env
                or not re.match(rb"^\d+:\d+: unknown (library|view) ", error.stderr or b"")):
            raise
        env["LOOM_PROOF_PROFILE"] = str(profile)
        subprocess.run(command, env=env, capture_output=True, check=True, timeout=120)
        marker.touch()


def smoke():
    yield from sorted(DEMO.glob("*.loom"))
    yield ROOT / "Devkit/Templates/widget/counter.loom"
    yield ROOT / "Tests/Fixtures/format/format.v9.loomb"
    yield ROOT / "Devkit/desktop/demo/welcome.loom"
    yield ROOT / "Devkit/desktop/demo/input.loom"


def telegram(repo, folder):
    resources = repo / "packages/LoomTelegram/Sources/LoomTelegram/Resources"
    profile = folder / "profile"
    profile.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(repo / "Telegram-Mac/en.lproj/Localizable.strings", profile / "Localizable.strings")
    libraries = []
    for library in json.loads((resources / "TelegramLibraries.json").read_text(encoding="utf-8")):
        if library.get("scope") == "host":
            continue
        prefix = library["name"] + "."
        for function in library["functions"]:
            if not function["name"].startswith(prefix):
                function["name"] = prefix + function["name"]
            names = function.setdefault("parameters", [])
            function.setdefault("optional", 0)
            if "sensitive" in library:
                function.setdefault("sensitive", library["sensitive"])
            if "parameterTypes" in function:
                function["parameterDetails"] = [
                    dict(name=n, type=t.rstrip("?"), nullable=t.endswith("?"))
                    for n, t in zip(names, function["parameterTypes"])
                ]
        name = f"library-{len(libraries)}.json"
        (profile / name).write_text(json.dumps(library, ensure_ascii=False), encoding="utf-8")
        libraries.append(name)
    contracts = json.loads((resources / "contracts.json").read_text(encoding="utf-8"))["contracts"]
    core = (resources / "prelude.loom").read_text(encoding="utf-8") + "\n"

    def component(name):
        return contracts.get(name, {}).get("component", name)

    for name, spec in sorted(contracts.items()):
        if not spec.get("base"):
            continue
        params = spec["parameters"]
        keys = [re.split("[ =:]", param)[0] for param in params]
        args = [spec.get("map", {}).get(key, key) + ": " + key for key in keys]
        if spec.get("variant"):
            args.append("variant: ." + spec["variant"])
        call = component(spec["base"]) + "(" + ", ".join(args) + ")"
        if spec.get("content"):
            call += " { content }"
        core += f"component {component(name)}({', '.join(params)}) {{ {call} }}\n"
    for family in sorted((resources / "families").glob("*.loom")):
        core += "\n//@family " + family.stem + "\n" + family.read_text(encoding="utf-8")
    t = [i / 32 for i in range(33)]
    alphas = [0.6] + [0.6 * (1 - x ** 3 * (x * (x * 6 - 15) + 10)) for x in t]
    colors = ", ".join(f"color(.background, opacity: {a})" for a in alphas)
    stops = ", ".join(str(0.4 + 0.6 * x) for x in t)
    core = core.replace("{{barFadeColors}}", f"[{colors}]").replace("{{barFadeStops}}", f"[0.0, {stops}]")
    (profile / "prelude.loom").write_text(core, encoding="utf-8")
    (profile / "profile.json").write_text(json.dumps(dict(name="Telegram", prelude="prelude.loom", libraries=libraries)), encoding="utf-8")
    shutil.copytree(resources / "modules", profile / "modules", dirs_exist_ok=True)
    pages = []
    for pattern in ("*/Sources/Loom", "*/Sources/*/Loom"):
        for source in sorted((repo / "packages").glob(pattern)):
            dest = folder / source.relative_to(repo)
            for path in source.rglob("*"):
                if not path.is_file() or path.suffix not in (".loom", ".json", ".svg"):
                    continue
                target = dest / path.relative_to(source)
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, target)
                if path.parent == source and page(path):
                    pages.append(target)
    return sorted(pages)


def page(path):
    return path.suffix in (".loom", ".loomb") and not path.name.endswith((".mock.loom", ".test.loom"))


def local(swift, folder):
    generated = folder / "generated"
    subprocess.run([swift, "generate", generated], check=True)
    commit = subprocess.check_output(["git", "-C", os.environ["LOOM_DEMOS_DIR"], "rev-parse", "HEAD"])
    (generated / "loom-demo-commit").write_bytes(commit)
    fixture = ROOT / "Tests/Fixtures/demos/message-finder.mock.json"
    shutil.copyfile(fixture, generated / "gallery/game-message-finder/page.mock.json")
    yield from sorted(generated.glob("gallery/*/page.loom"))
    for item in sorted((ROOT / "rust/tools/src/fuzz/samples").glob("fuzz-*.loom.txt")):
        target = generated / item.stem
        shutil.copyfile(item, target)
        yield target
    for name in sorted(subprocess.check_output(["git", "ls-files", "*.loom", "*.loomb"], cwd=ROOT, text=True).splitlines()):
        source = ROOT / name
        if not page(source) or name.startswith("Tests/Fixtures/gallery/"):
            continue
        if "LoomLayoutBench/Scenes/Scenarios/" in name:
            target = generated / source.name
            shutil.copyfile(source, target)
            yield target
        else:
            yield source


def compare_state(swift, rust, bundle, env):
    with tempfile.TemporaryFile() as diagnostics:
        with subprocess.Popen([swift, "core", bundle], env=env, stdout=subprocess.PIPE, stderr=diagnostics) as reference:
            try:
                checked = subprocess.run([rust, bundle], stdin=reference.stdout, capture_output=True, timeout=180)
                reference.stdout.close()
                code = reference.wait(timeout=30)
            finally:
                reference.kill()
            diagnostics.seek(0)
            message = checked.stderr.decode(errors="replace").strip()
            if code:
                errors = diagnostics.read().decode(errors="replace").splitlines()
                message += "\n" + next((line for line in reversed(errors) if not line.startswith("ASSERT ")), f"Swift exited {code}")
            summary = checked.stdout.decode(errors="replace").strip()
            counts = re.fullmatch(r"(\d+)/(\d+) state steps match", summary)
            return {
                "summary": summary,
                "matched_steps": int(counts[1]) if counts else 0,
                "reported_steps": int(counts[2]) if counts else 0,
                "expected_steps": int((bundle / "steps").read_text()),
                "first_issue": message.strip()[:1000],
                "swift_exit": code, "rust_exit": checked.returncode,
            }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("selection", choices=["smoke", "local", "telegram", "all"])
    parser.add_argument("--telegram", type=Path)
    parser.add_argument("--swift", type=Path, default=OUT / "swift/release/loom-runtime-record")
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--rust-decoder", type=Path)
    parser.add_argument("--rust-session", type=Path)
    parser.add_argument("--compare", type=Path, default=OUT / "rust/release/loom-runtime-proof")
    args = parser.parse_args()
    os.environ.update(TZ="UTC", LC_ALL="C")
    base = OUT / "proof" / args.selection
    base.mkdir(parents=True, exist_ok=True)
    cases = []
    if args.selection == "smoke":
        cases.extend(smoke())
    if args.selection in ("local", "all"):
        cases.extend(local(args.swift, base))
    if args.selection in ("telegram", "all"):
        if not args.telegram:
            parser.error("supply --telegram CHECKOUT")
        cases.extend(telegram(args.telegram, base / "telegram"))
    manifest = base / "results.jsonl"
    print(len(cases), "inputs", flush=True)

    def check(pair):
        index, path = pair
        env = os.environ.copy()
        if base / "telegram" in path.parents or args.telegram and ROOT / "Devkit/desktop/fixtures" in path.parents and (base / "telegram/profile").is_dir():
            env["LOOM_PROOF_PROFILE"] = str(base / "telegram/profile")
        bundle = base / "bundles" / str(index)
        result = dict(page=str(path), bundle=str(bundle), recorded=False, same=False)
        try:
            if path.name == "counter.loom" and (path.parent / "host.json").exists():
                target = base / "widget" / path.name
                target.parent.mkdir(exist_ok=True)
                for sibling in path.parent.glob("counter.*"):
                    shutil.copyfile(sibling, target.parent / sibling.name)
                shutil.copyfile(path.parent / "host.json", target.with_suffix(".libraries.json"))
                path = target
            if path.name == "message-finder.loom":
                target = base / "finder" / str(index) / path.name
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, target)
                shutil.copyfile(ROOT / "Tests/Fixtures/demos/message-finder.mock.json", target.with_suffix(".mock.json"))
                path = target
            prepare_fixture(args.swift, path, bundle, env, base if args.telegram else None)
            if args.rust_decoder:
                binary = str(bundle / "page.loomb")
                decoded = subprocess.run([args.rust_decoder], input=binary + "\n", text=True, capture_output=True, timeout=30)
                expected = binary + "\t" + (bundle / "model.tsv").read_text() + "\n"
                result["rust_model_same"] = decoded.returncode == 0 and decoded.stdout == expected
                if not result["rust_model_same"]:
                    result["rust_model_error"] = decoded.stderr.strip() or decoded.stdout.strip()
            if args.rust_session:
                try:
                    result["rust_state"] = compare_state(args.swift, args.rust_session, bundle, env)
                except subprocess.TimeoutExpired as error:
                    result["rust_state"] = dict(matched_steps=0, reported_steps=0, expected_steps=int((bundle / "steps").read_text()),
                                                first_issue=str(error), swift_exit=None, rust_exit=None)
            checked = subprocess.run([args.compare, args.swift, args.candidate or args.swift, bundle], env=env, capture_output=True, check=True, timeout=180)
            assertions = sorted(set(line for line in checked.stderr.decode(errors="replace").splitlines() if line.startswith("ASSERT ")))
            if assertions:
                result["assertions"] = assertions
            result.update(same=True, recorded=True)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            lines = (error.stderr or str(error).encode()).decode(errors="replace").splitlines()
            result["error"] = "\n".join(line for line in lines if not line.startswith("ASSERT "))[:2000] or str(error)
            if error.cmd[0] == args.compare:
                try:
                    subprocess.run([args.swift, "record", bundle], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, check=True, timeout=180)
                    result["recorded"] = True
                except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
                    pass
        return result

    same = recorded = assertions = model_failed = 0
    state_same = state_expected = state_failed = 0
    with manifest.open("w") as results, ThreadPoolExecutor(max_workers=2) as workers:
        for item in workers.map(check, enumerate(cases)):
            print(json.dumps(item), file=results, flush=True)
            assertions += len(item.get("assertions", []))
            model_failed += item.get("rust_model_same") is False
            if "rust_state" in item:
                state = item["rust_state"]
                state_same += state["matched_steps"]
                state_expected += state["expected_steps"]
                state_failed += not (state["rust_exit"] == state["swift_exit"] == 0
                                     and 0 < state["matched_steps"] == state["reported_steps"] == state["expected_steps"])
            same += item["same"]
            recorded += item["recorded"]
            if not item["same"]:
                print(item["page"], item["error"][:220], flush=True)
    print(f"{recorded} of {len(cases)} pages recorded, {same} of {len(cases)} pages the same")
    print(f"{assertions} failed fixture assertions")
    if args.rust_session:
        print(f"{state_same} of {state_expected} Rust state steps match, {state_failed} incomplete or differing bundles")
    return int(same != len(cases) or assertions > 0 or model_failed > 0 or state_failed > 0)


if __name__ == "__main__":
    sys.exit(main())
