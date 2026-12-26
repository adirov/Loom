import LoomCore

struct TimelinePlace {
    let node: Int32
    let source: (loc: Location, file: String?)?
    let isOwn: Bool
}

indirect enum KnownPart {
    case value(Value), list([KnownPart]), record([(String, KnownPart)]), either([KnownPart]), unknown

    static let maxChoices = 16

    init(_ value: Value) {
        switch value {
        case let .list(items): self = .list(items.map(KnownPart.init))
        case let .record(fields): self = .record(fields.map { ($0.key, KnownPart($0.value)) })
        default: self = .value(value)
        }
    }

    var choices: [KnownPart] {
        if case let .either(parts) = self { return parts }
        return [self]
    }

    func or(_ other: KnownPart) -> KnownPart {
        let all = choices + other.choices
        return all.count <= KnownPart.maxChoices ? .either(all) : .unknown
    }

    var number: Double? {
        guard case let .value(value) = self else { return nil }
        if case .bool = value { return nil }
        return value.asFiniteDouble
    }

    var isSwitchedOff: Bool {
        if case let .value(value) = self { return !value.isTruthy }
        return false
    }
}

private struct EndedTrack {
    let name: String, own: PropKey, rest: Double, tolerance: Double
    let fix: (String) -> String

    var keys: [PropKey] { name == "x" || name == "y" ? [.offsetX, .offsetY] : name == "scale" ? [.scale, .scaleX, .scaleY] : [own] }

    static let all = [
        EndedTrack(name: "opacity", own: .opacity, rest: 1, tolerance: 0.02) { ".opacity(\($0))" },
        EndedTrack(name: "scale", own: .scale, rest: 1, tolerance: 0.02) { ".scale(\($0))" },
        EndedTrack(name: "x", own: .offsetX, rest: 0, tolerance: 1) { ".offset(x: \($0))" },
        EndedTrack(name: "y", own: .offsetY, rest: 0, tolerance: 1) { ".offset(y: \($0))" },
        EndedTrack(name: "rotation", own: .rotation, rest: 0, tolerance: 1) { ".rotation(\($0))" },
        EndedTrack(name: "blur", own: .blur, rest: 0, tolerance: 1) { ".blur(\($0))" },
    ]

    func differs(_ end: Double, _ own: Double) -> Bool {
        switch name {
        case "opacity": return abs(min(1, max(0, end)) - min(1, max(0, own))) > tolerance
        case "rotation": return abs((end - own).remainder(dividingBy: 360)) > tolerance
        default: return abs(end - own) > tolerance
        }
    }
}

extension Codegen {
    mutating func noteTimeline(_ modifiers: ArraySlice<Modifier>, on node: Int32, scope: Scope) {
        guard let timeline = modifiers.last(where: { $0.name == "keyframes" }) else { return }
        let file = scope.module == 0 ? nil : modules?.sources[scope.module]
        let isInPrelude = timeline.loc.offset >= LoomCompiler.preludeBase && file == nil
        timelines.append(TimelinePlace(node: node, source: isInPrelude ? nil : (timeline.loc, file), isOwn: file == nil && !scope.inComponent))
    }

    mutating func warnAboutTimelineEnds(_ root: Int32) {
        var found: [(node: Int32, warning: CompileError)] = []
        let latest = Dictionary(timelines.indices.map { (timelines[$0].node, $0) }, uniquingKeysWith: { $1 })
        for (index, timeline) in timelines.enumerated() where latest[timeline.node] == index {
            guard let source = timeline.source, let problem = timelineEndProblem(nodes[Int(timeline.node)]) else { continue }
            var warning = error(problem.message, source.loc)
            warning.file = source.file
            if timeline.isOwn, let modifiers = problem.modifiers {
                warning.fix = LoomSourceFix([.init(offset: source.loc.offset, old: "keyframes", new: modifiers.dropFirst() + ".keyframes")])
            }
            found.append((timeline.node, warning))
        }
        guard !found.isEmpty else { return }
        let shown = steadilyShownNodes(from: root)
        var places: [String: Int] = [:]
        for (node, warning) in found where shown.contains(node) {
            let place = "\(warning.file ?? ""):\(warning.line):\(warning.column)"
            if let first = places[place] {
                if warnings[first].fix != warning.fix { warnings[first].fix = nil }
                continue
            }
            places[place] = warnings.count
            warnings.append(warning)
        }
    }

    private func steadilyShownNodes(from root: Int32) -> Set<Int32> {
        var shown: Set<Int32> = [], pending = [root]
        while let index = pending.popLast() {
            guard shown.insert(index).inserted, isSteadilyShown(nodes[Int(index)]) else { continue }
            pending.append(contentsOf: nodes[Int(index)].children)
        }
        return shown
    }

    private func isSteadilyShown(_ node: Node) -> Bool {
        if let opacity = ownNumber(.opacity, of: node, rest: 1), opacity > 0, !isHidden(node) {
            guard let timeline = node.props.last(where: { $0.key == .keyframes }) else { return true }
            guard let fields = timelineFields(timeline.value) else { return false }
            return !fields.contains { $0.0 == "opacity" }
        }
        return false
    }

    private func isHidden(_ node: Node) -> Bool {
        guard let hidden = node.props.last(where: { $0.key == .hidden }) else { return false }
        if case let .constant(value) = hidden.value { return value.isTruthy }
        return true
    }

    private func ownNumber(_ key: PropKey, of node: Node, rest: Double) -> Double? {
        guard let prop = node.props.last(where: { $0.key == key }) else { return rest }
        guard case let .constant(value) = prop.value else { return nil }
        return value.asFiniteDouble
    }

    private func drawsNothing(_ node: Node) -> Bool {
        switch node.kind {
        case .spacer, .vstack, .hstack, .zstack, .group: break
        default: return false
        }
        return node.children.isEmpty && !node.props.contains { prop in
            switch prop.key {
            case .background, .gradient, .backdrop, .borderColor, .borderWidth, .shader, .shadow, .shadowStyle, .particles, .mask: return true
            default: return false
            }
        }
    }

    private func timelineEndProblem(_ node: Node) -> (message: String, modifiers: String?)? {
        guard !drawsNothing(node), !isHidden(node), !node.props.contains(where: { $0.key == .scrub || $0.key == .transform }),
              let opacity = ownNumber(.opacity, of: node, rest: 1),
              let timeline = node.props.last(where: { $0.key == .keyframes }), let fields = timelineFields(timeline.value) else { return nil }
        var backwards = false
        for (name, value) in fields {
            switch name {
            case "repeat":
                guard value.isSwitchedOff || value.number.map({ $0 == $0.rounded() }) == true else { return nil }
            case "autoreverse":
                guard case let .value(on) = value else { return nil }
                backwards = on.isTruthy
            case "sampled", "timeline", "phase", "offset", "settle", "matrix", "fall", "copies", "scaleX", "scaleY":
                return nil
            default: break
            }
        }
        var message: String?, modifiers: String? = ""
        for track in EndedTrack.all {
            guard opacity > 0 || track.name == "opacity", let frames = fields.last(where: { $0.0 == track.name })?.1,
                  let own = ownNumber(track.own, of: node, rest: track.rest) else { continue }
            if track.name == "scale", node.props.contains(where: { $0.key == .scaleX || $0.key == .scaleY }) { continue }
            let choices = frames.choices
            for case let .list(values) in choices where values.count >= 2 {
                guard let end = (backwards ? values.first : values.last)?.number, track.differs(end, own) else { continue }
                message = message ?? Codegen.timelineEndMessage(track, end: end, own: own, isConditional: choices.count > 1)
                let isCertain = choices.count == 1 && !node.props.contains { track.keys.contains($0.key) }
                modifiers = isCertain ? modifiers.map { $0 + track.fix(Codegen.text(track.name == "opacity" ? min(1, max(0, end)) : end)) } : nil
                break
            }
        }
        return message.map { ($0, modifiers) }
    }

    private static func text(_ number: Double) -> String { Value.double((number * 1000).rounded() / 1000).text }

    private static func timelineEndMessage(_ track: EndedTrack, end: Double, own: Double, isConditional: Bool) -> String {
        let (last, rest) = (text(end), text(own))
        let vanished = track.name == "opacity" && end <= track.tolerance
        let seen = vanished ? "the view is visible again as soon as they end" : "the view jumps as soon as they end"
        let fix = isConditional
            ? "Give the view the last value while the keyframes are set, such as \(track.fix("condition ? \(last) : \(rest)"))"
            : "Add \(track.fix(last)) to the view (the keyframes play as before)"
        let other = vanished ? "" : " or end them at \(rest)"
        return "these keyframes end at \(track.name) \(last), but the view itself has \(track.name) \(rest), so \(seen). \(fix)\(other) (loom docs specialised)"
    }

    func knownPart(_ value: PropValue) -> KnownPart? {
        switch value {
        case let .constant(value): return KnownPart(value)
        case let .expr(index): return Codegen.knownParts(of: exprs[Int(index)].code)
        default: return nil
        }
    }

    private func timelineFields(_ value: PropValue) -> [(String, KnownPart)]? {
        guard case let .record(fields)? = knownPart(value) else { return nil }
        return fields
    }

    private static func knownParts(of code: [Instr]) -> KnownPart? {
        var stack: [KnownPart] = []
        var joins: [Int: KnownPart] = [:]
        func join(_ index: Int) {
            guard let other = joins.removeValue(forKey: index), let top = stack.popLast() else { return }
            stack.append(other.or(top))
        }
        for (index, instruction) in code.enumerated() {
            join(index)
            let taken: Int
            switch instruction {
            case let .push(value):
                stack.append(KnownPart(value))
                continue
            case .slot, .local, .localField, .localIndex: taken = 0
            case .field, .unary: taken = 1
            case .index, .binary: taken = 2
            case let .call(_, count), let .host(_, count), let .apply(_, count): taken = Int(count)
            case let .concat(count): taken = Int(count)
            case let .makeList(count):
                guard stack.count >= Int(count) else { return nil }
                let items = Array(stack.suffix(Int(count)))
                stack.removeLast(Int(count))
                stack.append(.list(items))
                continue
            case let .makeRecord(literal):
                guard stack.count >= literal.keys.count else { return nil }
                let fields = Array(zip(literal.keys, stack.suffix(literal.keys.count)))
                stack.removeLast(literal.keys.count)
                stack.append(.record(fields))
                continue
            case let .jump(target):
                guard let value = stack.popLast() else { return nil }
                joins[Int(target)] = joins[Int(target)].map { $0.or(value) } ?? value
                continue
            case let .shortCircuit(_, target):
                guard stack.popLast() != nil else { return nil }
                joins[Int(target)] = .unknown
                continue
            case .jumpIfFalse:
                guard stack.popLast() != nil else { return nil }
                continue
            case let .each(op, _, _): taken = op == .reduce ? 2 : 1
            case .frame, .store: return nil
            }
            guard stack.count >= taken else { return nil }
            stack.removeLast(taken)
            stack.append(.unknown)
        }
        join(code.count)
        return stack.count == 1 ? stack[0] : nil
    }
}
