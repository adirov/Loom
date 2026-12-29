import argparse
import os
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser()
parser.add_argument("out", type=Path)
parser.add_argument("--swift-tree", type=Path, default=Path(__file__).resolve().parents[2])
parser.add_argument("--target")
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(exist_ok=True, parents=True)
revision = "d190a4e6e413d63fc66375c9331dc7fefa5fc6b2"
modules = [
    ("LoomWireBytes", ["ByteWords.swift", "LoomInflater.swift", "WireBytes.swift"]),
    ("LoomGame", ["Sprites.swift", "PixelArt.swift"]),
]
old = out / revision
old.mkdir(exist_ok=True)
src = old / "Sources"
reader = src / "LoomAsepriteImport"
archive = subprocess.run([
    "git", "-C", args.swift_tree.resolve(), "archive", revision,
    "Sources/LoomAsepriteImport", "Sources/LoomFuzz/Fuzz.swift", "Sources/LoomFuzz/FuzzAseprite.swift",
    *(f"Sources/{module}/{name}" for module, names in modules for name in names),
], check=True, capture_output=True).stdout
subprocess.run(["tar", "-x", "-C", old], input=archive, check=True)
fuzz = (src / "LoomFuzz/Fuzz.swift").read_text()
ase = (src / "LoomFuzz/FuzzAseprite.swift").read_text()
rng = fuzz[fuzz.index("public struct LoomFuzzRng"):fuzz.index("public enum LoomFuzz")]
mutate = fuzz[fuzz.index("    static func mutate(_"):fuzz.index("    static let tokens =")]
seeds = ase[ase.index("    static let asepriteCorpus"):ase.index("    static func executeAseprite")]
driver = "import Foundation\n" + rng + "enum LoomFuzz {\n" + mutate + seeds + "}\n" + r"""
var result = Data()
func word(_ value: Int) {
    var v = UInt32(truncatingIfNeeded: value)
    for _ in 0..<4 { result.append(UInt8(truncatingIfNeeded:v)); v >>= 8 }
}
func text(_ value: String) {
    word(value.utf8.count)
    result.append(contentsOf: value.utf8)
}
func values(_ entries: Int...) { for v in entries { word(v) } }
func run(_ bytes: [UInt8]) throws {
    let d = try LoomAseprite.parse(bytes)
    values(d.width,d.height,d.depth,d.transparentIndex ?? -1,d.compositesGroups ? 1 : 0,d.layers.count)
    for l in d.layers {
        text(l.name)
        values(l.kind.rawValue,l.visible ? 1 : 0,l.opacity,l.blendMode,l.childLevel,l.isBackground ? 1 : 0)
    }
    word(d.frames.count)
    for f in d.frames {
        values(f.duration,f.cels.count)
        for c in f.cels {
            values(c.layer,c.x,c.y,c.opacity,c.zIndex,c.width,c.height)
            switch c.kind {
            case .raw: word(0)
            case .compressed: word(2)
            case let .linked(i): values(1,i)
            }
            word(c.pixels.count)
            result.append(contentsOf:c.pixels)
        }
    }
    word(d.tags.count)
    for t in d.tags { text(t.name); values(t.from,t.to,t.direction.rawValue,t.repeatCount) }
    word(d.slices.count)
    for s in d.slices {
        text(s.name)
        values(s.frame,Int(s.x),Int(s.y),Int(s.width),Int(s.height))
        if let p = s.ninePatch { values(1,Int(p.x),Int(p.y),Int(p.width),Int(p.height)) } else { word(0) }
        if let p = s.pivot { values(1,Int(p.x),Int(p.y)) } else { word(0) }
    }
    word(d.palette.count)
    for c in d.palette { word(Int(c)) }
    do {
        let frames = try d.compositedFrames()
        word(1)
        for f in frames { result.append(contentsOf:f.pixels) }
    } catch { word(0); text(String(describing:error)) }
    do {
        let b = try d.makeSpriteSheet(named:"fuzz")
        let s = b.sheet
        values(1,b.art.width,b.art.height,s.frameWidth,s.frameHeight,s.columns,s.margin,s.spacing,b.art.palette.count)
        for c in b.art.palette { word(Int(c)) }
        result.append(contentsOf:b.art.indices)
        word(s.clips.count)
        for clip in s.clips {
            text(clip.name)
            values(Int(clip.fps.bitPattern),clip.loop ? 1 : 0,clip.frames.count)
            for index in clip.frames { word(Int(index)) }
            word(clip.holds.count)
            for hold in clip.holds { word(Int(truncatingIfNeeded:hold.bitPattern)); word(Int(hold.bitPattern >> 32)) }
        }
    } catch { word(0); text(String(describing:error)) }
}
let args = CommandLine.arguments
if args.count == 4 {
    for i in Int(args[2])!..<(Int(args[2])!+Int(args[3])!) {
        var rng = LoomFuzzRng(seed:UInt64(args[1])!,iteration:i)
        print(LoomFuzz.asepriteInput(&rng, iteration:i).base64EncodedString())
    }
} else {
    while let line = readLine() {
        result.removeAll(keepingCapacity:true)
        do { try run(Array(Data(base64Encoded:line)!)) }
        catch { result.removeAll(); text(String(describing:error)) }
        print(result.base64EncodedString())
    }
}
"""
(out / "main.swift").write_text(driver)
swift = [os.environ.get("SWIFTC","swiftc"),"-O","-j","6","-package-name","Loom","-I",out,"-module-cache-path",out/"modules"]
if args.target:
    swift.extend(["-target",args.target])
objects = []
for module, files in modules:
    obj = out / (module + (".obj" if os.name == "nt" else ".o"))
    subprocess.run([*swift,"-parse-as-library","-whole-module-optimization","-emit-object","-emit-module","-module-name",module,
                    "-emit-module-path",out/(module+".swiftmodule"),*[src/module/f for f in files],"-o",obj],check=True,cwd=out)
    objects.append(obj)
subprocess.run([*swift,*sorted(reader.glob("*.swift")),out/"main.swift",*objects,
                "-o",out/("swift-reference.exe" if os.name=="nt" else "swift-reference")],check=True,cwd=out)
