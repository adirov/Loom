import Foundation

package struct LoomUpdateChange: Equatable {
    package let isStructural: Bool
    package let grows: Bool
    package let duration: Double

    package init(_ result: UpdateResult, isForced: Bool, rowsChanged: Bool, fieldsChanged: Bool, holdsStill: Bool, requested: Double?, structuralDuration: Double) {
        isStructural = !isForced && (!result.removed.isEmpty || rowsChanged || result.changed.contains { $0.dirty.contains(.children) })
        grows = fieldsChanged && !isForced
        duration = holdsStill ? 0 : (requested ?? (result.animation > 0 ? result.animation : nil)).map { $0 > 0.001 ? $0 : 0 } ?? (isStructural || grows ? structuralDuration : 0)
    }

    package static func curve(_ asked: LoomCurve?, duration: Double) -> LoomCurve {
        asked ?? LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0)
    }
}

public struct LoomAnimatedUpdate {
    public let curve: LoomCurve
    public let onlyMoves: Bool
    public let places: [(element: Element, frame: CGRect)]
    public let scrolls: [(element: Element, carried: CGPoint, slid: CGPoint)]
    public let fades: [LoomListFade]
    public let lifted: [Element]
}

extension LoomCurve {
    var event: [Value] {
        [.int(11), .double(duration), .double(delay)] + shape
    }

    private var shape: [Value] {
        switch kind {
        case let .timing(name): return [.string(name), .list([])]
        case let .spring(mass, stiffness, damping, duration): return [.string("spring"), .list([mass, stiffness, damping, duration].map(Value.double))]
        case let .bezier(x1, y1, x2, y2): return [.string("bezier"), .list([x1, y1, x2, y2].map(Value.double))]
        }
    }
}
