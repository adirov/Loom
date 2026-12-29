import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class AsyncFuzzTests: XCTestCase {
    private indirect enum FuzzStmt {
        case setSlot(Int, Int)
        case addSlotFromLocal(Int, String)
        case awaitInto(String, arg: Int, addLocal: String?, fail: Bool)
        case ifElse(slot: Int, threshold: Int, then: [FuzzStmt], otherwise: [FuzzStmt])
        case forLoop(items: [Int], itemVar: String, body: [FuzzStmt])
        case tryCatch(body: [FuzzStmt], errVar: String, catchBody: [FuzzStmt])
        case logSlot(Int)
        case logLocal(String)
        case logConst(String)
    }

    private struct RefState {
        var slots = [0, 0, 0]
        var log: [Value] = []
    }

    private enum RefOutcome {
        case ok
        case err(String)
    }

    private func genStmts(_ rng: inout SplitMix, depth: Int, locals: [String], counter: inout Int) -> [FuzzStmt] {
        let count = 1 + rng.int(depth == 0 ? 4 : 3)
        var out: [FuzzStmt] = []
        var live = locals
        for _ in 0..<count {
            let pick = depth >= 2 ? rng.int(4) : rng.int(7)
            switch pick {
            case 0:
                out.append(.setSlot(rng.int(3), rng.int(20) - 5))
            case 1:
                let name = "v\(counter)"; counter += 1
                let arg = rng.int(10) + 1
                let addL = live.isEmpty ? nil : live[rng.int(live.count)]
                let shouldFail = rng.int(5) == 0
                out.append(.awaitInto(name, arg: arg, addLocal: addL, fail: shouldFail))
                live.append(name)
                out.append(.addSlotFromLocal(rng.int(3), name))
            case 2:
                if let l = live.last {
                    out.append(.logLocal(l))
                } else {
                    out.append(.logSlot(rng.int(3)))
                }
            case 3:
                out.append(.logSlot(rng.int(3)))
            case 4:
                let t = genStmts(&rng, depth: depth + 1, locals: live, counter: &counter)
                let o = genStmts(&rng, depth: depth + 1, locals: live, counter: &counter)
                out.append(.ifElse(slot: rng.int(3), threshold: rng.int(15) - 5, then: t, otherwise: o))
            case 5:
                let n = rng.int(4)
                let items = (0..<n).map { _ in rng.int(9) + 1 }
                let itemVar = "it\(counter)"; counter += 1
                let b = genStmts(&rng, depth: depth + 1, locals: live + [itemVar], counter: &counter)
                out.append(.forLoop(items: items, itemVar: itemVar, body: b))
            default:
                let errVar = "e\(counter)"; counter += 1
                let b = genStmts(&rng, depth: depth + 1, locals: live, counter: &counter)
                let c = [.logLocal(errVar)] + genStmts(&rng, depth: depth + 1, locals: live, counter: &counter)
                out.append(.tryCatch(body: b, errVar: errVar, catchBody: c))
            }
        }
        return out
    }

    private func render(_ stmts: [FuzzStmt], indent: String = "    ") -> String {
        var lines: [String] = []
        for s in stmts {
            switch s {
            case let .setSlot(k, v):
                lines.append("\(indent)s\(k) = \(v)")
            case let .addSlotFromLocal(k, name):
                lines.append("\(indent)s\(k) += \(name)")
            case let .awaitInto(name, arg, addLocal, fail):
                let expr = addLocal.map { "\(arg) + \($0)" } ?? "\(arg)"
                lines.append("\(indent)let \(name) = await fuzz.op(\(expr), \(fail ? "true" : "false"))")
            case let .ifElse(slot, threshold, then, otherwise):
                lines.append("\(indent)if s\(slot) > \(threshold) {")
                lines.append(render(then, indent: indent + "    "))
                lines.append("\(indent)} else {")
                lines.append(render(otherwise, indent: indent + "    "))
                lines.append("\(indent)}")
            case let .forLoop(items, itemVar, body):
                let list = "[" + items.map(String.init).joined(separator: ", ") + "]"
                lines.append("\(indent)for \(itemVar) in \(list) {")
                lines.append(render(body, indent: indent + "    "))
                lines.append("\(indent)}")
            case let .tryCatch(body, errVar, catchBody):
                lines.append("\(indent)try {")
                lines.append(render(body, indent: indent + "    "))
                lines.append("\(indent)} catch \(errVar) {")
                lines.append(render(catchBody, indent: indent + "    "))
                lines.append("\(indent)}")
            case let .logSlot(k):
                lines.append("\(indent)log.append(s\(k))")
            case let .logLocal(name):
                lines.append("\(indent)log.append(\(name))")
            case let .logConst(c):
                lines.append("\(indent)log.append(\"\(c)\")")
            }
        }
        return lines.joined(separator: "\n")
    }

    private func evalRef(_ stmts: [FuzzStmt], state: inout RefState, env: [String: Value], opIndex: inout Int) -> RefOutcome {
        var env = env
        for s in stmts {
            switch s {
            case let .setSlot(k, v):
                state.slots[k] = v
            case let .addSlotFromLocal(k, name):
                state.slots[k] += env[name]?.asInt ?? 0
            case let .awaitInto(name, arg, addLocal, fail):
                let input = arg + (addLocal.flatMap { env[$0]?.asInt } ?? 0)
                let step = opIndex
                opIndex += 1
                if fail {
                    return .err("fail:\(input):\(step)")
                }
                env[name] = .int(input * 3 + step)
            case let .ifElse(slot, threshold, then, otherwise):
                let branch = state.slots[slot] > threshold ? then : otherwise
                if case let .err(e) = evalRef(branch, state: &state, env: env, opIndex: &opIndex) { return .err(e) }
            case let .forLoop(items, itemVar, body):
                for item in items {
                    var inner = env
                    inner[itemVar] = .int(item)
                    if case let .err(e) = evalRef(body, state: &state, env: inner, opIndex: &opIndex) { return .err(e) }
                }
            case let .tryCatch(body, errVar, catchBody):
                if case let .err(e) = evalRef(body, state: &state, env: env, opIndex: &opIndex) {
                    var cEnv = env
                    cEnv[errVar] = .string(e)
                    if case let .err(e2) = evalRef(catchBody, state: &state, env: cEnv, opIndex: &opIndex) { return .err(e2) }
                }
            case let .logSlot(k):
                state.log.append(.int(state.slots[k]))
            case let .logLocal(name):
                state.log.append(env[name] ?? .null)
            case let .logConst(c):
                state.log.append(.string(c))
            }
        }
        return .ok
    }

    func testRandomAsyncProgramsMatchReferenceInterpreter() throws {
        let fuzzLib = LoomLibrary(name: "fuzz", summary: "Fuzz async library.", functions: [
            LoomFunction("op", ["x", "fail"], kind: .async, access: .public, summary: "Fuzz async op."),
        ])

        for seed in UInt64(1)...UInt64(100) {
            var rng = SplitMix(seed: seed &* 0x517cc1b727220a95)
            var counter = 0
            let body = genStmts(&rng, depth: 0, locals: [], counter: &counter) + [.logConst("end")]

            var expected = RefState()
            var refOp = 0
            _ = evalRef(body, state: &expected, env: [:], opIndex: &refOp)

            let source = """
            import fuzz
            state s0 = 0
            state s1 = 0
            state s2 = 0
            state log = []
            state finished = false
            on run() {
                try {
            \(render(body, indent: "        "))
                } catch _err {
                }
                finished = true
            }
            Text("fuzz")
            """

            var actualOp = 0
            var replyRng = SplitMix(seed: seed ^ 0xdeadbeef)
            let libs = LoomLibraries.standard.merged(with: LoomLibraries([fuzzLib]))
            libs.implementAsync("fuzz.op") { args, call in
                let input = args[0].asInt ?? 0
                let shouldFail = args[1].isTruthy
                let step = actualOp
                actualOp += 1
                let useBg = replyRng.next() & 1 == 1
                let delivery = ReplyDelivery {
                    if shouldFail {
                        call.fail(.string("fail:\(input):\(step)"))
                    } else {
                        call.reply(.int(input * 3 + step))
                    }
                }
                if useBg {
                    DispatchQueue.global(qos: .userInitiated).async { delivery.run() }
                } else {
                    delivery.run()
                }
            }

            let compiled = try LoomCompiler.compile(source, libraries: libs, trust: .app)
            let decoded = try Document(data: compiled.encoded())
            XCTAssertEqual(decoded, compiled, "Round trip failed for seed \(seed)")

            let rt = LoomTestPage(document: decoded, libraries: libs, trust: .app)
            XCTAssertTrue(rt.handle("run"))
            let deadline = Date().addingTimeInterval(2.0)
            while rt.value(of: "finished") != .bool(true) && Date() < deadline {
                RunLoop.main.run(until: Date().addingTimeInterval(0.002))
            }
            XCTAssertEqual(rt.value(of: "finished"), .bool(true), "Timed out on seed \(seed)")
            XCTAssertEqual(rt.pendingAwaitCount, 0, "Pending awaits left on seed \(seed)")
            XCTAssertEqual(rt.value(of: "s0"), .int(expected.slots[0]), "s0 mismatch on seed \(seed)")
            XCTAssertEqual(rt.value(of: "s1"), .int(expected.slots[1]), "s1 mismatch on seed \(seed)")
            XCTAssertEqual(rt.value(of: "s2"), .int(expected.slots[2]), "s2 mismatch on seed \(seed)")
            XCTAssertEqual(rt.value(of: "log"), .list(expected.log), "log mismatch on seed \(seed)")
        }
    }
}

private struct ReplyDelivery: @unchecked Sendable {
    let run: () -> Void
}
