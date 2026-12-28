import CLoomBridge
import Foundation

public struct ReorderDrag {
    public enum Phase: UInt8 { case waiting, dragging, landing }
    public let from: Int, horizontal: Bool, grid: Bool, hold: Bool
    let range: ClosedRange<Int>, rowTop: CGFloat, rowBottom: CGFloat, lazy: Bool
    public private(set) var phase = Phase.waiting, hole: Int
    private(set) var down: CGPoint, pointer: CGPoint
    public private(set) var origin: CGPoint = .zero
    private var followed = false

    init(from: Int, range: ClosedRange<Int>, down: CGPoint, row: CGRect, horizontal: Bool, hold: Bool, grid: Bool, lazy: Bool) {
        (self.from, self.range, self.horizontal, self.hold, self.grid, self.lazy) = (from, range, horizontal, hold, grid, lazy)
        (rowTop, rowBottom) = horizontal ? (row.minX, row.maxX) : (row.minY, row.maxY)
        (hole, pointer, self.down) = (from, down, down)
    }

    private var drag: LoomDragInput { .init(top: rowTop, bottom: rowBottom, x: down.x, y: down.y, horizontal: horizontal, hold: hold, grid: grid) }
    public var isActive: Bool { loom_row_state(phase.rawValue, from, hole).active }
    public var isLanding: Bool { loom_row_state(phase.rawValue, from, hole).landing }
    public var hasMoved: Bool { loom_row_state(phase.rawValue, from, hole).moved }

    public mutating func startsLift(at point: CGPoint) -> Bool {
        if hold { pointer = point }
        return loom_reorder_lift(drag, point.x, point.y)
    }

    public mutating func finishHold() -> Bool {
        guard loom_reorder_hold(drag, pointer.x, pointer.y) else { return false }
        down = pointer
        return true
    }

    mutating func lift(at origin: CGPoint) { (self.origin, phase) = (origin, .dragging) }

    mutating func land() { phase = .landing }

    mutating func moveHole(to index: Int) { hole = index }

    public func position(at point: CGPoint, from current: CGPoint, contentStart: CGFloat?) -> CGPoint {
        let p = loom_reorder_position(drag, point.x, point.y, origin.x, origin.y, current.x, current.y, contentStart ?? .nan)
        return CGPoint(x: p.x, y: p.y)
    }

    public mutating func springsToPointer() -> Bool {
        defer { followed = true }
        return loom_reorder_spring(drag, followed)
    }

    public func autoscroll(at point: CGPoint, in frame: CGRect) -> CGFloat {
        loom_reorder_scroll(drag, point.x, point.y, .init(frame))
    }

    func destination(_ index: Int, isMovable: (Int) -> Bool) -> Int {
        var reached = hole
        while true {
            let next = loom_next_row(index, reached, range.lowerBound, range.upperBound, lazy)
            if next >= 0 { return next }
            guard isMovable(~next) else { return reached }
            reached = ~next
        }
    }
}

public enum ReorderMove: CaseIterable {
    case back, forward

    var offset: Int { self == .back ? -1 : 1 }

    func title(horizontal: Bool) -> LoomAppText {
        switch (self, horizontal) {
        case (.back, true): LoomAppText("VoiceOver.Common.MoveEarlier", "Move Earlier")
        case (.back, false): LoomAppText("VoiceOver.Common.MoveUp", "Move Up")
        case (.forward, true): LoomAppText("VoiceOver.Common.MoveLater", "Move Later")
        case (.forward, false): LoomAppText("VoiceOver.Common.MoveDown", "Move Down")
        }
    }

    public struct Action { public let name: String, offset: Int }

    public static func actions(from index: Int, in range: ClosedRange<Int>, horizontal: Bool, localize: (String) -> String?) -> [Action] {
        available(from: index, in: range).map { Action(name: $0.title(horizontal: horizontal).text(localize), offset: $0.offset) }
    }

    static func available(from index: Int, in range: ClosedRange<Int>) -> [ReorderMove] { allCases.filter { destination(from: index, by: $0.offset, in: range) != nil } }

    public static func destination(from index: Int, by offset: Int, in range: ClosedRange<Int>) -> Int? {
        let target = loom_reorder_offset(index, offset, range.lowerBound, range.upperBound)
        return target < 0 ? nil : target
    }
}
