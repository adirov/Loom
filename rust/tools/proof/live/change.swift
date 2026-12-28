import Foundation

// One line of the script is one LoomLiveChange question; the answer is one line. Everything is hex of UTF-8.
setvbuf(stdout, nil, _IOFBF, 1 << 16)

func text(_ hex: String) -> String {
    var bytes = [UInt8]()
    var index = hex.index(after: hex.startIndex)
    while index < hex.endIndex {
        let next = hex.index(index, offsetBy: 2)
        bytes.append(UInt8(hex[index ..< next], radix: 16)!)
        index = next
    }
    return String(decoding: bytes, as: UTF8.self)
}

func optional(_ field: String) -> String? { field == "~" ? nil : text(field) }
func list(_ field: String) -> [String] { field == "-" ? [] : field.split(separator: ",").map { text(String($0)) } }
func hex(_ value: String) -> String { value.utf8.map { String(format: "%02x", $0) }.joined() }
func hexed(_ values: [String]) -> String { values.isEmpty ? "-" : values.map(hex).joined(separator: ",") }
func order(_ a: String, _ b: String) -> Bool { a.utf8.lexicographicallyPrecedes(b.utf8) }
func bit(_ value: Bool) -> String { value ? "1" : "0" }

while let line = readLine() {
    let fields = line.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
    let rules = LoomLiveRules(themePath: optional(fields[1]), preludePath: optional(fields[2]), librariesPath: optional(fields[3]), preludeFamiliesDirectory: optional(fields[4]))
    let rescan = fields[0] == "1"
    let changes = list(fields[5])
    let indexed = Set(list(fields[6]))
    let locations = Dictionary(list(fields[7]).map { entry -> (String, String) in
        let pair = entry.split(separator: "\t", maxSplits: 1, omittingEmptySubsequences: false)
        return (String(pair[0]), String(pair[1]))
    }, uniquingKeysWith: { $1 })
    let source = text(fields[8])
    let known = Set(list(fields[9]))
    let dependents = Set(list(fields[10]))
    let librariesChanged = fields[11] == "1"
    let change = LoomLiveChange(Set(changes), rescan: rescan, rules: rules)
    let ids = change.sourceIDs { locations[$0].map { URL(fileURLWithPath: $0) } }
    let next = change.recompiles(known: known, sourceIDs: ids, dependents: dependents, librariesChanged: librariesChanged)
    var out = [bit(change.reloadsPrelude) + bit(change.reloadsLibraries) + bit(change.reloadsAppearance) + bit(change.reloadsMocks)]
    out.append(hexed(change.sources.sorted(by: order)))
    out.append(bit(change.needsIndex(indexed)))
    out.append(hexed(ids.sorted(by: order)))
    out.append(bit(change.touchesImports(of: URL(fileURLWithPath: source))))
    out.append(hexed(next.ids.sorted(by: order)))
    out.append(hexed(next.retryingFailures.sorted(by: order)))
    out.append(changes.sorted(by: order).map { bit(rules.isWatched($0)) + bit(rules.isPreludeFamily($0)) }.joined(separator: ","))
    out.append(changes.sorted(by: order).map { path in bit(LoomLiveRules.isStrings(path)) + bit(LoomLiveRules.isMock(path)) + bit(LoomLiveRules.isScreenSource(path)) + bit(LoomLiveRules.containsBuildDirectory(path)) }.joined(separator: ","))
    print(out.joined(separator: " "))
}
