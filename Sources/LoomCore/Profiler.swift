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
    #if DEBUG
    var pageID: String?
    #endif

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
        case callDepth = "call depth limit"
    }

    struct Frame {
        var expr: Int32
        var start: UInt64
        var child: UInt64
        var base: Int
        var count: Int
    }

    struct PendingFault {
        var fault: Fault
        var frames: [Int32]
        var arguments: [[Value]]
    }

    var calls: [Int] = []
    var evaluations: [Int] = []
    var selfNanos: [UInt64] = []
    var totalNanos: [UInt64] = []
    var active: [Int32] = []
    var frames: [Frame] = []
    var pending: PendingFault?
    public private(set) var evaluationCount = 0
    var evaluationNanos: UInt64 = 0

    init() {
        frames.reserveCapacity(64)
    }

    func prepare(_ count: Int) {
        guard calls.count < count else { return }
        let extra = count - calls.count
        calls += repeatElement(0, count: extra)
        evaluations += repeatElement(0, count: extra)
        selfNanos += repeatElement(0, count: extra)
        totalNanos += repeatElement(0, count: extra)
        active += repeatElement(0, count: extra)
    }

    @inline(__always)
    static func now() -> UInt64 { LoomTraceClock.uptimeNanoseconds() }

    func enter(_ expr: Int32, base: Int, count: Int) {
        let i = Int(expr)
        if i >= calls.count { prepare(i + 1) }
        guard i >= 0 else { return }
        calls[i] += 1
        active[i] += 1
        frames.append(Frame(expr: expr, start: Self.now(), child: 0, base: base, count: count))
    }

    func leave() {
        guard let frame = frames.popLast() else { return }
        let elapsed = Self.now() &- frame.start
        let i = Int(frame.expr)
        guard i >= 0 && i < calls.count else { return }
        selfNanos[i] &+= elapsed > frame.child ? elapsed - frame.child : 0
        active[i] -= 1
        if active[i] == 0 { totalNanos[i] &+= elapsed }
        if frames.isEmpty {
            evaluationNanos &+= elapsed
        } else {
            frames[frames.count - 1].child &+= elapsed
        }
    }

    func beginEvaluation(_ expr: Int32) {
        let i = Int(expr)
        if i >= evaluations.count { prepare(i + 1) }
        if i >= 0 { evaluations[i] += 1 }
        evaluationCount += 1
        enter(expr, base: -1, count: 0)
    }

    func endEvaluation() -> PendingFault? {
        leave()
        guard frames.isEmpty, let found = pending else { return nil }
        pending = nil
        return found
    }

    func fault(_ kind: Fault, _ stack: VMValues, callee: Int32 = -1, base: Int = -1, count: Int = 0) {
        guard pending == nil else { return }
        var exprs: [Int32] = []
        var arguments: [[Value]] = []
        func values(_ base: Int, _ count: Int) -> [Value] {
            guard base >= 0 else { return [] }
            return (0..<min(count, 4)).map { stack.at(base + $0) ?? .null }
        }
        if callee >= 0 {
            exprs.append(callee)
            arguments.append(values(base, count))
        }
        for frame in frames.reversed().prefix(48) {
            exprs.append(frame.expr)
            arguments.append(values(frame.base, frame.count))
        }
        pending = PendingFault(fault: kind, frames: exprs, arguments: arguments)
    }

    func clearCounters() {
        for i in calls.indices {
            calls[i] = 0
            evaluations[i] = 0
            selfNanos[i] = 0
            totalNanos[i] = 0
        }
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
        for i in probe.calls.indices where probe.calls[i] > 0 {
            let e = Int32(i)
            let evaluations = probe.evaluations[i]
            let named = symbols?.exprs[e]
            if named != nil { functionCalls += probe.calls[i] - evaluations }
            let symbol = named ?? Self.expressionSymbol(e, document: document, owners: owners)
            rows.append(Row(name: symbol.name, kind: symbol.kind, site: symbol.site,
                            owner: named == nil ? nil : owners[e].map { Self.ownerText($0, document: document) },
                            calls: probe.calls[i], evaluations: evaluations,
                            selfMs: Double(probe.selfNanos[i]) / 1_000_000, totalMs: Double(probe.totalNanos[i]) / 1_000_000))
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
