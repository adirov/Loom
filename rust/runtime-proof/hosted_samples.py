"""Supply static samples for matched empty Media slots in selected pixel results."""

import argparse
import json
import re
from pathlib import Path

from first_causes import page_name, projection_directory
from picture_catalog import picture_key
from picture_requests import MEDIA, requests
from sample_pictures import landscape


def sample_requests(row, missing_pictures):
    if missing_pictures:
        if row["status"] == "unavailable":
            for scale in (1, 2):
                error = row.get(str(scale), {}).get("error", "")
                match = re.search(r"frame \d+: picture ([^\r\n]+?): Resource", error)
                if match and not match[1].startswith(("lottie:", "placement:", "\x1f")):
                    yield dict(name=match[1], scale=scale)
        return
    if row["status"] != "equal":
        return
    names = {scale: set(row[str(scale)].get("unboundMedia", [])) for scale in (1, 2)}
    if not any(names.values()):
        return
    steps = int((Path(row["bundle"]) / "steps").read_text())
    projection = projection_directory(row) / "steps.gz"
    for request in requests(projection, steps, pattern=MEDIA):
        name = request["name"]
        if name in names[request["scale"]] and not name.startswith(("lottie:", "\x1f")):
            yield request


def prepare_samples(rows, output, missing_pictures=False):
    output.mkdir()
    pages = {}
    packets = {}
    for row in rows:
        images = []
        for request in sample_requests(row, missing_pictures):
            name, scale = request["name"], request["scale"]
            picture_key(request)
            for mode in ("day", "night"):
                key = name, mode, scale
                if key not in packets:
                    packets[key] = f"{len(packets)}.lpib"
                    (output / packets[key]).write_bytes(landscape(*key))
                images.append(dict(request, mode=mode, file=packets[key]))
        if images:
            pages[page_name(row["page"])] = dict(images=images)
    (output / "page-keys.json").write_text(json.dumps(pages))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--missing-pictures", action="store_true")
    args = parser.parse_args()
    with args.results.open(encoding="utf-8") as rows:
        prepare_samples(map(json.loads, rows), args.output, args.missing_pictures)
