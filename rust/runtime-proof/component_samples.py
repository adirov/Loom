"""Record supplemental hosts for component modules without changing their original scripts."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil

from corpus import prepare_fixture, uses_telegram
from first_causes import page_name
from replay import prepare


def record(row, host, swift, output):
    source = Path(row["page"])
    name = Path(row["bundle"]).name
    if not name.isdecimal():
        raise ValueError("expected a numeric bundle")
    imports = re.findall(r'^import (?:\w+ from )?"\./([^"]+)"', host.read_text(encoding="utf-8"), re.M)
    palette = host.name.endswith(".tokens.json")
    if not palette and source.name not in imports:
        raise ValueError(f"{host} must import ./{source.name}")
    folder = output / "sources" / name
    folder.mkdir(parents=True)
    for file in source.parent.glob("*.loom"):
        shutil.copyfile(file, folder / file.name)
    page = folder / "proof-host.loom"
    if page.exists():
        raise ValueError("reserved proof host filename")
    if palette:
        tokens = json.loads(host.read_text(encoding="utf-8"))
        body = source.read_text(encoding="utf-8")
        if not isinstance(tokens, dict) or not tokens or not all(
                isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9_.@#-]+", value)
                for value in (*tokens.keys(), *tokens.values())):
            raise ValueError("expected color token names and values")
        if not row["recorded"] or re.search(r"\bmeta\s+tokens\s*=", body):
            raise ValueError("a palette requires a recorded page without tokens")
        page.write_text("meta tokens = [" + json.dumps(tokens)[1:-1] + "]\n" + body, encoding="utf-8")
    else:
        shutil.copyfile(host, page)
    bundle = output / "bundles" / name
    profile = Path(row["corpus"]) / "telegram/profile"
    env = dict(os.environ, TZ="UTC", LC_ALL="C")
    if uses_telegram(source, Path(row["bundle"]), profile):
        env["LOOM_PROOF_PROFILE"] = str(profile)
    if palette:
        compiled = output / "compiled" / name
        prepare_fixture(swift, page, compiled, env, None)
        shutil.copytree(row["bundle"], bundle)
        shutil.copyfile(compiled / "page.loomb", bundle / "page.loomb")
    else:
        prepare_fixture(swift, page, bundle, env, None)
    if "LOOM_PROOF_PROFILE" in env:
        (bundle / "telegram-profile").touch()
    projection = output / "projection" / name
    projection.mkdir(parents=True)
    result = dict(page=str(source), host=str(host), corpus=row["corpus"], bundle=str(bundle),
                  projection=str(projection), recorded=True)
    prepare(swift, result, projection, profile)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("manifest", "hosts", "swift", "output"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir()
    hosts = args.hosts.resolve()
    with args.manifest.open() as rows, (output / "drawing.jsonl").open("x") as stream:
        for row in map(json.loads, rows):
            host = hosts / page_name(row["page"])
            host = (host if host.is_file() else host.with_suffix(".tokens.json")).resolve()
            if host.is_relative_to(hosts) and host.is_file():
                row.setdefault("corpus", str(args.manifest.resolve().parent))
                print(json.dumps(record(row, host, args.swift, output)), file=stream, flush=True)


if __name__ == "__main__":
    main()
