import struct


def sample_frames(data, program):
    frames = []
    offset = 0
    while offset < len(data):
        if len(data) - offset < 4:
            raise SystemExit(f"{program}: incomplete sample frame header at byte {offset}")
        size, = struct.unpack_from("<I", data, offset)
        offset += 4
        if size > len(data) - offset:
            raise SystemExit(f"{program}: sample frame at byte {offset} needs {size} bytes, got {len(data) - offset}")
        if size % 4:
            raise SystemExit(f"{program}: sample frame of {size} bytes does not contain whole f32 samples")
        frames.append(data[offset:offset + size])
        offset += size
    return frames
