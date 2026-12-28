"""Process protocol helpers for the Swift and Rust glass comparator."""

from collections.abc import Callable, Sequence
from pathlib import Path
import os
import subprocess


class ProtocolError(RuntimeError):
    """The comparison driver returned an invalid response stream."""


def run_lines(
    program: Path,
    lines: Sequence[str],
    *,
    run: Callable[..., subprocess.CompletedProcess[str]] | None = None,
) -> list[str | None]:
    """Run a line driver, retrying only after a partial non-zero exit.

    A clean process must return exactly one line per request. A non-zero exit may
    return a strict prefix, in which case the next request is retried separately
    and the faulting request is marked as out of range.
    """
    if run is None:
        run = subprocess.run
    results: list[str | None] = []
    position = 0
    while position < len(lines):
        rest = lines[position:]
        done = run(
            [program],
            input="".join(line + "\n" for line in rest),
            text=True,
            capture_output=True,
            env=dict(os.environ, SWIFT_BACKTRACE="enable=no"),
        )
        text = (
            done.stdout
            if done.stdout.endswith("\n") or not done.stdout
            else done.stdout[: done.stdout.rfind("\n") + 1]
        )
        produced = text.splitlines()
        if done.returncode == 0:
            if len(produced) != len(rest):
                raise ProtocolError(
                    f"{program} exited successfully after producing {len(produced)} responses for {len(rest)} requests"
                )
            return results + produced
        if len(produced) >= len(rest):
            raise ProtocolError(
                f"{program} exited {done.returncode} after producing "
                f"{len(produced)} responses for {len(rest)} requests"
            )
        results += produced
        results.append(None)
        position += len(produced) + 1
    return results


def ensure_comparisons(total: int, out_of_range: int) -> None:
    """Fail a run that produced no comparable response at all."""
    if total and total == out_of_range:
        raise ProtocolError(f"all {total} comparison inputs were outside the driver response range")
