import Foundation
import LoomCore

final class Reorder: RowDrag {
    private struct Slide {
        let from: CGPoint
        let pace: Pace

        func remaining(at time: Double) -> CGPoint {
            let left = CGFloat(1 - pace.progress(at: time))
            return CGPoint(x: from.x * left, y: from.y * left)
        }
    }

    var cancelHold: (() -> Void)?
    private let bodies: ElementBodies?
    private let scrollPaths: ScrollPaths?
    private let pressedContent: Affine
    private var pointer: CGPoint?
    private(set) var isMovedByPage = false
    private var settling: Slide?
    private var gapSliding: Slide?
    private var cornersSliding: Slide?
    private var slides: [ObjectIdentifier: (ElementLink, Slide)] = [:]

    init?(_ loop: Element, _ row: Element, session: LoomLayoutSession, bodies: ElementBodies?, scrollPaths: ScrollPaths?, at p: CGPoint) {
        guard let container = row.layoutChildren.first?.layoutParent, let back = Painter.content(container, bodies, scrollPaths).inverse else { return nil }
        (self.bodies, self.scrollPaths, pressedContent) = (bodies, scrollPaths, back)
        super.init(loop, row, in: session.runtime, down: back.apply(p), slot: Self.slot(row))
    }

    var slot: CGRect { Self.slot(row) }

    @discardableResult
    func reconcile(in screen: Screen) -> Bool {
        if screen.runtime.hasPendingChanges { screen.relayout() }
        return isCurrent
    }

    private static func slot(_ row: Element) -> CGRect {
        let slot = row.layoutChildren.reduce(CGRect.null) { $0.union($1.frame) }
        return slot.isNull ? .zero : slot
    }

    private func content(_ p: CGPoint) -> CGPoint { Painter.content(container, bodies, scrollPaths).inverse?.apply(p) ?? p }

    func startsLift(at p: CGPoint) -> Bool { drag.startsLift(at: pressedContent.apply(p)) }

    func position(at time: Double) -> CGPoint {
        let base = drag.phase == .dragging ? target : slot.origin, left = settling?.remaining(at: time) ?? .zero
        return CGPoint(x: base.x + left.x, y: base.y + left.y)
    }

    private var target: CGPoint {
        guard let pointer else { return slot.origin }
        let edge = scroll.map { content(Painter.content($0, bodies, scrollPaths).apply(.zero)) }
        return drag.position(at: content(pointer), from: drag.origin, contentStart: drag.horizontal ? edge?.x : edge?.y ?? content(.zero).y)
    }

    func follow(_ p: CGPoint, at time: Double) {
        let start = position(at: time)
        pointer = p
        let end = target
        guard start != end, drag.springsToPointer() else { return }
        settling = slide(from: start, to: end, Pace(Self.followCurve, from: time))
    }

    func moveHole(under p: CGPoint, in screen: Screen, at time: Double, given: Int? = nil) {
        guard let index = given ?? hole(at: content(p)), index != drag.hole else { return }
        var before: [ObjectIdentifier: (link: ElementLink, origin: CGPoint)] = [:]
        for other in loop.children where other !== row {
            let at = Self.slot(other).origin, shift = slide(of: other, at: time)
            before[ObjectIdentifier(other)] = (other.link, CGPoint(x: at.x + shift.x, y: at.y + shift.y))
        }
        let gap = gapSlide(at: time), corners = cornersSlide(at: time), old = slot.origin
        isMovedByPage = screen.rustHoldsRow
        guard shift(to: index, in: screen) else { return }
        let pace = Pace(slideCurve, from: time), new = slot.origin
        slides = [:]
        for other in loop.children {
            let id = ObjectIdentifier(other)
            if let start = before[id], start.link === other.link, let movement = slide(from: start.origin, to: Self.slot(other).origin, pace) {
                slides[id] = (start.link, movement)
            }
        }
        gapSliding = slide(from: CGPoint(x: old.x + gap.x, y: old.y + gap.y), to: new, pace)
        cornersSliding = slide(from: CGPoint(x: new.x + corners.x, y: new.y + corners.y), to: old, Pace(Self.cornersCurve, from: time))
    }

    private func shift(to index: Int, in screen: Screen, tellsPage: Bool = true) -> Bool {
        let follows = screen.rustMovesList
        let offsets = follows ? [] : Screen.chain(container).compactMap { $0.kind.isScroll ? ($0, $0.scrollOffset, $0.sticksToBottom) : nil }
        guard moveHole(to: index, tellsPage: tellsPage) else { return false }
        if follows { screen.wakeHostedPage() } else { screen.relayout() }
        for (e, offset, sticks) in offsets {
            e.scrollOffset = offset
            e.sticksToBottom = sticks
        }
        return true
    }

    func revert(in screen: Screen) {
        if drag.hasMoved, reconcile(in: screen) { _ = shift(to: drag.from, in: screen, tellsPage: !isMovedByPage) }
    }

    func drop(at time: Double) -> Double {
        let at = position(at: time)
        land()
        settling = slide(from: at, to: slot.origin, Pace(slideCurve, from: time))
        return settling?.pace.curve.duration ?? 0
    }

    private func slide(from: CGPoint, to: CGPoint, _ pace: Pace) -> Slide? {
        from == to ? nil : Slide(from: CGPoint(x: from.x - to.x, y: from.y - to.y), pace: pace)
    }

    func slide(of row: Element, at time: Double) -> CGPoint {
        guard let (link, slide) = slides[ObjectIdentifier(row)], link === row.link else { return .zero }
        return slide.remaining(at: time)
    }

    func gapSlide(at time: Double) -> CGPoint { gapSliding?.remaining(at: time) ?? .zero }

    func cornersSlide(at time: Double) -> CGPoint { cornersSliding?.remaining(at: time) ?? .zero }

    func isMoving(at time: Double) -> Bool {
        func moves(_ slide: Slide?) -> Bool { slide.map { !$0.pace.isOver(at: time) } ?? false }
        return moves(settling) || moves(gapSliding) || moves(cornersSliding) || slides.values.contains { moves($0.1) }
    }
}

extension Screen {
    func rowMoves(_ e: Element) -> [ReorderMove.Action] {
        guard reorder == nil, let (loop, row) = e.reorderableRow, let index = loop.reorderIndex(of: row), let range = loop.movableRange(around: index, reach: 1) else { return [] }
        return ReorderMove.actions(from: index, in: range, horizontal: row.layoutChildren.first?.layoutParent?.rowLineIsHorizontal == true) { runtime.environment?.localized($0) }
    }

    public func moveRow(of e: Element, by offset: Int) {
        guard let (loop, row) = e.reorderableRow, let from = loop.reorderIndex(of: row) else { return }
        runtime.realize(loop, row: from + offset)
        guard let range = loop.movableRange(around: from, reach: 1), let to = ReorderMove.destination(from: from, by: offset, in: range), runtime.moveRow(loop, from: from, to: to) else { return }
        runtime.performMove(loop, from: from, to: to)
    }
}
