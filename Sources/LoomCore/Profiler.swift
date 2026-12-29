import Foundation

public struct LoomSourceSite: Hashable, Codable, CustomStringConvertible {
    public var file: String?
    public var line: Int
    public var column: Int

    public init(file: String?, line: Int, column: Int) {
        self.file = file
        self.line = line
        self.column = column
    }

    public var description: String { "\(file ?? "document"):\(line):\(column)" }
}

public struct LoomSymbol: Hashable, Codable {
    public enum Kind: String, Codable {
        case function, lambda, component, expression
    }

    public var name: String
    public var kind: Kind
    public var site: LoomSourceSite?
    public var parent: Int32

    public init(name: String, kind: Kind, site: LoomSourceSite?, parent: Int32 = -1) {
        self.name = name
        self.kind = kind
        self.site = site
        self.parent = parent
    }
}

public enum LoomDocumentFunction: Hashable {
    case pure(index: Int32, arity: Int)
    case action(async: Bool)
    case higherOrder
}

public final class LoomDebugSymbols: Hashable {
    public var exprs: [Int32: LoomSymbol] = [:]
    public var documentFunctions: [String: LoomDocumentFunction] = [:]
    public var calls: [LoomSymbol] = []
    public var nodeCalls: [Int32: Int32] = [:]
    public var nodeSites: [Int32: LoomSourceSite] = [:]

    public init() {}

    public static func == (a: LoomDebugSymbols, b: LoomDebugSymbols) -> Bool { true }
    public func hash(into h: inout Hasher) {}

    public func assignRootFile(_ name: String, directories: [String] = []) {
        let prefixes = directories.map { $0.hasSuffix("/") ? $0 : $0 + "/" }
        func fill(_ site: LoomSourceSite?) -> LoomSourceSite? {
            guard var site else { return nil }
            if let file = site.file {
                guard let prefix = prefixes.first(where: { file.hasPrefix($0) }) else { return site }
                site.file = String(file.dropFirst(prefix.count))
            } else {
                site.file = name
            }
            return site
        }
        for (key, symbol) in exprs { exprs[key]?.site = fill(symbol.site) }
        for i in calls.indices { calls[i].site = fill(calls[i].site) }
        for (key, site) in nodeSites { nodeSites[key] = fill(site) }
    }

    public func componentChain(ofNode node: Int32) -> [LoomSymbol] {
        var chain: [LoomSymbol] = []
        var call = nodeCalls[node] ?? -1
        while call >= 0 && Int(call) < calls.count && chain.count < 64 {
            chain.append(calls[Int(call)])
            call = calls[Int(call)].parent
        }
        return chain
    }
}

struct LoomDebugSymbolSlot: Hashable {
    var symbols: LoomDebugSymbols?
    var pageID: String?

    static func == (a: LoomDebugSymbolSlot, b: LoomDebugSymbolSlot) -> Bool { true }
    func hash(into h: inout Hasher) {}
}

public struct LoomTraceFrame: Codable, Hashable, CustomStringConvertible {
    public var name: String
    public var kind: LoomSymbol.Kind
    public var site: LoomSourceSite?
    public var arguments: [String] = []

    public var description: String {
        var line = "at \(name)"
        if let site { line += " (\(site))" }
        if !arguments.isEmpty { line += " with " + arguments.joined(separator: ", ") }
        return line
    }
}

public struct LoomRuntimeFault: Codable, Hashable, CustomStringConvertible {
    public var message: String
    public var frames: [LoomTraceFrame]

    public var description: String {
        var lines = [message]
        var i = 0
        while i < frames.count {
            var end = i + 1
            while end < frames.count && frames[end].name == frames[i].name && frames[end].site == frames[i].site { end += 1 }
            let shown = end - i > 4 ? 2 : end - i
            for frame in frames[i..<(i + shown)] { lines.append("    " + frame.description) }
            if end - i > shown { lines.append("    … \(end - i - shown) more calls of \(frames[i].name)") }
            i = end
        }
        return lines.joined(separator: "\n")
    }
}

public final class LoomEvaluationProbe {
    public enum Fault: String {
        case instructionLimit = "expression instruction limit"
        case stackLimit = "expression stack limit"
    }

    struct Count {
        var calls = 0, evaluations = 0
        var own: UInt64 = 0, total: UInt64 = 0
    }

    private(set) var counts: [Int: Count] = [:]
    public private(set) var evaluationCount = 0
    private(set) var evaluationNanos: UInt64 = 0

    func evaluate(_ page: LoomRustSession, _ expr: Int32, _ locals: [Value]) -> Value {
        let start = LoomTraceClock.uptimeNanoseconds()
        guard var reply = page.request([.string("evalProfile"), .int(Int(expr)), .list(locals)]),
              let result = reply.value() else { return .null }
        if reply.isAtEnd {
            let elapsed = LoomTraceClock.uptimeNanoseconds() &- start
            add(Int(expr), calls: 1, evaluations: 1, own: elapsed, total: elapsed)
            evaluationNanos &+= elapsed
        } else { read(&reply) }
        return result
    }

    func read(_ reply: inout LoomRustReader) {
        if let nanos = reply.integer(8) {
            evaluationNanos &+= nanos
            while let index = reply.count(), let calls = reply.count(), let evaluations = reply.count(),
                  let own = reply.integer(8), let total = reply.integer(8) {
                add(index, calls: calls, evaluations: evaluations, own: own, total: total)
            }
        }
    }

    private func add(_ index: Int, calls: Int, evaluations: Int, own: UInt64, total: UInt64) {
        var count = counts[index] ?? Count()
        count.calls += calls
        count.evaluations += evaluations
        count.own &+= own
        count.total &+= total
        counts[index] = count
        evaluationCount += evaluations
    }

    func clearCounters() {
        counts.removeAll(keepingCapacity: true)
        evaluationCount = 0
        evaluationNanos = 0
    }
}

public final class LoomProfiler {
    public struct Row: Codable, Hashable {
        public var name: String
        public var kind: LoomSymbol.Kind
        public var site: LoomSourceSite?
        public var owner: String?
        public var calls: Int
        public var evaluations: Int
        public var selfMs: Double
        public var totalMs: Double
    }

    public struct Report: Codable, Hashable {
        public var label: String
        public var evaluations: Int
        public var functionCalls: Int
        public var evaluationMs: Double
        public var rows: [Row]

        public func text(top: Int = 20) -> String {
            var lines = [String(format: "%@: %d evaluations, %d function calls, %.3f ms evaluating", label, evaluations, functionCalls, evaluationMs)]
            guard !rows.isEmpty else { return lines[0] }
            lines.append("      self ms   total ms    calls  evals  name")
            for row in rows.prefix(top) {
                var line = String(format: "  %9.3f  %9.3f  %7d  %5d  ", row.selfMs, row.totalMs, row.calls, row.evaluations) + row.name
                if let site = row.site { line += "  \(site)" }
                if let owner = row.owner { line += "  [\(owner)]" }
                lines.append(line)
            }
            if rows.count > top { lines.append("  … \(rows.count - top) more") }
            return lines.joined(separator: "\n")
        }
    }

    let probe = LoomEvaluationProbe()
    public private(set) var faults: [LoomRuntimeFault] = []
    public var onFault: ((LoomRuntimeFault) -> Void)?
    public static let faultLimit = 64

    public init() {}

    public var evaluations: Int { probe.evaluationCount }

    public func reset() {
        probe.clearCounters()
    }

    func record(_ fault: LoomRuntimeFault) {
        if faults.count >= Self.faultLimit { faults.removeFirst() }
        faults.append(fault)
        onFault?(fault)
    }

    public func report(_ document: Document, label: String = "profile") -> Report {
        let owners = Self.owners(document)
        let symbols = document.symbols
        var rows: [Row] = []
        var functionCalls = 0
        for (i, count) in probe.counts.sorted(by: { $0.key < $1.key }) {
            let e = Int32(i)
            let evaluations = count.evaluations
            let named = symbols?.exprs[e]
            if named != nil { functionCalls += count.calls - evaluations }
            let symbol = named ?? Self.expressionSymbol(e, document: document, owners: owners)
            rows.append(Row(name: symbol.name, kind: symbol.kind, site: symbol.site,
                            owner: named == nil ? nil : owners[e].map { Self.ownerText($0, document: document) },
                            calls: count.calls, evaluations: evaluations,
                            selfMs: Double(count.own) / 1_000_000, totalMs: Double(count.total) / 1_000_000))
        }
        rows.sort { $0.selfMs != $1.selfMs ? $0.selfMs > $1.selfMs : $0.calls > $1.calls }
        return Report(label: label, evaluations: probe.evaluationCount, functionCalls: functionCalls,
                      evaluationMs: Double(probe.evaluationNanos) / 1_000_000, rows: rows)
    }

    public func trace(_ fault: LoomEvaluationProbe.Fault, frames exprs: [Int32], arguments: [[Value]], document: Document, redactor: LoomRedactor) -> LoomRuntimeFault {
        let owners = Self.owners(document)
        var frames: [LoomTraceFrame] = []
        for (n, e) in exprs.enumerated() {
            let symbol = document.symbols?.exprs[e] ?? Self.expressionSymbol(e, document: document, owners: owners)
            let values = n < arguments.count ? arguments[n].map { Self.describe(redactor.value($0)) } : []
            frames.append(LoomTraceFrame(name: symbol.name, kind: symbol.kind, site: symbol.site, arguments: values))
            if n == exprs.count - 1, let owner = owners[e] {
                for call in document.symbols?.componentChain(ofNode: owner.node) ?? [] {
                    frames.append(LoomTraceFrame(name: call.name, kind: .component, site: call.site))
                }
            }
        }
        return LoomRuntimeFault(message: fault.rawValue, frames: frames)
    }

    public static func describe(_ value: Value) -> String {
        let text: String
        switch value {
        case .null: text = "null"
        case let .string(s): text = "\"" + s + "\""
        default: text = value.text
        }
        guard text.count > 60 else { return text }
        return String(text.prefix(57)) + "…"
    }

    struct Owner {
        var node: Int32
        var key: PropKey
    }

    static func owners(_ document: Document) -> [Int32: Owner] {
        var owners: [Int32: Owner] = [:]
        for (n, node) in document.nodes.enumerated() {
            for prop in node.props {
                switch prop.value {
                case let .expr(e), let .binding(e):
                    if owners[e] == nil { owners[e] = Owner(node: Int32(n), key: prop.key) }
                default: break
                }
            }
        }
        return owners
    }

    static func ownerText(_ owner: Owner, document: Document) -> String {
        let kind = Int(owner.node) < document.nodes.count ? "\(document.nodes[Int(owner.node)].kind)" : "node"
        var text = "\(kind).\(owner.key)"
        if let component = document.symbols?.componentChain(ofNode: owner.node).first { text += " in \(component.name)" }
        return text
    }

    static func expressionSymbol(_ e: Int32, document: Document, owners: [Int32: Owner]) -> LoomSymbol {
        guard let owner = owners[e] else { return LoomSymbol(name: "expression #\(e)", kind: .expression, site: nil) }
        let site = document.symbols?.nodeSites[owner.node] ?? document.symbols?.componentChain(ofNode: owner.node).first?.site
        return LoomSymbol(name: ownerText(owner, document: document), kind: .expression, site: site)
    }
}
