import Foundation
#if os(Windows)
import WinSDK
#endif

public enum LoomAccess: UInt8, CaseIterable, Comparable {
    case `public` = 0
    case user = 1
    case app = 2

    public static func < (a: LoomAccess, b: LoomAccess) -> Bool { a.rawValue < b.rawValue }

    public var name: String {
        switch self {
        case .public: return "public"
        case .user: return "user"
        case .app: return "app"
        }
    }

    public init?(named name: String) {
        guard let matched = Self.allCases.first(where: { $0.name == name }) else { return nil }
        self = matched
    }
}

public enum LoomTrust: UInt8, CaseIterable, Comparable {
    case untrusted = 0
    case user = 1
    case app = 2

    public static func < (a: LoomTrust, b: LoomTrust) -> Bool { a.rawValue < b.rawValue }

    public func allows(_ access: LoomAccess) -> Bool { access.rawValue <= rawValue }

    public var blurLimit: CGFloat { self == .untrusted ? 30 : 200 }

    public var name: String {
        switch self {
        case .untrusted: return "untrusted"
        case .user: return "user"
        case .app: return "app"
        }
    }
}

public enum LoomSensitivity: UInt8, CaseIterable {
    case signIn
    case security
    case sessions
    case account
    case secrets
    case money
    case developer
    case connection

    public var reason: String {
        switch self {
        case .signIn: return "signs in or out"
        case .security: return "changes the passcode, two-step verification or other sign-in protection"
        case .sessions: return "ends sessions or signs other devices out"
        case .account: return "deletes or resets the account"
        case .secrets: return "reveals secret keys or sign-in data"
        case .money: return "moves money (payments, Stars, TON or gifts)"
        case .developer: return "changes developer settings, opens developer tools, crashes the app or resets its data"
        case .connection: return "changes how the app connects (proxy servers)"
        }
    }

    public func refusal(_ name: String) -> String {
        "\(name) \(reason), so a screen change can't use it"
    }

    public init?(named name: String) {
        guard let matched = Self.allCases.first(where: { "\($0)" == name }) else { return nil }
        self = matched
    }
}

public final class LoomFunction: Equatable {
    public enum Kind: UInt8, Hashable, CaseIterable {
        case pure
        case action
        case source
        case async

        public var name: String { "\(self)" }

        public init?(named name: String) {
            guard let matched = Self.allCases.first(where: { $0.name == name }) else { return nil }
            self = matched
        }
    }

    public let name: String
    public let parameters: [String]
    public let parameterTypes: [String]
    public let optional: Int
    public let kind: Kind
    public let access: LoomAccess
    public let returnType: String?
    public let permission: String?
    public let example: String?
    public let sensitive: LoomSensitivity?
    public let summary: String

    public init(_ name: String, _ parameters: [String] = [], parameterTypes: [String] = [], optional: Int = 0, kind: Kind = .pure, access: LoomAccess = .public, returnType: String? = nil, permission: String? = nil, example: String? = nil, sensitive: LoomSensitivity? = nil, summary: String) {
        self.name = name
        self.parameters = parameters
        self.parameterTypes = parameterTypes
        self.optional = min(optional, parameters.count)
        self.kind = kind
        self.access = access
        self.returnType = returnType
        self.permission = permission
        self.example = example
        self.sensitive = sensitive
        self.summary = summary
    }

    public static func == (a: LoomFunction, b: LoomFunction) -> Bool {
        a === b || (a.name == b.name && a.parameters == b.parameters && a.parameterTypes == b.parameterTypes && a.optional == b.optional && a.kind == b.kind && a.access == b.access && a.returnType == b.returnType && a.permission == b.permission && a.example == b.example && a.sensitive == b.sensitive && a.summary == b.summary)
    }

    public func withAccess(_ access: LoomAccess) -> LoomFunction {
        LoomFunction(name, parameters, parameterTypes: parameterTypes, optional: optional, kind: kind, access: access, returnType: returnType, permission: permission, example: example, sensitive: sensitive, summary: summary)
    }

    public func renamed(_ name: String, sensitive: LoomSensitivity?) -> LoomFunction {
        LoomFunction(name, parameters, parameterTypes: parameterTypes, optional: optional, kind: kind, access: access, returnType: returnType, permission: permission, example: example, sensitive: self.sensitive ?? sensitive, summary: summary)
    }

    public var arity: ClosedRange<Int> { (parameters.count - optional)...parameters.count }

    public var signature: String {
        let params = parameters.enumerated().map { $0.offset >= parameters.count - optional ? $0.element + "?" : $0.element }
        return "\(name)(\(params.joined(separator: ", ")))"
    }
}

public struct LoomLibrary: Equatable {
    public let name: String
    public let summary: String
    public let functions: [LoomFunction]
    public let binding: String?

    public init(name: String, summary: String, sensitive: LoomSensitivity? = nil, binding: String? = nil, functions: [LoomFunction]) {
        self.binding = binding
        self.name = name
        self.summary = summary
        self.functions = functions.map { f in
            if f.name.hasPrefix(name + ".") && (sensitive == nil || f.sensitive != nil) { return f }
            return f.renamed(f.name.hasPrefix(name + ".") ? f.name : name + "." + f.name, sensitive: sensitive)
        }
    }
}

public struct LoomCallError: Error {
    public let value: Value
}

public final class LoomCallToken {
    private let lock = NSLock()
    private var completed = false
    private var cancelled = false
    private var cancelHandlers: [() -> Void] = []
    private var timeoutWaived = false
    weak var timeoutOwner: LoomCallToken?
    private let deliver: (Result<Value, LoomCallError>) -> Void

    public init(deliver: @escaping (Result<Value, LoomCallError>) -> Void) {
        self.deliver = deliver
    }

    public var isCancelled: Bool {
        lock.lock()
        defer { lock.unlock() }
        return cancelled
    }

    public func reply(_ value: Value) {
        complete(.success(value))
    }

    public func fail(_ error: Value) {
        complete(.failure(LoomCallError(value: error)))
    }

    public var waivesTimeout: Bool {
        lock.lock()
        defer { lock.unlock() }
        return timeoutWaived
    }

    public func waiveTimeout() {
        if let timeoutOwner { return timeoutOwner.waiveTimeout() }
        lock.lock()
        timeoutWaived = true
        lock.unlock()
    }

    @discardableResult
    public func claimTimeout() -> Bool {
        let handlers: [() -> Void]
        lock.lock()
        if completed {
            lock.unlock()
            return false
        }
        completed = true
        cancelled = true
        handlers = cancelHandlers
        cancelHandlers = []
        lock.unlock()
        for h in handlers { h() }
        return true
    }

    public func cancel() {
        _ = claimTimeout()
    }

    public func onCancel(_ handler: @escaping () -> Void) {
        let runNow: Bool
        lock.lock()
        if cancelled {
            runNow = true
        } else {
            if !completed { cancelHandlers.append(handler) }
            runNow = false
        }
        lock.unlock()
        if runNow { handler() }
    }

    private func complete(_ result: Result<Value, LoomCallError>) {
        lock.lock()
        if completed {
            lock.unlock()
            return
        }
        completed = true
        cancelHandlers = []
        lock.unlock()
        deliver(result)
    }
}

public struct LoomCall {
    public let id: UInt64
    public let send: (String, [Value]) -> Void
    public weak var origin: AnyObject?
    public private(set) weak var renderer: AnyObject?
    public let current: Value
    public let trust: LoomTrust
    public let previous: [Value]?
    private let token: LoomCallToken?
    private let cancelAwaits: (() -> Void)?
    private let listOps: ((String?, [LoomListOp]) -> Bool)?

    public init(id: UInt64 = 0, origin: AnyObject? = nil, current: Value = .null, previous: [Value]? = nil, trust: LoomTrust = .untrusted, token: LoomCallToken? = nil, cancelAwaits: (() -> Void)? = nil, listOps: ((String?, [LoomListOp]) -> Bool)? = nil, send: @escaping (String, [Value]) -> Void) {
        self.id = id
        renderer = origin
        self.origin = (origin as? LoomRuntimeDelegate)?.loomCallOrigin ?? origin
        self.current = current
        self.trust = trust
        self.previous = previous
        self.token = token
        self.cancelAwaits = cancelAwaits
        self.listOps = listOps
        self.send = send
    }

    public var isCancelled: Bool { token?.isCancelled ?? false }

    public func reply(_ value: Value = .null) {
        token?.reply(value)
    }

    public func fail(_ error: Value) {
        token?.fail(error)
    }

    public func onCancel(_ handler: @escaping () -> Void) {
        token?.onCancel(handler)
    }

    public func waiveTimeout() {
        token?.waiveTimeout()
    }

    func cancelPendingAwaits() { cancelAwaits?() }

    @discardableResult
    public func applyListOps(field: String? = nil, _ ops: [LoomListOp]) -> Bool {
        listOps?(field, ops) ?? false
    }
}

public protocol LoomThemeReader: AnyObject {
    var loomThemeKey: Value { get }
    var loomBackingScale: Value { get }
    func loomColorComponents(_ color: Value) -> Value
    func loomObserveTheme(_ changed: @escaping () -> Void) -> () -> Void
}

public protocol LoomFrameDriver: AnyObject {
    func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void
}

public final class LoomLibraries {
    private struct Implementations<Body> {
        var local: [String: Body] = [:]
        var fallback: [String: Body]?

        subscript(name: String) -> Body? { local[name] ?? fallback?[name] }

        mutating func set(_ name: String, _ body: Body) {
            if fallback?.index(forKey: name) != nil {
                fallback?.removeValue(forKey: name)
                if fallback?.isEmpty == true { fallback = nil }
            }
            local[name] = body
        }

        func filter(_ isIncluded: ((key: String, value: Body)) -> Bool) -> Self {
            var flattened = fallback ?? [:]
            if !local.isEmpty { flattened.merge(local) { _, right in right } }
            return Self(local: flattened.filter(isIncluded))
        }

        func replacing(keeping isKept: (String) -> Bool, with replacement: (String) -> Body) -> Self {
            var flattened = fallback ?? [:]
            if !local.isEmpty { flattened.merge(local) { _, right in right } }
            return Self(local: Dictionary(uniqueKeysWithValues: flattened.map { ($0.key, isKept($0.key) ? $0.value : replacement($0.key)) }))
        }

        func merged(with other: Self, sharingBase: Bool) -> Self {
            if sharingBase {
                if local.isEmpty { return other }
                if other.local.keys.allSatisfy({ local.index(forKey: $0) == nil }) {
                    return Self(local: other.local, fallback: local)
                }
            }

            var merged = fallback ?? local
            if fallback != nil && !local.isEmpty { merged.merge(local) { _, right in right } }
            if let fallback = other.fallback, !fallback.isEmpty { merged.merge(fallback) { _, right in right } }
            if !other.local.isEmpty { merged.merge(other.local) { _, right in right } }
            return Self(local: merged)
        }
    }

    public private(set) var libraries: [String: LoomLibrary] = [:]
    private var functions: [String: LoomFunction] = [:]
    private var asyncFunctions: [String: LoomFunction] = [:]
    private var pure = Implementations<([Value]) -> Value>()
    private var actions = Implementations<([Value], LoomCall) -> Void>()
    private var asyncActions = Implementations<([Value], LoomCall) -> Void>()
    private var sources = Implementations<([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void>()
    public var linkValue: ((String) -> Any?)?
    public private(set) var refusesSensitive = false
    #if DEBUG
    public var stubs: (() -> LoomLibraries?)?
    #endif

    public init(_ libraries: [LoomLibrary] = []) {
        guard !libraries.isEmpty else { return }
        var hasher = Hasher()
        hasher.combine(libraries.count)
        var capacity = 0
        for library in libraries {
            hasher.combine(library.name)
            capacity += library.functions.count
        }
        let key = hasher.finalize()
        LoomLibraries.tablesLock.lock()
        let cached = LoomLibraries.tables[key]
        LoomLibraries.tablesLock.unlock()
        if let cached, cached.list == libraries {
            self.libraries = cached.libraries
            self.functions = cached.functions
            self.asyncFunctions = cached.asyncFunctions
            return
        }
        self.libraries.reserveCapacity(libraries.count)
        functions.reserveCapacity(capacity)
        for l in libraries { declare(l) }
        LoomLibraries.tablesLock.lock()
        if LoomLibraries.tables.count < 64 { LoomLibraries.tables[key] = (libraries, self.libraries, functions, asyncFunctions) }
        LoomLibraries.tablesLock.unlock()
    }

    private static let tablesLock = NSLock()
    private static var tables: [Int: (list: [LoomLibrary], libraries: [String: LoomLibrary], functions: [String: LoomFunction], asyncFunctions: [String: LoomFunction])] = [:]

    private func declares(all other: LoomLibraries) -> Bool {
        libraries.count >= other.libraries.count && other.libraries.allSatisfy { libraries[$0.key] == $0.value }
    }

    public func declare(_ library: LoomLibrary) {
        if let old = libraries.updateValue(library, forKey: library.name) {
            for f in old.functions {
                if f.kind == .async {
                    asyncFunctions[f.name] = nil
                    if functions[f.name]?.kind == .async { functions[f.name] = nil }
                } else {
                    functions[f.name] = nil
                }
            }
        }
        for f in library.functions {
            if f.kind == .async {
                asyncFunctions[f.name] = f
                if functions[f.name] == nil { functions[f.name] = f }
            } else {
                functions[f.name] = f
            }
        }
    }

    public func implement(_ name: String, _ body: @escaping ([Value]) -> Value) {
        precondition(function(name, kind: .pure) != nil, "\(name) is not a declared pure function")
        warnIfLate(name)
        pure.set(name, body)
    }

    public static var onLateImplementation: (String) -> Void = { name in
        #if os(Windows)
        guard let handle = GetStdHandle(STD_ERROR_HANDLE), handle != INVALID_HANDLE_VALUE else { return }
        #endif
        let text = Data("Loom: \(name) was implemented after a document took its libraries, which goes on without it\n".utf8)
        if #available(macOS 10.15.4, iOS 13.4, tvOS 13.4, watchOS 6.2, *) {
            try? FileHandle.standardError.write(contentsOf: text)
        } else {
            FileHandle.standardError.write(text)
        }
    }

    private var missed: Set<String> = []
    private let missedLock = NSLock()

    private func warnIfLate(_ name: String) {
        missedLock.lock()
        let late = missed.remove(name) != nil
        missedLock.unlock()
        if late { Self.onLateImplementation(name) }
    }

    private func noteMissing(_ document: Document) {
        for name in document.functions {
            guard isUnimplemented(name) else { continue }
            missedLock.lock()
            missed.insert(name)
            missedLock.unlock()
        }
    }

    public func isUnimplemented(_ name: String) -> Bool {
        if let f = functions[name], f.kind != .async, !isImplemented(f) { return true }
        return asyncFunctions[name].map { !isImplemented($0) } ?? false
    }

    private func isImplemented(_ f: LoomFunction) -> Bool {
        switch f.kind {
        case .pure: return pure[f.name] != nil
        case .action: return actions[f.name] != nil
        case .source: return sources[f.name] != nil
        case .async: return asyncActions[f.name] != nil
        }
    }

    public func implementAction(_ name: String, _ body: @escaping ([Value], LoomCall) -> Void) {
        precondition(function(name, kind: .action) != nil, "\(name) is not a declared action")
        warnIfLate(name)
        actions.set(name, body)
    }

    public func implementAsync(_ name: String, _ body: @escaping ([Value], LoomCall) -> Void) {
        precondition(asyncFunctions[name] != nil, "\(name) is not a declared async function")
        warnIfLate(name)
        asyncActions.set(name, body)
    }

    public func implementSource(_ name: String, _ body: @escaping ([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void) {
        precondition(function(name, kind: .source) != nil, "\(name) is not a declared source")
        warnIfLate(name)
        sources.set(name, body)
    }

    public func function(_ name: String) -> LoomFunction? { functions[name] }

    public func function(_ name: String, kind: LoomFunction.Kind) -> LoomFunction? {
        let entry = kind == .async ? asyncFunctions[name] : functions[name]
        return entry?.kind == kind ? entry : nil
    }

    public func functions(named name: String) -> [LoomFunction] {
        guard let first = functions[name] else { return [] }
        if first.kind != .async, let other = asyncFunctions[name] { return [first, other] }
        return [first]
    }

    public func callPure(_ name: String, _ args: [Value]) -> Value { pure[name]?(args) ?? .null }

    public func callAction(_ name: String, _ args: [Value], _ call: LoomCall) { actions[name]?(args, call) }

    public func invokeAsync(_ name: String, _ args: [Value], _ call: LoomCall) -> String? {
        guard let f = asyncFunctions[name] else { return "unknown function \(name)" }
        guard call.trust.allows(f.access) else { return "\(name) needs \(f.access.name) access; this screen is \(call.trust.name)" }
        if let refused = refusal(name, f) { return refused }
        guard f.arity.contains(args.count) else { return "\(name) takes \(f.arity.lowerBound == f.arity.upperBound ? "\(f.arity.lowerBound)" : "\(f.arity.lowerBound)...\(f.arity.upperBound)") arguments, not \(args.count)" }
        guard let body = asyncActions[name] else { return "unimplemented" }
        body(args, call)
        return nil
    }

    public var unimplemented: [String] {
        Set(functions.keys.filter(isUnimplemented)).union(asyncFunctions.keys.filter(isUnimplemented)).sorted()
    }

    public func merged(with other: LoomLibraries) -> LoomLibraries {
        let out: LoomLibraries
        if declares(all: other) {
            out = LoomLibraries()
            out.libraries = libraries
            out.functions = functions
            out.asyncFunctions = asyncFunctions
        } else if other.declares(all: self) {
            out = LoomLibraries()
            out.libraries = other.libraries
            out.functions = other.functions
            out.asyncFunctions = other.asyncFunctions
        } else {
            var declarations: [LoomLibrary] = []
            declarations.reserveCapacity(libraries.count + other.libraries.count)
            declarations.append(contentsOf: libraries.values)
            declarations.append(contentsOf: other.libraries.values)
            out = LoomLibraries(declarations)
        }
        let sharingBase = !hasFallback && !other.hasFallback
        out.pure = pure.merged(with: other.pure, sharingBase: sharingBase)
        out.actions = actions.merged(with: other.actions, sharingBase: sharingBase)
        out.asyncActions = asyncActions.merged(with: other.asyncActions, sharingBase: sharingBase)
        out.sources = sources.merged(with: other.sources, sharingBase: sharingBase)
        out.linkValue = other.linkValue ?? linkValue
        out.refusesSensitive = refusesSensitive || other.refusesSensitive
        #if DEBUG
        out.stubs = other.stubs ?? stubs
        #endif
        return out
    }

    public func refusingSensitive() -> LoomLibraries {
        guard !refusesSensitive else { return self }
        let out = LoomLibraries()
        out.libraries = libraries
        out.functions = functions
        out.asyncFunctions = asyncFunctions
        out.pure = pure
        out.actions = actions
        out.asyncActions = asyncActions
        out.sources = sources
        out.linkValue = linkValue
        out.refusesSensitive = true
        #if DEBUG
        out.stubs = stubs
        #endif
        return out
    }

    public func recordingActions(keeping kept: LoomLibraries, _ record: @escaping (String) -> Void) -> LoomLibraries {
        let out = LoomLibraries()
        out.libraries = libraries
        out.functions = functions
        out.asyncFunctions = asyncFunctions
        out.pure = pure
        out.sources = sources
        out.linkValue = linkValue
        out.refusesSensitive = refusesSensitive
        #if DEBUG
        out.stubs = stubs
        #endif
        out.actions = actions.replacing(keeping: { kept.function($0, kind: .action) != nil && kept.actions[$0] != nil }) { name in
            { _, _ in record(name) }
        }
        out.asyncActions = asyncActions.replacing(keeping: { kept.function($0, kind: .async) != nil && kept.asyncActions[$0] != nil }) { name in
            { _, call in
                record(name)
                call.fail(.string("\(name) is not run in a preview"))
            }
        }
        return out
    }

    public func refusal(_ name: String, _ function: LoomFunction) -> String? {
        guard refusesSensitive, let sensitive = function.sensitive else { return nil }
        return sensitive.refusal(name)
    }

    public var sensitiveFunctions: [LoomFunction] {
        var all = Array(functions.values)
        all.append(contentsOf: asyncFunctions.values.filter { functions[$0.name] !== $0 })
        return all.filter { $0.sensitive != nil }.sorted { $0.name < $1.name }
    }

    public func granted(_ names: Set<String>) -> LoomLibraries {
        let declarations = libraries.values.compactMap { library -> LoomLibrary? in
            let functions = library.functions.filter { names.contains($0.name) && LoomTrust.user.allows($0.access) }
            guard !functions.isEmpty else { return nil }
            return LoomLibrary(name: library.name, summary: library.summary, binding: library.binding, functions: functions)
        }
        let result = LoomLibraries(declarations.sorted { $0.name < $1.name })
        result.refusesSensitive = refusesSensitive
        result.pure = pure.filter { result.function($0.key, kind: .pure) != nil }
        result.actions = actions.filter { result.function($0.key, kind: .action) != nil }
        result.asyncActions = asyncActions.filter { result.function($0.key, kind: .async) != nil }
        result.sources = sources.filter { result.function($0.key, kind: .source) != nil }
        return result
    }

    private var hasFallback: Bool {
        pure.fallback != nil || actions.fallback != nil || asyncActions.fallback != nil || sources.fallback != nil
    }

    public func violation(functionNames: [String], trust: LoomTrust) -> String? {
        for name in functionNames {
            guard let f = functions[name] ?? asyncFunctions[name] else { return "unknown function \(name)" }
            guard trust.allows(f.access) else { return "\(name) needs \(f.access.name) access; this screen is \(trust.name)" }
            if let refused = refusal(name, f) { return refused }
        }
        return nil
    }

    public func violation(_ document: Document, trust: LoomTrust) -> String? {
        if !document.hasAsyncActions {
            for name in document.functions {
                guard let f = functions[name] else { return "unknown function \(name)" }
                guard trust.allows(f.access) else { return "\(name) needs \(f.access.name) access; this screen is \(trust.name)" }
                if let refused = refusal(name, f) { return refused }
            }
            return nil
        }
        var checked = [UInt8](repeating: 0, count: document.functions.count)
        func check(_ index: Int32, _ kind: LoomFunction.Kind) -> String? {
            let i = Int(index)
            guard i >= 0, i < document.functions.count else { return nil }
            let bit: UInt8 = 1 << kind.rawValue
            if (checked[i] & bit) != 0 { return nil }
            checked[i] |= bit
            let name = document.functions[i]
            guard let f = function(name, kind: kind) ?? functions[name] else { return "unknown function \(name)" }
            guard trust.allows(f.access) else { return "\(name) needs \(f.access.name) access; this screen is \(trust.name)" }
            return refusal(name, f)
        }
        for e in document.exprs {
            for instr in e.code {
                if case let .host(idx, _) = instr, let v = check(idx, .pure) { return v }
            }
        }
        for s in document.sources {
            if let v = check(s.function, .source) { return v }
        }
        func checkOps(_ ops: [ActionOp]) -> String? {
            for op in ops {
                switch op {
                case let .host(f, _):
                    if let v = check(f, .action) { return v }
                case let .awaitHost(f, _, _, _, _, _, _):
                    if let v = check(f, .async) { return v }
                case let .awaitGroup(_, branches, _, _, _, _, _):
                    for branch in branches {
                        if let v = check(branch.function, .async) { return v }
                    }
                case let .animate(_, inner):
                    if let v = checkOps(inner) { return v }
                case let .ifElse(_, t, o):
                    if let v = checkOps(t) ?? checkOps(o) { return v }
                default:
                    break
                }
            }
            return nil
        }
        for a in document.actions {
            if let v = checkOps(a.ops) { return v }
        }
        for i in document.functions.indices where checked[i] == 0 {
            let name = document.functions[i]
            guard let f = functions[name] ?? asyncFunctions[name] else { return "unknown function \(name)" }
            guard trust.allows(f.access) else { return "\(name) needs \(f.access.name) access; this screen is \(trust.name)" }
            if let refused = refusal(name, f) { return refused }
        }
        return nil
    }

    func resolve(_ document: Document, trust: LoomTrust) -> (pure: [(([Value]) -> Value)?], actions: [(([Value], LoomCall) -> Void)?], asyncActions: [(([Value], LoomCall) -> Void)?], asyncAllowed: [Bool], sources: [(([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void)?]) {
        noteMissing(document)
        let count = document.functions.count
        var p: [(([Value]) -> Value)?] = []
        var a: [(([Value], LoomCall) -> Void)?] = []
        var s: [(([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void)?] = []
        p.reserveCapacity(count)
        a.reserveCapacity(count)
        s.reserveCapacity(count)
        if !document.hasAsyncActions {
            for name in document.functions {
                guard let f = functions[name], trust.allows(f.access), refusal(name, f) == nil else {
                    p.append(nil); a.append(nil); s.append(nil)
                    continue
                }
                p.append(f.kind == .pure ? pure[name] : nil)
                a.append(f.kind == .action ? actions[name] : nil)
                s.append(f.kind == .source ? sources[name] : nil)
            }
            return (p, a, [], [], s)
        }
        var ay: [(([Value], LoomCall) -> Void)?] = []
        var allowedAsync: [Bool] = []
        ay.reserveCapacity(count)
        allowedAsync.reserveCapacity(count)
        for name in document.functions {
            if let f = functions[name], trust.allows(f.access), refusal(name, f) == nil {
                p.append(f.kind == .pure ? pure[name] : nil)
                a.append(f.kind == .action ? actions[name] : nil)
                s.append(f.kind == .source ? sources[name] : nil)
            } else {
                p.append(nil); a.append(nil); s.append(nil)
            }
            let asyncOk = asyncFunctions[name].map { trust.allows($0.access) && refusal(name, $0) == nil } ?? false
            ay.append(asyncOk ? asyncActions[name] : nil)
            allowedAsync.append(asyncOk)
        }
        return (p, a, ay, allowedAsync, s)
    }

    #if DEBUG
    func fillingStubs(_ bindings: (pure: [(([Value]) -> Value)?], actions: [(([Value], LoomCall) -> Void)?], asyncActions: [(([Value], LoomCall) -> Void)?], asyncAllowed: [Bool], sources: [(([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void)?]), document: Document, trust: LoomTrust) -> (pure: [(([Value]) -> Value)?], actions: [(([Value], LoomCall) -> Void)?], asyncActions: [(([Value], LoomCall) -> Void)?], asyncAllowed: [Bool], sources: [(([Value], LoomCall, @escaping (Value) -> Void) -> () -> Void)?]) {
        guard trust == .app, let provided = stubs?() else { return bindings }
        let stubbed = (refusesSensitive ? provided.refusingSensitive() : provided).resolve(document, trust: trust)
        var filled = bindings
        for index in filled.pure.indices where index < stubbed.pure.count {
            if filled.pure[index] == nil { filled.pure[index] = stubbed.pure[index] }
            if filled.actions[index] == nil { filled.actions[index] = stubbed.actions[index] }
            if filled.sources[index] == nil { filled.sources[index] = stubbed.sources[index] }
        }
        for index in filled.asyncActions.indices where index < stubbed.asyncActions.count && filled.asyncActions[index] == nil {
            guard let body = stubbed.asyncActions[index] else { continue }
            filled.asyncActions[index] = body
            filled.asyncAllowed[index] = true
        }
        return filled
    }
    #endif

    public static let standard: LoomLibraries = {
        let l = LoomLibraries([LoomStandardLibrary.format, LoomStandardLibrary.text, LoomStandardLibrary.time, LoomStandardLibrary.motion, LoomStandardLibrary.theme, LoomStandardLibrary.p2d, LoomStandardLibrary.g3d, LoomStandardLibrary.audio, LoomDocumentScope.events, LoomDocumentScope.journal, LoomStandardLibrary.scroll, LoomStandardLibrary.haptic, LoomStandardLibrary.effects])
        LoomStandardLibrary.implement(l)
        l.implementAction("events.send") { _, _ in }
        l.implementAction("journal.print") { _, _ in }
        return l
    }()
}
