import Foundation
import LoomCore

extension Document {
    func paths(to selected: [Bool]) -> [Bool] {
        var found = selected, grows = true
        while grows {
            grows = false
            for index in found.indices.reversed() where !found[index] && nodes[index].children.contains(where: { found[Int($0)] }) {
                (found[index], grows) = (true, true)
            }
        }
        return found
    }
}

final class Transitions {
    struct Pose {
        var opacity: Double
        var scale: Double
        var offset: CGPoint
    }

    private struct Moving {
        let link: ElementLink
        var opacity = Track(1.0), scale = Track(1.0)
        var shifts: [Track<CGPoint>] = []
        var exit: Pace?

        mutating func shift(from start: CGPoint, to end: CGPoint, _ pace: Pace, at time: Double) {
            var track = Track(start)
            _ = track.aim(end, pace: pace, at: time)
            shifts.append(track)
        }

        func moves(at time: Double) -> Bool {
            if let exit { return !exit.isOver(at: time) }
            return opacity.moves(at: time) || scale.moves(at: time) || shifts.contains { $0.moves(at: time) }
        }

        func pose(at time: Double) -> Pose {
            var offset = CGPoint.zero
            for shift in shifts {
                let value = shift.value(at: time)
                offset = CGPoint(x: offset.x + value.x, y: offset.y + value.y)
            }
            return Pose(opacity: max(0, min(1, opacity.value(at: time))), scale: max(0, scale.value(at: time)), offset: offset)
        }
    }

    private struct Leaving {
        let element: Element
        let host: Element
        let followers: ArraySlice<ObjectIdentifier>
    }

    private struct Place {
        let link: ElementLink
        let host: ElementLink
        let order: [ObjectIdentifier]
        let index: Int
    }

    private let nodes: [Bool]
    private let paths: [Bool]
    private let swaps: [Bool]
    private var root: ElementLink?
    private var moving: [ObjectIdentifier: Moving] = [:]
    private var leaving: [Leaving] = []
    private var before: [ObjectIdentifier: [Element]] = [:]
    private var last: [ObjectIdentifier: [Element]] = [:]
    private var places: [ObjectIdentifier: Place] = [:]
    private var removals: [(root: Element, animation: Double)] = []
    private var animation = 0.0
    private var changed = false
    private var opening: (time: Double, animation: Double, enters: Bool)?
    var awaitsRows = false
    var laterRows = Set<ObjectIdentifier>()
    var quiet = false
    private var time = 0.0
    private var screen: (size: CGSize, scale: CGFloat)?

    init(_ document: Document) {
        (nodes, paths) = document.uses(.transition) ? document.memoized("transitionNodes") {
            let own = document.nodes.map { node in !node.kind.isTransparent && node.props.contains { $0.key == .transition } }
            return own.contains(true) ? (own, document.paths(to: own)) : ([], [])
        } : ([], [])
        swaps = document.containerTransitionNodes
    }

    var isEmpty: Bool { moving.isEmpty }

    func flushed(_ result: UpdateResult, animation: Double) {
        guard !nodes.isEmpty else { return }
        changed = changed || result.needsLayout || !result.removed.isEmpty
        self.animation = max(self.animation, animation)
        removals += result.removed.map { (root: $0, animation: animation) }
    }

    func begin(_ root: Element, size: CGSize, scale: CGFloat, at time: Double, rests: Bool, order: (Element) -> [Element]) {
        guard !nodes.isEmpty else { return }
        let still = rests || self.root !== root.link || screen.map { $0.size != size || $0.scale != scale } ?? true
        (self.root, self.time) = (root.link, time)
        screen = (size, scale)
        if !still { for removal in removals { leave(removal.root, animation: removal.animation) } }
        if awaitsRows, opening == nil { opening = (time, animation, !still && !quiet) }
        if still || changed { scan(root, entering: !still && !quiet, order: order) }
        (removals, changed, animation, quiet, laterRows) = ([], false, 0, false, [])
        if !awaitsRows { opening = nil }
        if !moving.isEmpty { moving = moving.filter { $0.value.moves(at: time) } }
        leaving.removeAll { moving[ObjectIdentifier($0.element)] == nil }
        if !leaving.isEmpty || !before.isEmpty || !last.isEmpty { arrange(order) }
    }

    func pose(_ e: Element) -> Pose? {
        guard !moving.isEmpty, let motion = moving[ObjectIdentifier(e)], motion.link === e.link else { return nil }
        return motion.pose(at: time)
    }

    func changes(_ e: Element) -> Bool { !isEmpty && (pose(e) != nil || leaving.contains { $0.host === e }) }

    func drop(_ e: Element) { moving[ObjectIdentifier(e)] = nil }

    func leaving(before e: Element) -> [Element] { before.isEmpty ? [] : before[ObjectIdentifier(e)] ?? [] }

    func leaving(lastIn host: Element) -> [Element] { last.isEmpty ? [] : last[ObjectIdentifier(host)] ?? [] }

    private func arrange(_ order: (Element) -> [Element]) {
        (before, last) = ([:], [:])
        var shown: [ObjectIdentifier: Set<ObjectIdentifier>] = [:]
        for ghost in leaving.sorted(by: { $0.followers.startIndex < $1.followers.startIndex }) {
            let host = ObjectIdentifier(ghost.host)
            let present = shown[host] ?? Set(Self.drawn(in: ghost.host, order).map(ObjectIdentifier.init))
            shown[host] = present
            if let next = ghost.followers.first(where: present.contains) {
                before[next, default: []].append(ghost.element)
            } else {
                last[host, default: []].append(ghost.element)
            }
        }
    }

    private static func drawn(in host: Element, _ order: (Element) -> [Element]) -> [Element] {
        order(host).flatMap { $0.kind.isTransparent ? drawn(in: $0, order) : [$0] }
    }

    private static func plays(_ side: LoomTransition.Side) -> Bool {
        side.name != "none" && side.blurRadius == nil && !side.sinksBelowSiblings
    }

    private func scan(_ root: Element, entering: Bool, order: (Element) -> [Element]) {
        var known: [ObjectIdentifier: Place] = [:]
        func visit(_ host: Element) {
            var found: Set<ObjectIdentifier> = []
            func walk(_ e: Element) {
                for child in e.children where paths[Int(child.node)] && !child.style.hidden && !child.isLazy && e.hostsChosenAlternative(child) {
                    if child.kind.isTransparent {
                        walk(child)
                    } else {
                        if nodes[Int(child.node)] { found.insert(ObjectIdentifier(child)) }
                        visit(child)
                    }
                }
            }
            walk(host)
            guard !found.isEmpty else { return }
            let drawn = Self.drawn(in: host, order), ids = drawn.map(ObjectIdentifier.init)
            for (index, e) in drawn.enumerated() where found.contains(ids[index]) {
                known[ids[index]] = Place(link: e.link, host: host.link, order: ids, index: index)
                if leaving.contains(where: { $0.element === e }) {
                    leaving.removeAll { $0.element === e }
                    moving[ids[index]] = nil
                }
                let start = comesLater(e) ? opening : nil
                if start?.enters ?? entering, places[ids[index]]?.link !== e.link { enter(e, in: host, at: start?.time ?? time, animation: start?.animation ?? animation) }
            }
        }
        if !root.style.hidden, !root.isLazy, paths[Int(root.node)] { visit(root) }
        places = known
    }

    private func comesLater(_ e: Element) -> Bool {
        !laterRows.isEmpty && sequence(first: e, next: \.parent).contains { laterRows.contains(ObjectIdentifier($0)) }
    }

    private func enter(_ e: Element, in host: Element, at time: Double, animation: Double) {
        let side = LoomTransition(e.style.transition).enter
        guard Self.plays(side) else { return }
        let own = e.style.animationCurve, sideMotion = LoomSideMotion(side, animation: e.style.animation, curve: own)
        var motion = Moving(link: e.link)
        for track in LoomEntranceTrack.tracks(side, duration: sideMotion.duration, curve: own, animation: animation,
                                              outside: LoomEntranceTrack.outside(e.frame, containerWidth: host.frame.width, mirrored: e.mirroredInParent)) {
            let pace = Pace(track.motion.curve(side: sideMotion.timing), from: time)
            switch track.property {
            case .opacity:
                motion.opacity = Track(Double(track.from))
                _ = motion.opacity.aim(1, pace: pace, at: time)
            case .scale:
                motion.scale = Track(Double(track.from))
                _ = motion.scale.aim(1, pace: pace, at: time)
            case .x: motion.shift(from: CGPoint(x: track.from, y: 0), to: .zero, pace, at: time)
            case .y: motion.shift(from: CGPoint(x: 0, y: track.from), to: .zero, pace, at: time)
            }
        }
        for shift in LoomSideShift.entering(side, size: e.frame.size, duration: sideMotion.duration, curve: own) {
            motion.shift(from: shift.offset, to: .zero, Pace(shift.motion.curve(side: sideMotion.timing), from: time), at: time)
        }
        if motion.moves(at: self.time) { moving[ObjectIdentifier(e)] = motion }
    }

    private func leave(_ root: Element, animation: Double) {
        func visit(_ e: Element) {
            if e.kind.isTransparent { return e.children.forEach(visit) }
            let id = ObjectIdentifier(e)
            guard let place = places[id], place.link === e.link, let host = place.host.element, !swaps.contains(host.node),
                  let motion = departure(e, from: moving[id].flatMap { $0.link === e.link ? $0 : nil } ?? Moving(link: e.link), root: root, animation: animation) else { return }
            moving[id] = motion
            leaving.append(Leaving(element: e, host: host, followers: place.order[(place.index + 1)...]))
        }
        visit(root)
    }

    private func departure(_ e: Element, from shown: Moving, root: Element, animation: Double) -> Moving? {
        var motion = shown
        func fade(_ curve: LoomCurve) {
            let pace = Pace(curve, from: time)
            _ = motion.opacity.aim(0, pace: pace, at: time)
            motion.exit = pace
        }
        switch LoomExit(e, root: root, ownFade: root.style.ownFade, animation: animation) {
        case let .transition(side, owner)?:
            guard Self.plays(side) else { return nil }
            let sideMotion = LoomSideMotion(side, animation: owner.style.animation, curve: owner.style.animationCurve)
            if let shift = LoomSideShift.leaving(side, size: e.frame.size, duration: sideMotion.duration) {
                let pace = Pace(shift.motion.curve(side: sideMotion.timing), from: time)
                motion.shift(from: .zero, to: shift.offset, pace, at: time)
                motion.exit = pace
            }
            for track in LoomEntranceTrack.leaving(side, duration: sideMotion.duration) {
                let curve = track.motion.curve(side: sideMotion.timing)
                if track.property == .scale, let scale = track.to { _ = motion.scale.aim(Double(scale), curve, at: time) } else { fade(curve) }
            }
        case let .own(curve)?: fade(curve)
        case let .timed(duration)?: fade(LoomCurve(kind: .timing("linear"), duration: duration, delay: 0))
        case nil: return nil
        }
        return motion
    }
}

private extension [Bool] {
    func contains(_ node: Int32) -> Bool { indices.contains(Int(node)) && self[Int(node)] }
}
