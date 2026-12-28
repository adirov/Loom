import Foundation
import LoomCore

extension Screen {
    private static let tapAdvice = LoomElementReach.Advice(outside: "scroll to it with --scroll or choose a larger --size", clipped: "scroll to it with --scroll")

    public func hasElement(_ id: String) -> Bool {
        wakeForReading()
        return element(withId: id) != nil
    }

    public func reach(_ element: Element) -> LoomElementReach {
        LoomElementReach(element, in: CGRect(origin: .zero, size: size)) {
            self.window($0).bounds(CGRect(origin: .zero, size: $0.frame.size))
        }
    }

    private func reach(_ id: String, to act: String) throws -> LoomElementReach {
        wakeForReading()
        guard let found = element(withId: id) else { throw Failure("cannot \(act) #\(id): no element has this id") }
        return reach(found)
    }

    public func elementCut(_ id: String, scale: Double) throws -> LoomRasterPlan.Pixels {
        let reach = try reach(id, to: "save a picture of")
        guard let cut = LoomRasterPlan.cut(placement.bounds(reach.visibleFrame), from: top.viewport, scale: CGFloat(scale)) else {
            throw Failure("cannot save a picture of #\(id): \(reach.hiddenReason(Self.tapAdvice) ?? "it has no visible pixels")")
        }
        return cut
    }

    public func tapPoint(_ id: String) throws -> CGPoint {
        let reach = try reach(id, to: "tap")
        if let problem = reach.tapProblem(Self.tapAdvice, responds: Self.interactive) { throw Failure("cannot tap #\(id): \(problem)") }
        let shown = reach.visibleFrame, e = reach.element
        var p = CGPoint(x: shown.midX, y: shown.midY)
        if e.kind == .codeField, let local = inside(p, of: e), Self.codeCell(of: e, at: local) == nil {
            p = window(e).apply(CGPoint(x: local.x + LoomCodeCells.gap, y: local.y))
        }
        return placement.apply(p)
    }

    public func fill(_ id: String, _ text: String) -> Bool {
        wakeForReading()
        guard let found = runtime.root.descendant(id: id), Field.takes(found), !found.style.disabled else { return false }
        return runtime.write(.string(found.style.text + text), to: found)
    }

    public func scrollFirst(by distance: Double) {
        wakeForReading()
        var found: Element?
        runtime.root.forEachDescendant { if found == nil, $0.kind.isScroll { found = $0 } }
        guard let found, found.kind == .scroll else { return }
        found.scrollOffset.y = min(found.maxScrollOffset, max(0, found.scrollOffset.y + CGFloat(distance)))
        found.invalidateLayout()
    }
}
