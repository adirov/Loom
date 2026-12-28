import Foundation
import LoomCore
import LoomTools
import LoomUI

// Runs one script of file events through the real LoomLiveRegistry and prints what the host can see after each step.
// Usage: livedump <script> <empty root directory>

setvbuf(stdout, nil, _IOFBF, 1 << 16)
let arguments = CommandLine.arguments
let lines = try String(contentsOfFile: arguments[1], encoding: .utf8).split(separator: "\n", omittingEmptySubsequences: true).map(String.init)
let base = URL(fileURLWithPath: arguments[2])
let fileManager = FileManager.default
try fileManager.createDirectory(at: base.appendingPathComponent("packages/App/Sources/App"), withIntermediateDirectories: true)
LoomCompilation.useInProcessCompiler()

func unhex(_ text: String) -> Data {
    var bytes = [UInt8]()
    var index = text.startIndex
    guard text != "-" else { return Data() }
    while index < text.endIndex {
        let next = text.index(index, offsetBy: 2)
        bytes.append(UInt8(text[index ..< next], radix: 16)!)
        index = next
    }
    return Data(bytes)
}

func file(_ relative: String) -> URL { base.appendingPathComponent(relative) }

let languages = ["en", "ru"]
let screens = ["home", "chat", "list", "a.b"]
var log: [String] = []
var counts: [String: Int] = [:]
var subscriptions: [String: LoomLiveRevisions.Subscription] = [:]

let libraries = LoomLibraries.standard
let tooling = LoomHostTooling(sourceDirectories: ["packages"], localizationDirectory: "Localizations", themeOverridePath: "theme.json")
let registry = LoomLiveRegistry(
    root: base, prelude: "", preludePath: "Resources/prelude.loom", preludeFamiliesPath: "Resources/families", libraries: libraries,
    readPrelude: { try? String(contentsOf: file("Resources/prelude.loom"), encoding: .utf8) },
    librariesPath: "libraries.json",
    readLibraries: {
        guard let text = try? String(contentsOf: file("libraries.json"), encoding: .utf8) else { return nil }
        return text == "standard" ? libraries : LoomLibraries([LoomLibrary(name: text, summary: "", functions: [])])
    },
    readStrings: {
        var strings: [String: [String: String]] = [:]
        for language in languages {
            guard let text = try? String(contentsOf: file("Localizations/\(language).lproj/Localizable.strings"), encoding: .utf8) else { continue }
            var table: [String: String] = [:]
            for line in text.split(separator: "\n") {
                let pair = line.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
                if pair.count == 2 { table[String(pair[0])] = String(pair[1]) }
            }
            strings[language] = table
        }
        return strings
    },
    tooling: tooling, debounce: 0.3, longestDelay: 1)

func settle(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
settle(1.0)

func relative(_ url: URL?) -> String {
    guard let url else { return "-" }
    let prefix = registry.root.path + "/"
    return url.path.hasPrefix(prefix) ? String(url.path.dropFirst(prefix.count)) : url.path
}

func hex(_ text: String) -> String { text.isEmpty ? "-" : text.utf8.map { String(format: "%02x", $0) }.joined() }

func dump(_ step: Int, _ command: String) {
    print("step \(step) \(command)")
    print(" order \(log.isEmpty ? "-" : log.joined(separator: " "))")
    log = []
    print(" notes \(counts.keys.sorted().map { "\($0)=\(counts[$0]!)" }.joined(separator: " "))")
    print(" compiles \(screens.map { "\($0)=\(registry.compilations(of: $0))" }.joined(separator: " "))")
    print(" snaps \(screens.map { id in registry.revisions.snapshot(for: id).map { "\(id):\($0.revision):\($0.hasDocument)" } ?? "\(id):-" }.joined(separator: " "))")
    print(" prelude \(hex(registry.prelude))")
    print(" libraries \(registry.declarationsChanged)")
    print(" paths \(screens.map { "\($0)=\(relative(registry.sourceURL(for: $0)))" }.joined(separator: " "))")
    print(" mocks \(screens.map { "\($0)=\(relative(registry.mockURL(for: $0)))" }.joined(separator: " "))")
    print(" sources \(screens.map { "\($0)=\(hex(registry.checkoutSource(for: $0) ?? ""))" }.joined(separator: " "))")
    print(" open \(registry.openScreenIDs.joined(separator: ","))")
    print(" strings \(languages.map { language in "\(language)=" + registry.localizationKeys(language: language).sorted().map { "\($0):\(registry.localized($0, language: language) ?? "-")" }.joined(separator: ",") }.joined(separator: " "))")
}

var step = 0
for line in lines {
    let words = line.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
    switch words[0] {
    case "W":
        let target = file(words[1])
        try fileManager.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
        try unhex(words[2]).write(to: target)
    case "D":
        try? fileManager.removeItem(at: file(words[1]))
    case "SUB":
        let id = words[1]
        subscriptions[id] = registry.revisions.subscribe(id: id) {
            counts[id, default: 0] += 1
            log.append(id)
        }
        settle(1.7)
    case "UNSUB":
        subscriptions[words[1]] = nil
        settle(1.7)
    case "REG":
        registry.register(id: words[1], bundledSource: file(words[2]))
        settle(1.7)
    case "E":
        registry.deliver(words.dropFirst(2).map { registry.root.path + "/" + $0 }, rescan: words[1] == "1")
        settle(1.7)
    case "DUMP":
        settle(0.1)
        step += 1
        dump(step, words.dropFirst().joined(separator: " "))
    default:
        fatalError("unknown command \(line)")
    }
}
fflush(stdout)
exit(0)
