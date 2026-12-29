"""Helpers for validating the response stream used by ``compare.py``."""

import struct


def decode_answers(data: bytes) -> list[bytes | None]:
    """Decode length-prefixed answers and reject truncated records."""

    cursor = 0
    results: list[bytes | None] = []
    while cursor < len(data):
        if len(data) - cursor < 4:
            raise ValueError("incomplete response size")
        size = struct.unpack_from("<I", data, cursor)[0]
        cursor += 4
        if size == 0xFFFFFFFF:
            results.append(None)
            continue
        end = cursor + size
        if end > len(data):
            raise ValueError("incomplete response payload")
        results.append(data[cursor:end])
        cursor = end
    return results
