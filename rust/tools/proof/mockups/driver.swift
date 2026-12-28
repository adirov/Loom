// Answers the commands of tools/proof/mockups.py on stdin, one line per answer, as the Rust example mockups_dump does.
import Foundation

setvbuf(stdout, nil, _IOLBF, 0)

func decode(_ text: String) -> String {
    if text == "-" { return "" }
    var bytes: [UInt8] = []
    var index = text.startIndex
    while index < text.endIndex {
        let next = text.index(index, offsetBy: 2)
        bytes.append(UInt8(text[index..<next], radix: 16)!)
        index = next
    }
    return String(decoding: bytes, as: UTF8.self)
}

func encode(_ text: String) -> String {
    text.isEmpty ? "-" : text.utf8.map { String(format: "%02x", $0) }.joined()
}

func stamps(_ spec: String) -> [String: Date] {
    if spec == "-" { return [:] }
    var result: [String: Date] = [:]
    for pair in spec.split(separator: ",") {
        let parts = pair.split(separator: "@")
        result[decode(String(parts[0]))] = Date(timeIntervalSince1970: Double(parts[1])!)
    }
    return result
}

func scalarOrder(_ a: String, _ b: String) -> Bool {
    a.unicodeScalars.lexicographicallyPrecedes(b.unicodeScalars)
}

while let line = readLine() {
    let parts = line.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
    switch parts[0] {
    case "N":
        print("N", LoomMockupFolder.isValidName(decode(parts[1])) ? 1 : 0)
    case "P":
        let flag: String? = parts[1] == "-" ? nil : decode(parts[1])
        var meta: LoomRecord = [:]
        if parts[2] != "-" { meta["presentation"] = StubValue(asString: decode(parts[2])) }
        let presentation = LoomMockupPresentation.resolve(flag: flag, meta: meta)
        print("P", presentation.rawValue, presentation.screenPresentation)
    case "C":
        let names = LoomMockupFolder.changedNames(from: stamps(parts[1]), to: stamps(parts[2])).sorted(by: scalarOrder)
        print("C", names.isEmpty ? "-" : names.map(encode).joined(separator: ","))
    case "L":
        let folder = LoomMockupFolder(directory: URL(fileURLWithPath: decode(parts[1])))
        for mockup in folder.list() {
            print("M", mockup.name, mockup.source.lastPathComponent, mockup.data?.lastPathComponent ?? "-")
        }
        print("L end")
    case "F":
        let folder = LoomMockupFolder(directory: URL(fileURLWithPath: decode(parts[1])))
        if let mockup = folder.mockup(named: decode(parts[2])) {
            print("F", mockup.name, mockup.source.lastPathComponent, mockup.data?.lastPathComponent ?? "-")
        } else {
            print("F -")
        }
    case "E":
        // The scalars that are valid one-character names, besides the three marks: the ranges of CharacterSet.alphanumerics.
        var start: UInt32? = nil
        for v in UInt32(0)...0x10FFFF {
            var inside = false
            if let scalar = Unicode.Scalar(v) {
                let text = String(Character(scalar))
                inside = !["-", "_", "."].contains(text) && LoomMockupFolder.isValidName(text)
            }
            if inside, start == nil {
                start = v
            } else if !inside, let s = start {
                print("R", String(s, radix: 16), String(v - 1, radix: 16))
                start = nil
            }
        }
        if let s = start { print("R", String(s, radix: 16), "10ffff") }
    default:
        fatalError("unknown command \(parts[0])")
    }
}
