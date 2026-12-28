import sys


def read_replies(out, name, commands):
    text = (out / f"{name}.txt").read_text(encoding="utf-8")
    if not text.endswith("\n"):
        sys.exit(f"{name} returned an unterminated reply stream for {len(commands)} commands")
    replies = text.split("\n")[:-1]
    if len(replies) != len(commands):
        sys.exit(f"{name} returned {len(replies)} replies for {len(commands)} commands")
    for index, reply in enumerate(replies):
        if not reply.strip():
            sys.exit(f"{name} returned an empty reply for command {index + 1}: {commands[index][:200]}")
    return replies


def budget_command_reply(value, code):
    if (code == 1 and value.get("ok") is False and value.get("passed") is False
            and "error" not in value and isinstance(value.get("limits"), dict)
            and isinstance(value.get("measured"), dict)
            and isinstance(value.get("regressions"), list) and value["regressions"]):
        return {**value, "ok": True}, 0
    return value, code
