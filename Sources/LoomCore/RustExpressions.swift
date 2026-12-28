#if LOOM_NO_SWIFT_ENGINE
import CLoomBridge
import Foundation
import LoomBridge

struct RustExpressions {
    private static let hostKey = "LoomCore.RustExpressions.environment"
    private let program: LoomBridgeObject?
    private var slotCount = 0

    init(_ expressions: [Expr], slots: Int) {
        var count = slots, functions = 0
        for expression in expressions {
            for instruction in expression.code {
                switch instruction {
                case let .slot(index) where index >= 0: count = max(count, Int(index) + 1)
                case let .host(index, _) where index >= 0: functions = max(functions, Int(index) + 1)
                case .slot, .host, .localField, .localIndex: program = nil; return
                case let .local(i) where i < 0, let .apply(i, _) where i < 0, let .each(_, i, _) where i < 0: program = nil; return
                case let .jump(i) where i < 0, let .jumpIfFalse(i) where i < 0, let .shortCircuit(_, i) where i < 0: program = nil; return
                default: break
                }
            }
        }
        slotCount = count
        guard count <= 4096, functions <= 1024 else { program = nil; return }
        let state = (0..<count).map { StateSlot(name: "s\($0)", initial: .null) }
        let names = (0..<functions).map { "expression.f\($0)" }
        let document = Document(title: "", state: state, linked: expressions, actions: [], nodes: [Node(kind: .spacer)], root: 0, functions: names, handlers: [], sources: [], meta: LoomRecord(), vectors: [])
        let data = Array(document.encoded())
        program = try? LoomBridgeObject(loom_expression_prepare(0, data, data.count))
    }

    func evaluate(_ index: Int32, slots: [Value], locals: [Value], env: LoomEnvironment?, work: inout Int, app: Bool = false) -> Value {
        guard let program, let expression = UInt32(exactly: index), locals.count <= 255, slots.count <= slotCount else { return .null }
        let state = slots.count == slotCount ? slots : slots + Array(repeating: .null, count: slotCount - slots.count)
        let payload = LoomRustPacket(.list([.list(state), .list(locals)])).bytes
        let thread = Thread.current.threadDictionary, previous = thread[Self.hostKey]
        thread[Self.hostKey] = env
        defer { thread[Self.hostKey] = previous }
        guard let bytes = try? program.use({ loom_expression_evaluate($0, expression, app, payload, payload.count, Self.ask) }).bytes() else { return .null }
        var reader = LoomRustReader(bytes)
        guard let spent = reader.count(), let result = reader.value(), reader.isAtEnd else { return .null }
        work += spent
        return result
    }

    private static let ask: LoomPageAsk = { _, kind, request, length in
        var bytes = [UInt8](repeating: 0, count: length)
        guard loom_bridge_read(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes)
        let env = Thread.current.threadDictionary[hostKey] as? LoomEnvironment
        let value: Value
        if kind == 2, let name = reader.text(), name.hasPrefix("expression.f"), let index = Int32(name.dropFirst("expression.f".count)), let args = reader.values() {
            value = env?.host(index, args) ?? .null
        } else if kind == 3, let code = reader.byte(), let args = reader.values(), let fn = Builtin(rawValue: code) {
            value = VM.hostValue(fn, ValueBuffer(args), env)
        } else { return }
        let reply = LoomRustPacket(value).bytes
        _ = loom_page_answer(request, reply, reply.count)
    }
}

extension VM {
    public static func fill(_ format: String, _ values: [String]) -> String? { LoomText.fill(format, values) }

    public static func eval(_ expr: Expr, slots: [Value], locals: [Value], env: LoomEnvironment?, program: [Expr] = []) -> Value {
        var work = 0
        return eval(expr, slots: slots, locals: locals, env: env, program: program, work: &work)
    }

    public static func eval(_ expr: Expr, slots: [Value], locals: [Value], env: LoomEnvironment?, program: [Expr] = [], work: inout Int) -> Value {
        RustExpressions(program + [expr], slots: slots.count).evaluate(Int32(program.count), slots: slots, locals: locals, env: env, work: &work)
    }

    static func call(_ fn: Builtin, _ args: [Value], _ env: LoomEnvironment?) -> Value {
        guard let count = UInt8(exactly: args.count) else { return .null }
        return eval(Expr(code: args.map(Instr.push) + [.call(fn, count)]), slots: [], locals: [], env: env)
    }

    package static func fold(_ expr: Expr, program: [Expr], work: inout Int, stack: VMStack) -> Value {
        if expr.calls { stack.expressions.append(contentsOf: program) }
        let index = Int32(stack.expressions.count)
        stack.expressions.append(expr)
        defer { stack.expressions.removeAll(keepingCapacity: true) }
        let before = work
        let result = RustExpressions(stack.expressions, slots: 0).evaluate(index, slots: [], locals: [], env: nil, work: &work)
        if work == before { work += stepLimit + 1 }
        return result
    }
}
#endif
