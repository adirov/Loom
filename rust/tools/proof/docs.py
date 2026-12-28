import json
import re
import subprocess
import sys


def response(binary, arguments):
    done = subprocess.run([binary, "docs", *arguments], capture_output=True, timeout=60)
    return done.returncode, done.stdout, done.stderr


def compare(swift, rust):
    cases = [[], ["prelude"], ["unknown.QQ987"]]
    topics = json.loads(response(swift, ["--json"])[1])["topics"]
    for topic in topics:
        if topic == "prelude":
            continue
        plain = response(swift, [topic])[1]
        pages = re.match(rb".*: part 1 of (\d+) ", plain)
        cases.append([topic])
        cases.extend([topic, str(i)] for i in range(1, 1 + (int(pages[1]) if pages else 1)))
        cases.append([topic, "999"])
    cases.extend(query.split() for query in [
        "view/VStack", "modifier/opacity", "library/audio", "library/audio.play", "ScrollView",
        "modifier/glass", "modifier/glassGroup", "modifier/accessibility",
        "grep modifiers", "grep unlikelytermxyz", "grep view modifier",
        "search VoiceOver", "search text input", "search animation", "search clasification",
        "search slot", "search scrolling", "search list height", "search wrapping text",
        "search timer", "search camera", "search glass", "search audio.play", "search .padding",
        "search colour", "search motion", "search accessibility label", "search unknowntermxyz",
    ])
    equal = 0
    for case in cases:
        for options in [[], ["--json"]]:
            args = case + options
            if response(swift, args) == response(rust, args):
                equal += 1
            else:
                print("different", args)
    print(f"{equal}/{len(cases)*2} docs transcripts equal")
    return equal == len(cases)*2


if __name__ == "__main__":
    sys.exit(not compare(*sys.argv[1:]))
