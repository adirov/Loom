"""Supply static samples for matched empty Media slots in selected pixel results."""

import argparse
import json
from pathlib import Path

from first_causes import page_name, projection_directory
from picture_catalog import picture_key
from picture_requests import MEDIA, requests
from sample_pictures import landscape


def prepare_samples(rows, output):
    output.mkdir()
    pages = {}
    packets = {}
    for row in rows:
        if row["status"] != "equal":
            continue
        names = {scale: set(row[str(scale)].get("unboundMedia", [])) for scale in (1, 2)}
        if not any(names.values()):
            continue
        steps = int((Path(row["bundle"]) / "steps").read_text())
        projection = projection_directory(row) / "steps.gz"
        images = []
        for request in requests(projection, steps, pattern=MEDIA):
            name, scale = request["name"], request["scale"]
            if name not in names[scale] or name.startswith(("lottie:", "\x1f")):
                continue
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
    args = parser.parse_args()
    with args.results.open() as rows:
        prepare_samples(map(json.loads, rows), args.output)
