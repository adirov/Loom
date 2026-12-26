import LoomCore

extension Codegen {
    mutating func lintIdleClocks(_ document: Document) {
        let clocks = zip(file.sources, document.sources).filter { Codegen.runsForEver($0.1, in: document) }
        guard !clocks.isEmpty else { return }
        let read = slotsReadOnScreen(document)
        for (declared, source) in clocks {
            let slot = Int(source.slot)
            guard !read.contains(slot), !file.handlers.contains(where: { Codegen.mayFollow(declared.slot, $0) }) else { continue }
            var warning = error("\(declared.call) keeps waking the app for as long as the screen is open and uses its battery, but nothing on the screen reads the state \(declared.slot). \(insteadOf(declared.call)), with true as the condition if it is right on purpose", declared.loc)
            warning.fix = repair?.removeState(declared.slot, setBy: declared.call, at: declared.loc.offset)
            warnings.append(warning)
        }
    }

    private func insteadOf(_ call: String) -> String {
        let readsUptime = trust == .app
        if call == "time.tick" {
            let run = "when the clock should run, by position: time.tick(interval, 0, 0, condition)"
            return readsUptime ? "For an elapsed time read time.media() in the action and remove this state. Otherwise pass \(run)" : "Pass \(run)"
        }
        let uptime = readsUptime ? " (time.media() for an elapsed time)" : ""
        return "If your host has a current-time function, read it in the action and remove this state\(uptime). Otherwise pass when the clock should run, by position: time.now(interval, condition)"
    }

    private static func runsForEver(_ source: Source, in document: Document) -> Bool {
        switch document.functions[Int(source.function)] {
        case "time.now":
            return source.args.count < 2
        case "time.tick":
            guard source.args.count < 4 else { return false }
            guard source.args.count > 1 else { return true }
            let limit = document.exprs[Int(source.args[1])].code
            guard limit.count == 1, case let .push(value) = limit[0] else { return false }
            return (value.asInt ?? 0) <= 0
        default:
            return false
        }
    }

    private static func mayFollow(_ slot: String, _ handler: (name: String, params: [String], body: [StmtAST], exclusive: Bool, loc: Location)) -> Bool {
        guard handler.name == "change" else { return false }
        guard let name = handler.params.first else { return !handler.body.isEmpty }
        return !skips(slot, handler.body, name: name)
    }

    private static func skips(_ slot: String, _ body: [StmtAST], name: String) -> Bool {
        body.allSatisfy { statement in
            guard case let .ifElse(condition, _, otherwise) = statement else { return false }
            return rules(out: slot, condition, name: name) && skips(slot, otherwise, name: name)
        }
    }

    private static func rules(out slot: String, _ condition: ExprAST, name: String) -> Bool {
        switch condition {
        case let .binary(.and, a, b):
            return rules(out: slot, a, name: name) || rules(out: slot, b, name: name)
        case let .binary(.or, a, b):
            return rules(out: slot, a, name: name) && rules(out: slot, b, name: name)
        case let .binary(.eq, .ident(left, _), .literal(.string(other))), let .binary(.eq, .literal(.string(other)), .ident(left, _)):
            return left == name && other != slot
        default:
            return false
        }
    }

    private func slotsReadOnScreen(_ document: Document) -> Set<Int> {
        var exprs: Set<Int32> = []
        var slots: Set<Int> = []
        var emitted: Set<String> = []
        for node in document.nodes {
            for prop in node.props {
                switch prop.value {
                case let .expr(index): exprs.insert(index)
                case let .binding(slot): slots.insert(Int(slot))
                case let .action(index):
                    var names: Set<String> = []
                    if Codegen.collect(index, of: document, into: &exprs, emitted: &names) || prop.key == .onChangeOf { emitted.formUnion(names) }
                case .constant: break
                }
            }
        }
        for source in document.sources { exprs.formUnion(source.args) }
        for handler in document.handlers {
            var reading: Set<Int32> = [], names: Set<String> = []
            let runsLater = Codegen.collect(handler.action, of: document, into: &reading, emitted: &names)
            if runsLater { emitted.formUnion(names) }
            if runsLater || handler.name == Document.openingMetaHandler { exprs.formUnion(reading) }
        }
        var followed: Set<String> = []
        while let name = emitted.popFirst() {
            guard followed.insert(name).inserted, let handler = document.handlers.first(where: { $0.name == name }) else { continue }
            _ = Codegen.collect(handler.action, of: document, into: &exprs, emitted: &emitted)
        }
        for index in exprs where document.exprs.indices.contains(Int(index)) { slots.formUnion(document.exprs[Int(index)].deps.slots) }
        for value in document.meta.values { slots.formUnion(Codegen.texts(value).compactMap { self.slots[$0].map(Int.init) }) }
        return slots
    }

    private static func texts(_ value: Value) -> [String] {
        switch value {
        case let .string(text): return [text]
        case let .list(items): return items.flatMap(texts)
        case let .record(record): return record.values.flatMap(texts)
        default: return []
        }
    }

    private static func collect(_ action: Int32, of document: Document, into exprs: inout Set<Int32>, emitted: inout Set<String>) -> Bool {
        var pending = [action]
        var visited: Set<Int32> = []
        var runsLater = false
        while let index = pending.popLast() {
            guard document.actions.indices.contains(Int(index)), visited.insert(index).inserted else { continue }
            for op in document.actions[Int(index)].ops {
                op.visit {
                    exprs.formUnion($0.expressions)
                    pending += $0.nextActions
                    switch $0 {
                    case let .emit(name, _): emitted.insert(name)
                    case .timer, .awaitHost, .awaitGroup: runsLater = true
                    default: break
                    }
                }
            }
        }
        return runsLater
    }
}
