import argparse
import base64
import gzip
import lzma
from itertools import islice
import os
import random
import re
import struct
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser(description="Compare Rust audio reads to the recorded Swift wire bytes and errors from e076e528c.")
parser.add_argument("out", type=Path, help="directory for build products and the Swift reference driver")
parser.add_argument("--swift-tree", type=Path, help="run the original Swift generator in an archived Loom tree at e076e528c instead of replaying its recording")
parser.add_argument("--save-inputs", type=Path, help="write the compressed corpus for cross-architecture replay")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
crate = Path(__file__).resolve().parent
env = dict(os.environ, CARGO_TARGET_DIR=str(out / "target"))
swiftc = os.environ.get("SWIFTC", "swiftc")
module = out / "LoomWireBytes.swiftmodule"
obj = out / ("wire.obj" if os.name == "nt" else "wire.o")
swift_program = out / ("swift-reference.exe" if os.name == "nt" else "swift-reference")
rust_program = out / "target" / "release" / "examples" / ("compare.exe" if os.name == "nt" else "compare")
subprocess.run(["cargo", "build", "--release", "--offline", "-j", "2", "--manifest-path", crate / "Cargo.toml", "--example", "compare"],
               env=env, check=True)

def replay():
    outputs = []
    total = accepted = 0
    with lzma.open(crate / "tests/fixtures/swift.xz", "rt", encoding="ascii") as recorded:
        while rows := list(islice(recorded, 128)):
            batch = []
            for row in rows:
                mode, encoded, *answers = row.rstrip("\n").split(" ")
                if len(answers) != 3:
                    raise RuntimeError("Incomplete Swift recording")
                data = base64.b64decode(encoded)
                for policy, answer in enumerate(answers):
                    if answer.startswith("="):
                        expected = base64.b64decode(answer[1:]).hex()
                        outputs.append(expected)
                    elif answer.startswith("!"):
                        expected = answer
                    else:
                        expected = outputs[int(answer)]
                    batch.append((mode, policy, data, expected))
            request = "".join(f"{mode} {policy} {data.hex()}\n" for mode, policy, data, _ in batch)
            result = subprocess.run([rust_program], input=request, text=True, capture_output=True, check=True)
            for (mode, policy, data, expected), actual in zip(batch, result.stdout.splitlines(), strict=True):
                if expected != actual:
                    (out / "difference.input").write_bytes(data)
                    raise SystemExit(f"Comparison {total}, {mode} policy {policy} differs. See {out / 'difference.input'}")
                total += 1
                accepted += int(not actual.startswith("!"))
    if total != 355374:
        raise RuntimeError(f"Expected 355374 recorded comparisons, found {total}")
    print(f"{total // 3} inputs, {total} comparisons, {accepted} accepted, {total-accepted} refused, zero differences")


if args.swift_tree is None:
    if args.save_inputs:
        with lzma.open(crate / "tests/fixtures/swift.xz", "rt", encoding="ascii") as recorded, gzip.open(args.save_inputs, "wt", encoding="ascii") as corpus:
            for row in recorded:
                mode, data, _ = row.split(" ", 2)
                corpus.write(f"{mode} {data}\n")
    replay()
    raise SystemExit

swift_tree = (args.swift_tree or crate.parents[1]).resolve()
sources = swift_tree / "Sources"
reference = out / "main.swift"
reference.write_text(r"""import Foundation

if CommandLine.arguments.dropFirst().first == "--flac-fixtures" {
    for depth in 4...24 {
        let values = (0..<64).map { (($0 % 11) - 5) << (depth - 4) }
        let kinds: [FLACBuilder.Kind] = [.constant, .verbatim] + (0...4).map { .fixed($0) } +
            (1...32).map { .linear([1] + Array(repeating: 0, count: $0 - 1), precision: 4, shift: 1) }
        for (index, kind) in kinds.enumerated() {
            var file = FLACBuilder(depth: depth)
            file.add([values], [.init(kind: kind, method: index % 2, parts: 1)])
            print(file.file.base64EncodedString())
        }
    }
    for stereo in 8...10 {
        var file = FLACBuilder(channels: 2)
        let first = (0..<64).map { ($0 - 20) * 8 }
        let second = (0..<64).map { (20 - $0) * 2 }
        file.add(FLACBuilder.split(first, second, stereo), Array(repeating: .init(kind: .fixed(2), wasted: 1), count: 2), stereo: stereo)
        print(file.file.base64EncodedString())
    }
} else if CommandLine.arguments.dropFirst().first == "--sound-fixtures" {
    for channelCount in 1...2 {
        for seed in [UInt64(977), UInt64(channelCount * 977), 3, 97] {
            for (perPage, shift, cut) in [(1, 0, 0), (4, 0, 0), (4, 16, 23), (12, 20, 12)] {
                let file = VorbisBuilder.file(channels: channelCount, count: 40, seed: seed, perPage: perPage, shift: shift, cut: cut)
                print("o " + Data(file).base64EncodedString())
            }
        }
        let setup = SoundBuilder.setup(channels: channelCount)
        let packets = (0..<4).map { frame in
            SoundBuilder.packet { bits in
                for channel in 0..<channelCount {
                    bits.write(0, 3)
                    bits.write(channel, 4)
                    bits.channel(gain: 192 + frame, lines: [(frame + channel) * 4: 1])
                }
            }
        }
        let files = [
            ("a", SoundBuilder.stream(packets, channels: channelCount)),
            ("c", SoundBuilder.coreAudio("aac ", cookie: SoundBuilder.descriptor(setup), packets: packets, skipped: 1024, frames: 2500, channels: channelCount)),
            ("m", SoundBuilder.movie(setup, packets: packets, chunks: [1, 1, 2])),
            ("m", SoundBuilder.movie(setup, packets: packets, edit: (1024, 50)))
        ]
        for (mode, file) in files { print(mode + " " + file.base64EncodedString()) }
    }
} else {
while let line = readLine() {
    let parts = line.split(separator: " ", omittingEmptySubsequences: false)
    let data = (Data([9, 8, 7]) + Data(base64Encoded: String(parts[2]))!).dropFirst(3)
    let limits = [LoomAudioLimits.untrusted, .plugin, .standard][Int(parts[1])!]
    do {
        let result: LoomAudioPayload
        switch parts[0] {
        case "s": result = try LoomAudioPayload.decodeFile(data, limits: limits)
        case "p": result = try LoomAudioPayload.decode(data, limits: limits)
        case "w": result = try LoomAudioPayload.decodeWave(data, limits: limits)
        case "o":
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            guard Array(data.prefix(4)) == Array("OggS".utf8) else { throw LoomAudioPayloadError.badMagic }
            result = try LoomAudioPayload.decodeFile(data, limits: limits)
        case "a":
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            guard LoomAudioContainer.sniff(data) == .aac else { throw LoomAudioPayloadError.badMagic }
            result = try LoomAudioPayload.decodeFile(data, limits: limits)
        case "m":
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            guard LoomAudioContainer.sniff(data) == .m4a else { throw LoomAudioPayloadError.badMagic }
            result = try LoomAudioPayload.decodeFile(data, limits: limits)
        case "c":
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            guard LoomAudioContainer.sniff(data) == .caf else { throw LoomAudioPayloadError.badMagic }
            result = try LoomAudioPayload.decodeFile(data, limits: limits)
        case "f":
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            let bytes = Array(data)
            guard FLACFile.starts(bytes) else { throw LoomAudioPayloadError.badMagic }
            result = try FLACFile(bytes).decode(limits: limits)
        default:
            guard data.count <= limits.maxFileBytes else { throw LoomAudioPayloadError.limitExceeded }
            result = try InterchangeFile(Array(data)).decode(limits: limits)
        }
        print(result.encoded().base64EncodedString())
    } catch { print("!\(error)") }
}
}
""")
flags = ["-O", "-j", "2", "-module-cache-path", str(out / "modules")]
subprocess.run([swiftc, *flags, "-parse-as-library", "-emit-object", "-emit-module", "-module-name", "LoomWireBytes",
                "-emit-module-path", module, sources / "LoomWireBytes" / "WireBytes.swift", "-o", obj], check=True, cwd=out)
inputs = sorted((sources / "LoomAudioPayload").glob("*.swift"))
swift_tests = swift_tree / "Tests/LoomAudioPayloadTests"
inputs.extend(swift_tests / name for name in ("FLACBuilder.swift", "SoundBuilder.swift", "VorbisBuilder.swift"))
subprocess.run([swiftc, *flags, "-I", out, *inputs, reference, obj, "-o", swift_program], check=True, cwd=out)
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

def caf_chunk(tag, body):
    return tag + struct.pack(">Q",len(body)) + body

for floating,depth in [(False,8),(False,16),(False,24),(False,32),(True,32),(True,64)]:
    for little in (False,True):
        for channels in (1,2):
            width = depth // 8
            desc = struct.pack(">d4sIIIII",8000,b"lpcm",int(floating)+2*little,width*channels,1,channels,depth)
            sample = struct.pack("<d" if little else ">d",0.25) if depth == 64 else rng.randbytes(width)
            chunks = caf_chunk(b"desc",desc) + caf_chunk(b"data",bytes(4) + sample*channels*8)
            add("c", b"caff"+struct.pack(">HH",1,0)+chunks)

sound_corpus = (sources / "LoomFuzz/FuzzSound.swift").read_text()
alac_seeds = [base64.b64decode(s) for s in re.findall(r'"""\s*(.*?)\s*"""',sound_corpus, re.S)]
caf_alac = [seed for seed in alac_seeds if seed.startswith(b"caff") and seed[28:32] == b"alac"]
if not caf_alac:
    raise RuntimeError("Expected the CAF ALAC file from the sound corpus")
for seed in caf_alac:
    add("c", seed)

movie_alac = [seed for seed in alac_seeds if seed[4:8] == b"ftyp" and b"alac" in seed]
if not movie_alac:
    raise RuntimeError("Expected the M4A ALAC file from the sound corpus")
for seed in movie_alac:
    add("m",seed)

def add_aac(mode,seed):
    cases.add((mode,seed))
    for pos in range(0,len(seed),max(1,len(seed)//64)):
        cases.add((mode,seed[:pos]))
        cases.add((mode,seed[:pos] + bytes([seed[pos] ^ 0x55]) + seed[pos+1:]))

for seed in alac_seeds:
    if seed.startswith(b"caff") and seed[28:32] == b"aac ":
        add_aac("c",seed)
    elif seed[4:8] == b"ftyp" and b"mp4a" in seed:
        add_aac("m",seed)
    elif seed[0] == 0xff and (seed[1] & 0xf6) == 0xf0:
        add_aac("a",seed)

for seed in alac_seeds:
    if seed.startswith(b"OggS"):
        add_aac("o",seed)
vorbis_samples = (swift_tests / "VorbisSamples.swift").read_text()
for value in re.findall(r'static let (?:joint|low) = decode\("""(.*?)"""\)',vorbis_samples,re.S):
    add_aac("o",base64.b64decode(value))

for seed in alac_seeds:
    add_aac("s",seed)
sound_samples = (swift_tests / "SoundSamples.swift").read_text()
for value in re.findall(r'static let \w+ = decode\("""(.*?)"""\)',sound_samples,re.S):
    add_aac("s",base64.b64decode(value))

generated = subprocess.run([swift_program, "--sound-fixtures"], text=True, capture_output=True, check=True)
for line in generated.stdout.splitlines():
    mode, encoded = line.split(" ")
    data = base64.b64decode(encoded)
    if mode == "o":
        cases.add((mode, data))
    else:
        add_aac(mode, data)

fixtures = (swift_tests / "FLACTests.swift").read_text()
encoded_flac = re.findall(r'private static let (?:stereoFile|deepFile) = decode\("""(.*?)"""\)', fixtures, re.S)
if len(encoded_flac) != 2:
    raise RuntimeError("Expected the two Swift FLAC reference fixtures")
for encoded in encoded_flac:
    data = base64.b64decode(encoded)
    add("f", data)

generated = subprocess.run([swift_program, "--flac-fixtures"], text=True, capture_output=True, check=True)
for line in generated.stdout.splitlines():
    cases.add(("f", base64.b64decode(line)))
for channels in (1, 2):
    add("p", struct.pack("<4sHBBII", b"TGA1", 1, channels, 0, 8000, 12) + struct.pack("<f", 0.25) * (12 * channels))

total = accepted = 0
cases = sorted(cases)
if args.save_inputs:
    with gzip.open(args.save_inputs, "wt", encoding="ascii") as corpus:
        for mode, data in cases:
            corpus.write(f"{mode} {base64.b64encode(data).decode()}\n")
for start in range(0,len(cases),128):
    batch = [(mode, policy, data) for mode,data in cases[start:start+128] for policy in range(3)]
    swift = ''.join(f'{mode} {policy} {base64.b64encode(data).decode()}\n' for mode,policy,data in batch)
    rust = ''.join(f'{mode} {policy} {data.hex()}\n' for mode,policy,data in batch)
    ref = subprocess.run([swift_program], input=swift, text=True, capture_output=True, check=True, env=env).stdout.splitlines()
    new = subprocess.run([rust_program], input=rust, text=True, capture_output=True, check=True).stdout.splitlines()
    if len(batch) != len(ref) or len(batch) != len(new):
        raise RuntimeError("A decoder returned an incomplete batch")
    for case, old, actual in zip(batch,ref,new):
        expected = old if old.startswith('!') else base64.b64decode(old).hex()
        if actual != expected:
            mode,policy,data = case
            (out / "difference.input").write_bytes(data)
            limit = min(len(actual),len(expected))
            diff = next((i for i in range(limit) if actual[i] != expected[i]),limit)
            raise SystemExit(f"{mode} policy {policy} differs at character {diff}: Swift {expected[diff:diff+32]!r}, Rust {actual[diff:diff+32]!r}; input in {out / 'difference.input'}")
        accepted += int(not old.startswith('!'))
    total += len(batch)
print(f'{len(cases)} inputs, {total} comparisons, {accepted} accepted, {total-accepted} refused, zero differences')
