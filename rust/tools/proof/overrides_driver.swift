import Foundation

// Driver of rust/tools/proof/overrides.py: runs the cases in ops.json through the real Swift files
// and prints one line per case. rust/tools/examples/overrides.rs prints the same lines.

enum Clock { static var now = 1_700_000_000.0 }

func hexs(_ text: String) -> String { hexd(Data(text.utf8)) }
func hexd(_ data: Data) -> String { data.map { String(format: "%02x", $0) }.joined() }
func unhex(_ text: String) -> Data {
    var out = Data()
    var index = text.startIndex
    while index < text.endIndex {
        let next = text.index(index, offsetBy: 2)
        out.append(UInt8(text[index ..< next], radix: 16)!)
        index = next
    }
    return out
}
/// Hex of the bytes, or their SHA-256 when there are many.
func big(_ data: Data) -> String { data.count > 100_000 ? "sha:" + LoomOverrideRecord.sha256(data) : hexd(data) }
func bits(_ date: Date) -> String { String(date.timeIntervalSince1970.bitPattern, radix: 16) }
func opt(_ text: String?) -> String { text.map(hexs) ?? "nil" }

/// A string given as text or as {"rep": [unit, count]}.
func str(_ value: Any?) -> String {
    if let text = value as? String { return text }
    if let spec = value as? [String: Any], let rep = spec["rep"] as? [Any] { return String(repeating: rep[0] as! String, count: rep[1] as! Int) }
    return ""
}

func baseOf(_ value: Any?) -> LoomOverrideBase? { LoomOverrideBase(json: value) }
func dumpBase(_ base: LoomOverrideBase?) -> String {
    guard let base else { return "-" }
    return [hexs(base.flavour), hexs(base.build), "\(base.revision)", hexs(base.abi), hexs(base.screen)].joined(separator: ",")
}

func dumpRecord(_ record: LoomOverrideRecord?) -> String {
    guard let r = record else { return "nil" }
    let redo = r.redoRequested.map(bits) ?? "-"
    return [r.id, r.state.rawValue, dumpBase(r.base), hexs(r.baseSource), hexs(r.source), hexs(r.request), hexs(r.diff), bits(r.created), bits(r.updated), hexs(r.reason), redo, "\(r.attempts)"].joined(separator: "|")
}

func dumpHistory(_ h: LoomOverrideHistory?) -> String {
    guard let h else { return "nil" }
    let versions = h.versions.map { v in
        [ "\(v.version)", hexs(v.request), bits(v.date), hexs(v.summary), hexs(v.source), dumpBase(v.base), hexs(v.baseSource), hexs(v.diff)].joined(separator: ",")
    }
    return "\(h.id)|\(h.current)|\(bits(h.created))|[\(versions.joined(separator: ";"))]"
}

func jsonHex(_ object: Any) -> String {
    hexd((try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys])) ?? Data("fail".utf8))
}

func fail(_ error: Error) -> String {
    if let error = error as? LoomOverrideError { return "error \(hexs(error.description))" }
    return "error io"
}

func makeBase(_ spec: Any?) -> LoomOverrideBase? {
    guard let o = spec as? [String: Any] else { return nil }
    return LoomOverrideBase(flavour: o["flavour"] as! String, build: o["build"] as! String, revision: Int64(o["revision"] as! Int), abi: o["abi"] as! String, screen: o["screen"] as! String)
}

func makeRecord(_ o: [String: Any]) -> LoomOverrideRecord {
    var record = LoomOverrideRecord(id: o["id"] as! String, base: makeBase(o["base"]), baseSource: str(o["baseSource"]), source: str(o["source"]), request: str(o["request"]), diff: str(o["diff"]),
                                    created: Date(timeIntervalSince1970: o["created"] as! Double), updated: Date(timeIntervalSince1970: o["updated"] as! Double),
                                    state: LoomOverrideRecord.State(rawValue: o["state"] as! String)!, reason: str(o["reason"]),
                                    redoRequested: (o["redo"] as? Double).map { Date(timeIntervalSince1970: $0) }, attempts: o["attempts"] as? Int ?? 0)
    record.attempts = o["attempts"] as? Int ?? 0
    return record
}

func makeHistory(_ o: [String: Any]) -> LoomOverrideHistory {
    var history = LoomOverrideHistory(id: o["id"] as! String, current: o["current"] as! Int, created: Date(timeIntervalSince1970: o["created"] as! Double))
    for entry in o["versions"] as! [[String: Any]] {
        history.versions.append(LoomOverrideHistory.Version(version: entry["version"] as! Int, request: str(entry["request"]), date: Date(timeIntervalSince1970: entry["date"] as! Double), summary: str(entry["summary"]),
                                                            source: str(entry["source"]), base: makeBase(entry["base"]), baseSource: str(entry["baseSource"]), diff: str(entry["diff"])))
    }
    return history
}

func screenValid(_ policy: String) -> (String) -> Bool {
    switch policy {
    case "all": return { _ in true }
    case "none": return { _ in false }
    default: return { $0 == policy }
    }
}

func session(_ spec: [String: Any], _ directory: URL) -> String {
    Clock.now = 1_700_000_000.0
    let key = (spec["key"] as? String).map(unhex)
    let signer = LoomOverrideSigner { key }
    var resolver = LoomScreenResolver(directory: directory, signer: key == nil ? nil : signer, requireSignatures: spec["require"] as? Bool ?? true)
    var build = spec["build"] as! String
    var abi = spec["abi"] as! String
    var screen = ""
    func refresh() {
        LoomScreenResolver.versioning = spec["versioning"] as? Bool == false ? nil : LoomOverrideVersioning(flavour: "beta", build: build, abi: abi, revision: { 3 }, screen: { _ in screen })
    }
    refresh()
    var current = spec["base"] as! String
    var store = LoomOverrideHistoryStore(resolver: resolver)
    store.now = { Date(timeIntervalSince1970: Clock.now) }
    var lines: [String] = []
    let id = "s"
    func state() -> String {
        let shown = store.shownSource(id: id)
        var problem = "-"
        if let url = resolver.overrideURL(id: id), let data = try? Data(contentsOf: url) { problem = opt(resolver.versionProblem(id: id, data: data)) }
        return "shown=\(opt(shown)) record=\(dumpRecord(resolver.record(id: id))) problem=\(problem) active=\(opt(resolver.activeOverrideSource(id: id)))"
    }
    for step in spec["steps"] as! [[String: Any]] {
        var line: String
        switch step["k"] as! String {
        case "edit":
            Clock.now += 1
            let old = store.shownSource(id: id) ?? current
            let new = old.replacingOccurrences(of: step["from"] as! String, with: step["to"] as! String)
            let request = step["request"] as! String
            let prior = store.prepare(id: id)
            do {
                try resolver.writeOverride(id: id, source: new, request: request, baseSource: current)
                let h = try store.installed(prior, source: new, request: request, summary: LoomOverrideHistory.summary(from: old, to: new), baseSource: current)
                line = "ok \(dumpHistory(h))"
            } catch { line = fail(error) }
        case "move":
            let n = step["n"] as? Int ?? 1
            let move: LoomOverrideHistory.Move = step["m"] as! String == "undo" ? .undo(n) : step["m"] as! String == "redo" ? .redo(n) : .goto(n)
            let reject = step["reject"] as? Bool ?? false
            do {
                let target = try store.history(id: id).target(move)
                let h = try store.restore(id: id, to: target, baseSource: current, validate: { _ in reject ? "no" : nil })
                line = "ok \(dumpHistory(h))"
            } catch { line = fail(error) }
        case "build":
            build = step["build"] as! String
            abi = step["abi"] as? String ?? abi
            screen = step["screen"] as? String ?? screen
            current = step["base"] as? String ?? current
            refresh()
            line = "build"
        case "reapply":
            do {
                let history = try store.history(id: id)
                guard let version = history.version(history.current) else { throw LoomOverrideError("no current version") }
                let merged = try store.rebased(version, id: id, baseSource: current)
                try resolver.writeOverride(id: id, source: merged, baseSource: current, state: .reapplied)
                line = "ok \(hexs(merged))"
            } catch { line = fail(error) }
        case "components":
            Clock.now += 1
            let source = step["source"] as! String
            let prior = store.prepare(id: "components")
            do {
                try resolver.writeComponents(source)
                line = "ok \(dumpHistory(try store.installed(prior, source: source, request: step["request"] as! String, summary: "x", baseSource: nil)))"
            } catch { line = fail(error) }
        case "tamper":
            if let url = store.url(id: step["id"] as? String ?? id), let data = try? Data(contentsOf: url) { try? (data + Data([32])).write(to: url) }
            line = "tamper"
        case "dropsig":
            if let url = store.url(id: step["id"] as? String ?? id) { try? FileManager.default.removeItem(at: LoomScreenResolver.signatureURL(url)) }
            line = "dropsig"
        case "clock":
            Clock.now = step["t"] as! Double
            line = "clock"
        case "load":
            do { line = "ok \(dumpHistory(try store.load(id: step["id"] as? String ?? id)))" } catch { line = fail(error) }
        case "remove":
            do { try store.removeShown(id: step["id"] as? String ?? id); line = "ok" } catch { line = fail(error) }
        default:
            line = "unknown"
        }
        lines.append("\(line) \(state())")
    }
    return lines.joined(separator: "\n")
}

let arguments = CommandLine.arguments
let ops = try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: arguments[1]))) as! [[String: Any]]
let outRoot = URL(fileURLWithPath: arguments[2], isDirectory: true)
for (index, op) in ops.enumerated() {
    var line = ""
    switch op["op"] as! String {
    case "diff":
        let old = str(op["old"]), new = str(op["new"])
        let diff = LoomTextMerge.unifiedDiff(from: old, to: new, name: "x.loom", context: op["ctx"] as? Int ?? 3)
        let changes = LoomTextMerge.changes(from: old, to: new).map { $0.map { "\($0.oldStart),\($0.oldEnd),\($0.newStart),\($0.newEnd)" }.joined(separator: ";") }
        line = "diff=\(opt(diff)) rev=\(opt(diff.flatMap { LoomTextMerge.reverse($0, appliedTo: new) })) changes=\(changes ?? "nil") summary=\(hexs(LoomOverrideHistory.summary(from: old, to: new)))"
    case "merge":
        switch LoomTextMerge.merge(base: str(op["base"]), ours: str(op["ours"]), theirs: str(op["theirs"])) {
        case let .merged(text): line = "merged \(hexs(text))"
        case let .conflict(count): line = "conflict \(count)"
        case .tooDifferent: line = "tooDifferent"
        }
    case "reverse":
        line = opt(LoomTextMerge.reverse(str(op["diff"]), appliedTo: str(op["text"])))
    case "sign":
        let key = (op["key"] as? String).map(unhex)
        let signer = LoomOverrideSigner { key }
        let data = unhex(op["data"] as! String)
        let name = op["name"] as! String
        let signature = signer.signature(fileName: name, data: data)
        let sidecar = op["sidecar"] as? String
        let given = sidecar.map(unhex)
        line = "sig=\(signature.map(hexd) ?? "nil") enc=\(signature.map { hexd(LoomOverrideSigner.encode($0)) } ?? "nil") self=\(signature.map { "\(signer.verify(fileName: name, data: data, sidecar: LoomOverrideSigner.encode($0)))" } ?? "-") decode=\(given.flatMap { LoomOverrideSigner.decode($0).map(hexd) } ?? "nil") verify=\(given.map { "\(signer.verify(fileName: name, data: data, sidecar: $0))" } ?? "-")"
    case "text":
        let text = str(op["text"]), next = str(op["next"])
        line = "bounded=\(hexs(LoomOverrideRecord.bounded(text, op["limit"] as! Int))) join=\(hexs(LoomOverrideRecord.joinRequests(text, next))) sha=\(LoomOverrideRecord.sha256(text))"
    case "base":
        let base = baseOf(op["json"])
        line = "\(dumpBase(base)) summary=\(opt(base?.summary)) json=\(base.map { jsonHex($0.json) } ?? "-")"
    case "date":
        line = LoomOverrideHistory.reportDate(Date(timeIntervalSince1970: op["t"] as! Double))
    case "record":
        let record = makeRecord(op["record"] as! [String: Any])
        do {
            let data = try record.encoded()
            let back = try? LoomOverrideRecord(data: data, isValidScreenID: { _ in true })
            line = "enc=\(big(data)) back=\(dumpRecord(back)) report=\(jsonHex(record.report))"
        } catch { line = fail(error) }
    case "record_decode":
        let data = unhex(op["data"] as! String)
        do { line = "ok \(dumpRecord(try LoomOverrideRecord(data: data, isValidScreenID: screenValid(op["valid"] as! String))))" } catch { line = fail(error) }
    case "history":
        let history = makeHistory(op["history"] as! [String: Any])
        var moves: [String] = []
        for number in op["goto"] as? [Int] ?? [] { moves.append((try? "\(history.target(.goto(number)))") ?? "err") }
        for steps in op["steps"] as? [Int] ?? [] {
            moves.append((try? "u\(history.target(.undo(steps)))") ?? "u-err")
            moves.append((try? "r\(history.target(.redo(steps)))") ?? "r-err")
        }
        var appended = history
        for entry in op["append"] as? [[String: Any]] ?? [] {
            appended.append(request: str(entry["request"]), summary: str(entry["summary"]), source: str(entry["source"]), date: Date(timeIntervalSince1970: entry["date"] as! Double), base: makeBase(entry["base"]), baseSource: "", diff: "")
            if let back = entry["back"] as? Int { appended.current = back }
        }
        do {
            let data = try history.encoded()
            let back = try? LoomOverrideHistory(data: data, isValidScreenID: { _ in true })
            line = "enc=\(big(data)) back=\(dumpHistory(back)) report=\(jsonHex(history.report)) cursor=\(jsonHex(history.cursor)) moves=\(moves.joined(separator: ",")) appended=\(dumpHistory(appended)) requests=\(hexs(history.requests(upTo: op["upTo"] as? Int ?? 99)))"
        } catch { line = "\(fail(error)) moves=\(moves.joined(separator: ",")) appended=\(dumpHistory(appended))" }
    case "history_decode":
        let data = unhex(op["data"] as! String)
        do { line = "ok \(dumpHistory(try LoomOverrideHistory(data: data, isValidScreenID: screenValid(op["valid"] as! String))))" } catch { line = fail(error) }
    case "rules":
        line = (op["names"] as! [String]).map { LoomOverrideFileRules.screenId(ofFile: $0) ?? "nil" }.map(hexs).joined(separator: ",")
        line += " valid=" + (op["names"] as! [String]).map { LoomScreenResolver.isValidScreenId($0) ? "1" : "0" }.joined()
    case "session":
        let directory = outRoot.appendingPathComponent("\(index)", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        line = "\n" + session(op, directory)
    default:
        line = "unknown"
    }
    print("\(index) \(op["op"] as! String) \(line)")
}
