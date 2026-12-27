import CLoomBridge
import Foundation

public struct ReorderDrag {
    public enum Phase: UInt8 { case waiting, dragging, landing }
    static let gridSlop: CGFloat = 4, holdSlop: CGFloat = 2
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
    public var isActive: Bool { phase != .waiting }
    public var isLanding: Bool { phase == .landing }
    public var hasMoved: Bool { hole != from }

    public mutating func startsLift(at point: CGPoint) -> Bool {
        if loomRustControls {
            if hold { pointer = point }
            return loom_reorder_lift(drag, point.x, point.y)
        }
        if hold { pointer = point; return false }
        if grid { return hypot(point.x - down.x, point.y - down.y) > Self.gridSlop }
        let main = horizontal ? point.x : point.y
        return main < rowTop || main >= rowBottom
    }

    public mutating func finishHold() -> Bool {
        if loomRustControls { guard loom_reorder_hold(drag, pointer.x, pointer.y) else { return false }; down = pointer; return true }
        guard abs(pointer.x - down.x) <= Self.holdSlop, abs(pointer.y - down.y) <= Self.holdSlop else { return false }
        down = pointer
        return true
    }

    mutating func lift(at origin: CGPoint) { (self.origin, phase) = (origin, .dragging) }

    mutating func land() { phase = .landing }

    mutating func moveHole(to index: Int) { hole = index }

    public func position(at point: CGPoint, from current: CGPoint, contentStart: CGFloat?) -> CGPoint {
        if loomRustControls {
            let p = loom_reorder_position(drag, point.x, point.y, origin.x, origin.y, current.x, current.y, contentStart ?? .nan)
            return CGPoint(x: p.x, y: p.y)
        }
        if grid { return CGPoint(x: (origin.x + point.x - down.x).rounded(), y: (origin.y + point.y - down.y).rounded()) }
        if horizontal { return CGPoint(x: max(contentStart ?? -.infinity, (rowTop + point.x - down.x).rounded()), y: current.y) }
        return CGPoint(x: current.x, y: max(contentStart ?? 0, (rowTop + point.y - down.y).rounded()))
    }

    public mutating func springsToPointer() -> Bool {
        defer { followed = true }
        if loomRustControls { return loom_reorder_spring(drag, followed) }
        return !followed && !grid && !(horizontal && hold)
    }

    public func autoscroll(at point: CGPoint, in frame: CGRect) -> CGFloat {
        if loomRustControls { return loom_reorder_scroll(drag, point.x, point.y, .init(frame)) }
        let (main, start, end) = horizontal ? (point.x, frame.minX, frame.maxX) : (point.y, frame.minY, frame.maxY)
        return main < start ? main - start : max(0, main - end)
    }

    func destination(_ index: Int, isMovable: (Int) -> Bool) -> Int {
        if loomRustControls {
            var reached = hole
            while true {
                let next = loom_next_row(index, reached, range.lowerBound, range.upperBound, lazy)
                if next >= 0 { return next }
                guard isMovable(~next) else { return reached }
                reached = ~next
            }
        }
        let target = min(max(index, range.lowerBound), range.upperBound)
        guard lazy else { return target }
        let step = target < hole ? -1 : 1
        var reached = hole
        while reached != target, isMovable(reached + step) { reached += step }
        return reached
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

    public struct Action {
        public let name: String, offset: Int
    }

    public static func actions(from index: Int, in range: ClosedRange<Int>, horizontal: Bool, localize: (String) -> String?) -> [Action] {
        available(from: index, in: range).map { Action(name: $0.title(horizontal: horizontal).text(localize), offset: $0.offset) }
    }

    static func available(from index: Int, in range: ClosedRange<Int>) -> [ReorderMove] {
        allCases.filter { destination(from: index, by: $0.offset, in: range) != nil }
    }

    public static func destination(from index: Int, by offset: Int, in range: ClosedRange<Int>) -> Int? {
        if loomRustControls {
            let target = loom_reorder_offset(index, offset, range.lowerBound, range.upperBound)
            return target < 0 ? nil : target
        }
        let target = index + offset
        return range.contains(target) ? target : nil
    }
}
