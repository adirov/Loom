import Foundation

// Driver of rust/tools/proof/reconcile.py. Runs one script of steps through the real Swift reconciler, policies,
// watcher bookkeeping and module catalog, and prints what the Rust examples reconcile_dump and catalog_dump print.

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
func arg(_ text: String) -> String? { text == "-" ? nil : String(data: unhex(text), encoding: .utf8)! }
func bits(_ date: Date) -> String { String(date.timeIntervalSince1970.bitPattern, radix: 16) }

func dumpBase(_ base: LoomOverrideBase?) -> String {
    guard let base else { return "-" }
    return [hexs(base.flavour), hexs(base.build), "\(base.revision)", hexs(base.abi), hexs(base.screen)].joined(separator: ",")
}

func dumpRecord(_ r: LoomOverrideRecord) -> String {
    [r.id, r.state.rawValue, dumpBase(r.base), hexs(r.baseSource), hexs(r.source), hexs(r.request), hexs(r.diff), bits(r.created), bits(r.updated), hexs(r.reason),
     r.redoRequested.map(bits) ?? "-", "\(r.attempts)"].joined(separator: "|")
}

func dumpOutcome(_ outcome: LoomOverrideOutcome) -> String {
    switch outcome {
    case .current: return "current"
    case .reapplied: return "reapplied"
    case let .pending(reason): return "pending \(hexs(reason))"
    case let .failed(reason): return "failed \(hexs(reason))"
    case let .skipped(reason): return "skipped \(hexs(reason))"
    }
}

func fail(_ error: Error) -> String { "error \(hexs((error as? LoomOverrideError)?.description ?? "io"))" }

let arguments = CommandLine.arguments
let mode = arguments[1]
let script = try! String(contentsOfFile: arguments[2], encoding: .utf8)
let folder = URL(fileURLWithPath: arguments[3], isDirectory: true)
try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
let lines = script.split(separator: "\n", omittingEmptySubsequences: true).map(String.init)

func runReconcile() {
    var build = "100", abi = String(repeating: "a", count: 64), revision: Int64 = 0, tracked = true
    var served: [String: String] = [:]
    var bases: [String: String] = [:]
    var lockedPrefix: String?
    func refresh() {
        LoomScreenResolver.versioning = tracked
            ? LoomOverrideVersioning(flavour: "beta", build: build, abi: abi, revision: { revision }, screen: { served[$0] ?? "" }) : nil
    }
    let key = Data((0 ..< 32).map { UInt8(truncatingIfNeeded: $0 &* 5 &+ 1) })
    let signer = LoomOverrideSigner { key }
    let resolver = LoomScreenResolver(directory: folder, signer: signer, requireSignatures: true)
    let reconciler = LoomOverrideReconciler(resolver: resolver, baseSource: { bases[$0] }, bundledDocument: { id in bases[id].flatMap { try? stubCompile($0) } })
    reconciler.now = { Date(timeIntervalSince1970: Clock.now) }
    refresh()
    var revisions = LoomOverrideRevisionTracker()
    var snapshots = LoomOverrideSnapshotTracker()
    var last = revisions.current
    for (number, line) in lines.enumerated() {
        let f = line.components(separatedBy: "\t")
        Clock.now = 1_700_000_000.0 + Double(number) * 10
        print("step \(number) \(f[0])")
        switch f[0] {
        case "base":
            bases[arg(f[1])!] = arg(f[2])
        case "version":
            build = arg(f[1])!
            abi = arg(f[2])!
            revision = Int64(f[3])!
            tracked = f[4] == "1"
            refresh()
        case "served":
            served[arg(f[1])!] = arg(f[2])
        case "write":
            do {
                try resolver.writeOverride(id: arg(f[1])!, source: arg(f[2])!, request: arg(f[3])!, baseSource: arg(f[4]))
                print("wrote ok")
            } catch { print("wrote \(fail(error))") }
        case "raw":
            try! unhex(f[2]).write(to: folder.appendingPathComponent(arg(f[1])!))
        case "del":
            try? FileManager.default.removeItem(at: folder.appendingPathComponent(arg(f[1])!))
        case "lock":
            lockedPrefix = arg(f[1])
            LoomScreenResolver.lockedScreen = { id in lockedPrefix.map { id.hasPrefix($0) } ?? false }
        case "recon_all":
            let ids: Set<String>? = f[1] == "-" ? nil : Set(f[1].components(separatedBy: ","))
            for (id, outcome) in reconciler.reconcile(ids: ids).sorted(by: { $0.key < $1.key }) { print("outcome \(id) \(dumpOutcome(outcome))") }
        case "recon":
            let id = arg(f[1])!
            print("outcome \(id) \(dumpOutcome(reconciler.reconcile(id: id)))")
        case "stale":
            let ids: Set<String>? = f[1] == "-" ? nil : Set(f[1].components(separatedBy: ","))
            print("stale \(reconciler.staleIDs(ids).joined(separator: ","))")
        case "redo":
            reconciler.markRedoRequested(id: arg(f[1])!)
        case "fail":
            do { try reconciler.markFailed(id: arg(f[1])!, reason: arg(f[2])!); print("failed ok") } catch { print("failed \(fail(error))") }
        case "retry":
            do { try reconciler.retry(id: arg(f[1])!); print("retry ok") } catch { print("retry \(fail(error))") }
        case "prev":
            print("prev \(reconciler.previousSource(id: arg(f[1])!).map(hexs) ?? "nil")")
        case "snapshot":
            var next: [String: Data] = [:]
            for pair in f[1].components(separatedBy: ";") where !pair.isEmpty {
                let parts = pair.components(separatedBy: "=")
                next[String(data: unhex(parts[0]), encoding: .utf8)!] = unhex(parts[1])
            }
            let changed = snapshots.changed(next: next)
            print("changed \(changed.sorted().joined(separator: ","))")
            print("warm \(LoomOverrideSnapshotTracker.warmIDs(changed).sorted().joined(separator: ","))")
        case "reload":
            revisions.reload()
            print("latest \(revisions.isLatest(last)) \(revisions.isLatest(revisions.current))")
            last = revisions.current
        default:
            fatalError("unknown step \(f[0])")
        }
        let names = ((try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []).sorted()
        for name in names {
            let data = try? Data(contentsOf: folder.appendingPathComponent(name))
            print("file \(name) \(data.map(hexd) ?? "-")")
        }
        for record in reconciler.records() { print("record \(dumpRecord(record))") }
        print("ids \(reconciler.overrideIDs().joined(separator: ","))")
    }
}

func runCatalog() {
    let catalog = LoomSourceCatalog()
    var ids: [String] = []
    for (number, line) in lines.enumerated() {
        let f = line.components(separatedBy: "\t")
        print("step \(number) \(f[0])")
        switch f[0] {
        case "put":
            let url = folder.appendingPathComponent(String(data: unhex(f[1]), encoding: .utf8)!)
            try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try! unhex(f[2]).write(to: url)
        case "del":
            try? FileManager.default.removeItem(at: folder.appendingPathComponent(String(data: unhex(f[1]), encoding: .utf8)!))
        case "update":
            var screens: [String: URL] = [:]
            for pair in f[1].components(separatedBy: ";") where !pair.isEmpty {
                let parts = pair.components(separatedBy: "=")
                screens[parts[0]] = folder.appendingPathComponent(parts[1])
            }
            let refused = Set(f[2].components(separatedBy: ",").filter { !$0.isEmpty })
            ids = screens.keys.sorted()
            catalog.update(screens: screens) { url, _ in
                if refused.contains(url.deletingPathExtension().lastPathComponent) { throw LoomOverrideError("refused") }
            }
        case "locked":
            let prefix = f[1]
            LoomSourceCatalog.lockedScreen = prefix == "-" ? nil : { $0.hasPrefix(prefix) }
        case "text":
            let text = String(data: unhex(f[1]), encoding: .utf8)!
            print("imports \(LoomSourceCatalog.localImports(in: text).joined(separator: ","))")
            print("sensitive \(LoomSourceCatalog.isSensitive(text))")
        case "query":
            break
        default:
            fatalError("unknown step \(f[0])")
        }
        let modules = catalog.moduleIDs
        print("modules \(modules.joined(separator: ",")) \(catalog.hasModules)")
        let every = Array(Set(ids + modules)).sorted()
        for id in every {
            print("source \(id) \(catalog.source(of: id).map { hexs($0.text) } ?? "nil")")
            print("direct \(id) \(catalog.directImports(of: id).joined(separator: ","))")
            print("closure \(id) \(catalog.closure(of: id).sorted().joined(separator: ","))")
        }
        let importers = catalog.importers()
        for module in importers.keys.sorted() { print("importers \(module) \(importers[module]!.joined(separator: ","))") }
        for id in every { print("lock \(id) \(catalog.lockReason(of: id).map(hexs) ?? "nil")") }
        print("generation \(catalog.generation)")
    }
}

if mode == "reconcile" { runReconcile() } else { runCatalog() }
