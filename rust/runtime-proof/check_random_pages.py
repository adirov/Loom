import json
from pathlib import Path
import subprocess
import sys
import tempfile

from replay import compare, host_environment, prepare

STEPS = 24


def fixture(generator, source, seed):
    subprocess.run([generator, "--fixture", source, "--seed", str(seed), "--steps", str(STEPS)], check=True)
    page = source / "page.loom"
    scenario = json.loads(page.with_suffix(".mock.json").read_text(encoding="utf-8"))
    if len(scenario["actions"]) != STEPS:
        raise ValueError(f"seed {seed}: incomplete scenario")
    return page, scenario


def prepare_steps(recorder, page, bundle, actions):
    try:
        subprocess.run([recorder, "prepare", page, bundle], check=True, stderr=subprocess.PIPE)
    except subprocess.CalledProcessError as error:
        raise ValueError(error.stderr.decode(errors="replace") or str(error)) from error
    plan = bundle / "script.json"
    data = json.loads(plan.read_text())
    script, = data["scripts"]
    script["steps"] = [s for s in script["steps"] if s["op"] == "mock"]
    if [s["index"] for s in script["steps"]] != list(range(len(actions))):
        raise ValueError(f"{page}: incomplete script")
    steps = len(script["steps"]) + 1
    plan.write_text(json.dumps(data))
    (bundle / "steps").write_text(str(steps))
    return steps


def check_call_changes(recorder, folder, page, mismatch):
    source = page.read_text(encoding="utf-8")

    def changed(name, replacement):
        page.write_text(source.replace('; api.note("next", count)', replacement), encoding="utf-8")
        modified = folder / name
        subprocess.run([recorder, "prepare", page, modified], check=True)
        (modified / "steps").write_bytes((folder / "bundle" / "steps").read_bytes())
        result = mismatch(modified)
        if result is None:
            raise ValueError(f"{name}: changed page matched the recording")
        return result

    missing = changed("missing-call", "")
    if missing["step"] != 1 or not missing["issue"].startswith("state.receipts "):
        raise ValueError(f"expected a missing call at step 1: {missing}")
    argument = changed("changed-argument", '; api.note("next", count + 1)')
    if (argument["step"] != 1 or argument["channel"] != "calls"
            or any(argument[key] != argument["steps"] for key in ("state", "frame", "display", "access"))):
        raise ValueError(f"expected only the call argument to differ at step 1: {argument}")


def check(generator, recorder, session, seed):
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        page, scenario = fixture(generator, folder / "source", seed)
        bundle = folder / "bundle"
        steps = prepare_steps(recorder, page, bundle, scenario["actions"])
        prepare(recorder, dict(page=str(page), bundle=str(bundle)), folder, folder / "telegram/profile")
        env = host_environment(recorder, bundle, folder)

        def mismatch(candidate):
            result = dict(bundle=str(candidate))
            compare(session, folder, result, env)
            if result["steps"] != steps:
                raise ValueError(f"seed {seed}: expected {steps} checkpoints, got {result['steps']}")
            return None if result["same"] else result

        result = mismatch(bundle)
        if result is not None:
            print(json.dumps(dict(seed=seed, page=page.read_text(encoding="utf-8"), scenario=scenario,
                                  step=result["step"], channel=result["channel"], issue=result["issue"]),
                             ensure_ascii=False), flush=True)
            return False
        if seed == 1:
            check_call_changes(recorder, folder, page, mismatch)
        return True


if __name__ == "__main__":
    if len(sys.argv) not in (4, 5):
        raise SystemExit("usage: check_random_pages.py loom-runtime-random loom-runtime-record proof-session [seed]")
    generator, recorder, session = (Path(arg).resolve() for arg in sys.argv[1:4])
    seeds = [int(sys.argv[4])] if len(sys.argv) > 4 else range(1, 501)
    same = sum(check(generator, recorder, session, seed) for seed in seeds)
    print(f"{same} of {len(seeds)} pages match", file=sys.stderr)
    raise SystemExit(int(same != len(seeds)))
