import Foundation
import LoomCore
import LoomTools
@testable import LoomUI

// Runs the scripts of rust/tools/proof/resolver.py through the real LoomScreenResolver (ScreenResolver.swift)
// and the real Loom compiler, and prints what the host can see after each step.
// Usage: resolverdump <scripts.json> <empty root directory>

setvbuf(stdout, nil, _IOFBF, 1 << 16)
LoomCompilation.useInProcessCompiler()
let arguments = CommandLine.arguments
// A script file: `script` starts a script; every other line is `kind key=hex ...` (a hex-encoded UTF-8 value, `-` for none).
var scripts: [[[String: String]]] = []
for line in try String(contentsOfFile: arguments[1], encoding: .utf8).split(separator: "\n", omittingEmptySubsequences: true) {
    if line == "script" { scripts.append([]); continue }
    let parts = line.split(separator: " ").map(String.init)
    var step = ["k": parts[0]]
    for pair in parts.dropFirst() {
        let at = pair.firstIndex(of: "=")!
        let name = String(pair[..<at]), value = String(pair[pair.index(after: at)...])
        step[name] = value == "-" ? nil : String(decoding: unhex(value), as: UTF8.self)
    }
    scripts.append(scripts.removeLast() + [step])
}
let outRoot = URL(fileURLWithPath: arguments[2], isDirectory: true).resolvingSymlinksInPath()
let fm = FileManager.default

func hex(_ text: String) -> String { Data(text.utf8).map { String(format: "%02x", $0) }.joined() }
func opt(_ text: String?) -> String { text.map(hex) ?? "nil" }
func unhex(_ text: String) -> Data {
    var bytes = [UInt8](), index = text.startIndex
    while index < text.endIndex { let next = text.index(index, offsetBy: 2); bytes.append(UInt8(text[index ..< next], radix: 16)!); index = next }
    return Data(bytes)
}

let lab = LoomLibrary(name: "lab", summary: "Lab", functions: [
    LoomFunction("lab.pay", ["amount"], kind: .action, access: .user, sensitive: .money, summary: "Pays"),
    LoomFunction("lab.peek", [], kind: .pure, access: .user, summary: "Peeks"),
    LoomFunction("lab.secret", [], kind: .pure, access: .user, sensitive: .secrets, summary: "Secret"),
    LoomFunction("lab.root", [], kind: .action, access: .app, summary: "Root"),
    LoomFunction("lab.ask", ["what"], kind: .async, access: .user, summary: "Asks"),
    LoomFunction("lab.askpay", ["what"], kind: .async, access: .user, sensitive: .account, summary: "Asks and pays"),
])
let libraries = LoomLibraries.standard
libraries.declare(lab)

func compile(_ source: String, _ libs: LoomLibraries = libraries, trust: LoomTrust = .user) throws -> Document {
    try LoomCompilation.document(source, prelude: nil, libraries: libs, trust: trust)
}

func dump(_ origin: LoomScreenOrigin, _ root: URL) -> String {
    func rel(_ url: URL) -> String { String(url.resolvingSymlinksInPath().path.dropFirst(root.path.count)) }
    switch origin {
    case .bundled: return "bundled"
    case .skin: return "skin"
    case let .override(url): return "override \(rel(url))"
    case let .rejectedOverride(url, why): return "rejected \(rel(url)) \(hex(why))"
    case let .userPrelude(url): return "prelude \(rel(url))"
    case let .userPreludeFallback(url, why): return "fallback \(rel(url)) \(hex(why))"
    }
}

func shaOf(_ document: Document) -> String { LoomOverrideRecord.sha256(document.encoded()) }

final class Lookup: LoomPreludeLookup {
    var source: String?
    var root: URL
    var log: [String] = []
    init(root: URL) { self.root = root }
    func refuse(_ id: String) { log.append("refuse \(id)") }
    func lookup(id: String, bundled: Document, resolver: LoomScreenResolver, opening: Bool) -> (Document, LoomScreenOrigin)? {
        log.append("ask \(id) \(opening)")
        guard let source, let document = try? compile(source) else { return nil }
        return (document, .userPrelude(root))
    }
}

func tree(_ directory: URL) -> String {
    // A record carries the time it was written (the real resolver reads the clock): its fields are compared as `rec=`, its bytes are left out.
    let names = ((try? fm.contentsOfDirectory(atPath: directory.path)) ?? []).filter { !$0.hasSuffix(".record") && !$0.hasSuffix(".record.sig") }.sorted()
    return names.map { name in
        let data = (try? Data(contentsOf: directory.appendingPathComponent(name))) ?? Data()
        return "\(hex(name)):\(LoomOverrideRecord.sha256(data))"
    }.joined(separator: ",")
}

func dumpRecord(_ record: LoomOverrideRecord?) -> String {
    guard let record else { return "nil" }
    return "\(record.state.rawValue)/\(hex(record.request))/\(record.baseSource)/\(record.source)/\(record.base?.summary ?? "-")"
}

func runScript(_ script: [[String: String]], _ index: Int) -> [String] {
    let root = outRoot.appendingPathComponent("\(index)", isDirectory: true)
    let overrides = root.appendingPathComponent("overrides", isDirectory: true)
    try? fm.createDirectory(at: overrides, withIntermediateDirectories: true)
    defer { LoomScreenResolver.activeSkin = nil; LoomScreenResolver.lockedScreen = nil; LoomScreenResolver.versioning = nil; LoomScreenResolver.sources = nil }
    var config: [String: String] = [:]
    let lookup = Lookup(root: root)
    var screenVersion = "1"
    var lockedIDs: [String] = []
    func flag(_ key: String, _ fallback: Bool) -> Bool { config[key].map { $0 == "true" } ?? fallback }
    func make() -> LoomScreenResolver {
        let key = Data((0 ..< 32).map { UInt8($0) })
        let keyOn = flag("key", true)
        let signer = LoomOverrideSigner { keyOn ? key : nil }
        var resolver = LoomScreenResolver(directory: overrides, prelude: config["prelude"], signer: signer, requireSignatures: flag("require", true))
        resolver.preludeLookup = lookup
        resolver.libraries = libraries
        resolver.overrideTrust = config["trust"] == "app" ? .app : .user
        resolver.grantsAppAccess = flag("grants", false)
        if flag("versioning", false) {
            LoomScreenResolver.versioning = LoomOverrideVersioning(flavour: "beta", build: "100", abi: "abi", screen: { _ in screenVersion })
        } else {
            LoomScreenResolver.versioning = nil
        }
        LoomScreenResolver.lockedScreen = lockedIDs.isEmpty ? nil : { lockedIDs.contains($0) }
        if flag("skin", false) {
            let replacement = config["skin_replacement"].flatMap { try? compile($0) }
            let protectedIDs = (config["skin_protected"] ?? "").split(separator: ",").map(String.init)
            let skin = LoomScreenResolver.Skin(prelude: "a", protectedPrelude: flag("skin_protectedPrelude", false) ? "b" : nil, source: root.appendingPathComponent("ocean.skin"),
                                               isLocked: { _ in flag("skin_locked", false) }, isProtected: { protectedIDs.contains($0) }, replacement: { _ in replacement },
                                               failed: { _ in flag("skin_failed", false) }, official: flag("skin_official", false))
            LoomScreenResolver.activeSkin = { skin }
        } else {
            LoomScreenResolver.activeSkin = nil
        }
        return resolver
    }
    var lines: [String] = []
    for (number, step) in script.enumerated() {
        var resolver = make()
        let id = step["id"] ?? "news"
        var line: String
        switch step["k"]! {
        case "cfg":
            for (key, value) in step where key != "k" {
                switch key {
                case "screen": screenVersion = value
                case "locked": lockedIDs = value.split(separator: ",").map(String.init)
                case "lookup": lookup.source = value
                default: config[key] = value
                }
            }
            if step["lookup"] == nil && step.keys.contains("nolookup") { lookup.source = nil }
            line = "cfg"
        case "write":
            do {
                try resolver.writeOverride(id: id, source: step["source"]!, request: step["request"] ?? "", baseSource: step["base"])
                line = "ok"
            } catch { line = "err \(hex("\(error)"))" }
        case "binary":
            do { try resolver.writeOverride(id: id, binary: Data([1])); line = "ok" } catch { line = "err \(hex("\(error)"))" }
        case "raw":
            try? unhex(step["hex"]!).write(to: overrides.appendingPathComponent(step["name"]!))
            line = "raw"
        case "remove":
            try? fm.removeItem(at: overrides.appendingPathComponent(step["name"]!))
            line = "remove"
        case "removeOverride":
            do { try resolver.removeOverride(id: id); line = "ok" } catch { line = "err \(hex("\(error)"))" }
        case "resolve":
            let bundled = try! compile(step["bundled"]!)
            let (document, origin) = resolver.resolve(id: id, bundled: bundled)
            line = "\(dump(origin, root)) doc=\(shaOf(document)) outdated=\(LoomScreenResolver.isOutdated(origin)) user=\(origin.isUserChange)"
        case "validate":
            let bundled = try! compile(step["bundled"]!)
            line = opt(resolver.validate(id: id, source: step["source"]!, bundled: bundled))
        case "active":
            line = opt(resolver.activeOverrideSource(id: id))
        case "problem":
            let data = (try? Data(contentsOf: overrides.appendingPathComponent("\(id).loom"))) ?? Data()
            line = opt(resolver.versionProblem(id: id, data: data))
        case "refusal":
            let bundled = try! compile(step["bundled"]!)
            let skin = LoomScreenResolver.activeSkin?()
            line = "change=\(opt(resolver.changeRefusal(id: id, bundled: bundled))) skin=\(skin.map { opt(resolver.skinRefusal(id: id, bundled: bundled, skin: $0)) } ?? "-") locked=\(resolver.isLocked(id))"
        case "components":
            if let source = step["source"] { try? resolver.writeComponents(source) }
            line = "effective=\(opt(resolver.effectivePrelude)) problem=\(opt(resolver.componentsProblem)) user=\(opt(resolver.userComponents()?.source))"
        case "baseline":
            let file = root.appendingPathComponent(step["file"]!)
            try? fm.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            if let text = step["text"] { try? Data(text.utf8).write(to: file) }
            do { line = "ok \(hex(try resolver.baselineText(for: id, bundledURL: file)))" } catch { line = "err \(hex("\(error)"))" }
        case "violation":
            do {
                let document = try compile(step["source"]!, libraries, trust: .app)
                let libs = step["refuse"] == "true" ? libraries.refusingSensitive() : libraries
                let trust: LoomTrust = step["trust"] == "app" ? .app : step["trust"] == "user" ? .user : .untrusted
                line = opt(libs.violation(document, trust: trust))
            } catch { line = "compile \(hex("\(error)"))" }
        case "contract":
            do {
                let a = try compile(step["a"]!), b = try compile(step["b"]!)
                line = "\(LoomScreenContract(a).accepts(LoomScreenContract(b))) \(LoomScreenContract(b).accepts(LoomScreenContract(a)))"
            } catch { line = "compile \(hex("\(error)"))" }
        default:
            line = "unknown"
        }
        lines.append("\(number) \(step["k"]!) \(line) | rec=\(dumpRecord(resolver.record(id: id))) tree=\(tree(overrides)) log=\(lookup.log.joined(separator: ";"))")
    }
    return lines
}

for (index, script) in scripts.enumerated() {
    print("script \(index)")
    for line in runScript(script, index) { print(line) }
}
