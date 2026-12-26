import argparse
import base64
import os
import random
import struct
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare Rust and Swift audio reads, including the exact wire bytes or error.")
parser.add_argument("out", type=Path, help="directory for build products and the Swift reference driver")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
sources = crate.parents[1] / "Sources"
reference = out / "main.swift"
reference.write_text(r"""import Foundation

while let line = readLine() {
    let parts = line.split(separator: " ", omittingEmptySubsequences: false)
    let data = (Data([9, 8, 7]) + Data(base64Encoded: String(parts[2]))!).dropFirst(3)
    let limits = [LoomAudioLimits.untrusted, .plugin, .standard][Int(parts[1])!]
    do {
        let result: LoomAudioPayload
        switch parts[0] {
        case "p": result = try LoomAudioPayload.decode(data, limits: limits)
        case "w": result = try LoomAudioPayload.decodeWave(data, limits: limits)
        default:
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            result = try InterchangeFile(Array(data)).decode(limits: limits)
        }
        print(result.encoded().base64EncodedString())
    } catch { print("!\(error)") }
}
""")
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
swiftc = os.environ.get("SWIFTC", "swiftc")
module = out / "LoomWireBytes.swiftmodule"
obj = out / ("wire.obj" if os.name == "nt" else "wire.o")
swift_program = out / ("swift-reference.exe" if os.name == "nt" else "swift-reference")
rust_program = out / "target" / "release" / "examples" / ("compare.exe" if os.name == "nt" else "compare")
flags = ["-O", "-j", "6", "-module-cache-path", str(out / "modules")]
subprocess.run([swiftc, *flags, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", "LoomWireBytes",
                "-emit-module-path", module, sources / "LoomWireBytes" / "WireBytes.swift", "-o", obj], check=True, cwd=out)
inputs = [sources / "LoomAudioPayload" / name for name in ("AudioPayload.swift", "PCMFile.swift", "Wave.swift", "InterchangeFile.swift")]
subprocess.run([swiftc, *flags, "-I", out, *inputs, reference, obj, "-o", swift_program], check=True, cwd=out)
subprocess.run(["cargo", "build", "--release", "--offline", "-j", "6", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
               env=env, check=True)

rng = random.Random(360)
def chunk(tag, data):
    return tag + struct.pack("<I", len(data)) + data + bytes(len(data) % 2)

def wave(fmt, samples):
    return chunk(b"RIFF", b"WAVE" + chunk(b"JUNK", b"\xff") + chunk(b"fmt ", fmt) + chunk(b"data", samples))

cases = set()
def add(mode, source):
    cases.add((mode, source))
    for end in range(len(source)):
        cases.add((mode, source[:end]))
    for index in range(len(source)):
        for value in (0, 1, 255, rng.randrange(256)):
            cases.add((mode, source[:index] + bytes([value]) + source[index+1:]))
    cases.add((mode, source + b'\0'))

for rate in (7999, 8000, 44100, 48000, 48001):
    for channels in (0, 1, 2, 3):
        for frames in (0, 1, 2, 8, 0xffffffff):
            header = struct.pack('<4sHBBII', b'TGA1', 1, channels, 0, rate, frames)
            words = [rng.choice([0, 0x80000000, 1, 0x40800000, 0xc0800000, 0x7fc00000, rng.getrandbits(32)]) for _ in range(channels * min(frames, 8))]
            add("p", header + b''.join(struct.pack('<I', word) for word in words))

for tag, bits in ((1,8),(1,16),(1,24),(1,32),(3,32),(3,64)):
    for channels in (1,2):
        for precision in (None, bits, max(1,bits-4)):
            width = bits//8
            header = struct.pack('<HHIIHH', tag if precision is None else 65534, channels, 8000, 8000*channels*width, channels*width, bits)
            if precision is not None:
                header += struct.pack('<HHIH',22,precision,4 if channels == 1 else 3,tag) + bytes.fromhex('000000001000800000aa00389b71')
            for fill in (bytes(width*channels*8), rng.randbytes(width*channels*8)):
                add("w", wave(header, fill))

def iff_chunk(tag, body):
    return tag + struct.pack(">I",len(body)) + body + bytes(len(body)%2)

for kind in (b'AIFF', b'AIFC'):
    codecs = [b'NONE'] if kind == b'AIFF' else [b'NONE',b'twos',b'sowt',b'in24',b'in32',b'fl32',b'fl64',b'raw ',b'ALAW',b'ulaw',b'??? ']
    for codec in codecs:
        for channels in (1,2):
            for bits in (8,16,24,32):
                width = {b'fl64':8,b'fl32':4,b'in32':4,b'in24':3,b'ALAW':1,b'ulaw':1,b'raw ':1}.get(codec,bits//8)
                common = struct.pack(">HIHHQ",channels,4,bits,16383+12,8000 << 51)
                if kind == b'AIFC': common += codec
                sound = bytes(8) + rng.randbytes(width*channels*4)
                add("i", iff_chunk(b'FORM',kind + iff_chunk(b'COMM',common) + iff_chunk(b'SSND',sound)))

total = accepted = 0
cases = sorted(cases)
for start in range(0,len(cases),1024):
    batch = [(mode, policy, data) for mode,data in cases[start:start+1024] for policy in range(3)]
    swift = ''.join(f'{mode} {policy} {base64.b64encode(data).decode()}\n' for mode,policy,data in batch)
    rust = ''.join(f'{mode} {policy} {data.hex()}\n' for mode,policy,data in batch)
    ref = subprocess.run([swift_program], input=swift, text=True, capture_output=True, check=True, env=env).stdout.splitlines()
    new = subprocess.run([rust_program], input=rust, text=True, capture_output=True, check=True).stdout.splitlines()
    assert len(batch) == len(ref) == len(new)
    for case, old, actual in zip(batch,ref,new):
        expected = old if old.startswith('!') else base64.b64decode(old).hex()
        if actual != expected:
            raise SystemExit((case, expected, actual))
        accepted += int(not old.startswith('!'))
    total += len(batch)
print(f'{len(cases)} inputs, {total} comparisons, {accepted} accepted, {total-accepted} refused, zero differences')
