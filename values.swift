import Foundation
setvbuf(stdout, nil, _IOLBF, 0)
struct Small { var a: Int }
struct Link: Hashable { var url: String }
enum Kind { case one, two }
class Plain { var a = 0; init(_ a: Int) { self.a = a } }
class Bare: NSObject { var a: Int; init(_ a: Int) { self.a = a } }
class Marked: NSObject {
    let foundationTypeBits: UInt = 1 << 8
    var a: Int
    init(_ a: Int) { self.a = a }
    override func isEqual(_ object: Any?) -> Bool { (object as? Marked)?.a == a }
    override var hash: Int { a }
}
let key = NSAttributedString.Key("k")
let kinds: [(String, (Int) -> Any)] = [
    ("NSNumber", { NSNumber(value: $0) }), ("Int", { $0 }), ("Double", { Double($0) }), ("CGFloat", { CGFloat($0) }), ("String", { "\($0)" }), ("NSString", { NSString(string: "\($0)") }),
    ("array of a struct", { NSArray(object: Link(url: "https://example.com/\($0)")) }), ("marked NSObject", { Marked($0) }),
    ("bare NSObject", { Bare($0) }), ("plain class", { Plain($0) }), ("struct", { Small(a: $0) }), ("struct with String", { Link(url: "https://example.com/\($0)") }), ("enum", { $0 % 2 == 0 ? Kind.one : .two })
]
func run(_ make: (Int) -> Any) {
    var wrong = 0
    for step in 0..<20_000 {
        let text = NSMutableAttributedString(string: "aabbcc")
        for start in 0..<3 { text.addAttribute(key, value: make(step + start), range: NSRange(location: start * 2, length: 2)) }
        text.replaceCharacters(in: NSRange(location: 2, length: 2), with: NSAttributedString(string: "dd", attributes: [key: make(step + 5)]))
        text.deleteCharacters(in: NSRange(location: 2, length: 2))
        var runs = 0
        text.enumerateAttributes(in: NSRange(location: 0, length: text.length), options: []) { fields, _, _ in runs += fields.count }
        if runs != 2 { wrong += 1 }
    }
    print("ok, wrong number of runs \(wrong) of 20000")
}
if CommandLine.arguments.count > 1, let index = Int(CommandLine.arguments[1]) { run(kinds[index].1) } else {
    for (index, kind) in kinds.enumerated() {
        let child = Process(), out = Pipe()
        child.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        child.arguments = ["\(index)"]
        child.standardOutput = out
        child.standardError = FileHandle.nullDevice
        try child.run()
        let text = String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self).trimmingCharacters(in: .whitespacesAndNewlines)
        child.waitUntilExit()
        print("\(kind.0): \(child.terminationStatus == 0 ? text : "CRASH \(child.terminationReason == .uncaughtSignal ? "signal" : "exit") \(child.terminationStatus)")")
    }
}
