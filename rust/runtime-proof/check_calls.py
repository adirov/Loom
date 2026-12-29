import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from replay import compare, host_environment, prepare

PAGE = '''import api
import time
state answer = 0
on send() { api.sendMedia("gif", false, false); emit("sent", "gif") }
on done() {
    api.save()
    api.close()
}
on load() { answer = await api.download("file") }
on stop() { time.cancelAwaits() }
Text("\\(answer)")
'''
TEST = '''test "send, save and close, cancel a download" {
    handle("send")
    handle("done")
    handle("load")
    handle("stop")
}
'''
CHANGES = dict(
    silent=('"gif", false, false', '"gif", true, false'),
    scheduled=('"gif", false, false', '"gif", false, true'),
    lost_event=('; emit("sent", "gif")', ''),
    lost_call=('    api.close()\n', ''),
    twice=('    api.save()\n', '    api.save()\n    api.save()\n'),
    swapped=('api.save()\n    api.close()', 'api.close()\n    api.save()'),
    early_event=('api.sendMedia("gif", false, false); emit("sent", "gif")',
                 'emit("sent", "gif"); api.sendMedia("gif", false, false)'),
    not_cancelled=('time.cancelAwaits()', ''),
)


def check(recorder, session):
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        functions = [dict(name=name, parameters=parameters, optional=0, kind=kind, access="public", summary="Call")
                     for name, parameters, kind in (("api.sendMedia", ["id", "silent", "scheduled"], "action"),
                                                    ("api.save", [], "action"), ("api.close", [], "action"),
                                                    ("api.download", ["id"], "async"))]

        def bundle(name, text):
            page = folder / f"{name}.loom"
            page.write_text(text)
            page.with_suffix(".libraries.json").write_text(json.dumps(
                dict(name="api", summary="API", functions=functions)))
            page.with_suffix(".mock.json").write_text(json.dumps(
                dict(libraries={f["name"]: {"delayMs": 1000, "value": 1} if f["kind"] == "async" else {} for f in functions})))
            page.with_suffix(".test.loom").write_text(TEST)
            output = folder / name
            subprocess.run([recorder, "prepare", page, output], check=True)
            return output

        recorded = bundle("page", PAGE)
        result = dict(page="page", bundle=str(recorded))
        prepare(recorder, result, folder, folder / "profile")
        environment = host_environment(recorder, recorded, folder)
        compare(session, folder, result, environment)
        if not result["same"]:
            raise ValueError(result)
        missed = []
        for name, (old, new) in CHANGES.items():
            assert PAGE.count(old) == 1, name
            changed = bundle(name, PAGE.replace(old, new))
            shutil.copyfile(recorded / "steps", changed / "steps")
            result = dict(page=name, bundle=str(changed))
            compare(session, folder, result, environment)
            print(name, result.get("channel", "same"), result.get("issue", ""))
            if result["same"] or result["frame"] != result["steps"] or result["display"] != result["steps"]:
                missed.append(name)
        if missed:
            raise ValueError(f"not caught: {', '.join(missed)}")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
