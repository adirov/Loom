import CLoomHost
import Foundation
import LoomCore

extension Screen {
    private static func unit(_ e: Element) -> CGFloat { LoomToggleDrag.unit(e.layerFrame.size) }

    func liftToggle(_ e: Element, _ p: CGPoint) -> Bool {
        let found = e.kind == .toggle ? e : hit(p, { $0.kind == .toggle && !$0.style.disabled })?.element
        guard let toggle = found, !toggle.style.disabled, painter.below(e, toggle), let local = inside(p, of: toggle) else { return false }
        painter.toggleDrag = LoomToggleDrag.Session(element: toggle, at: local, shown: isOn(toggle), value: currentValue(toggle.style) != 0)
        return true
    }

    func dragToggle(_ p: CGPoint) {
        guard let e = painter.toggleDrag?.element, let local = inside(p, of: e) else { return }
        if painter.toggleDrag?.move(to: local, unit: Self.unit(e)) == true { loom_host_redraw() }
    }

    @discardableResult
    func dropToggle() -> Bool {
        defer { painter.toggleDrag = nil }
        return painter.toggleDrag?.element != nil
    }

    func cancelToggle() -> Bool {
        var cancelled = false
        for child in nested.values where child.cancelToggle() { cancelled = true }
        guard let held = painter.toggleDrag?.element else {
            painter.toggleDrag = nil
            return cancelled
        }
        if drawsRustPage { hostedPointer([[.int(7)]], at: .zero, modifiers: 0) }
        painter.toggleDrag = nil
        painter.look(held).slide = nil
        painter.pressed = nil
        endPress()
        loom_host_redraw()
        return true
    }

    func releaseToggle(_ p: CGPoint, modifiers: UInt32) -> Bool {
        let drag = painter.toggleDrag
        dropToggle()
        guard let drag, drag.motion.isDragged else { return false }
        let pressed = painter.pressed
        painter.pressed = nil
        guard !drawsRustPage, let e = pressed,
              let toggle = drag.element,
              case let .turn(side) = drag.release(in: e, value: currentValue(toggle.style) != 0,
                                                  isBusy: isBusy(e) || isBusy(toggle),
                                                  isAttached: { LoomLazyAnchor.isAttached($0, in: runtime) },
                                                  isBelow: painter.below(e, toggle)) else { return true }
        press(e, modifiers, flipping: toggle.style.disabled ? nil : toggle, to: side)
        return true
    }

    func press(_ e: Element, _ modifiers: UInt32 = 0, flipping toggle: Element?, to side: Bool? = nil) {
        let center = CGPoint(x: e.frame.width / 2, y: e.frame.height / 2)
        activate(e, center, window(e).apply(center), modifiers, flipping: toggle, to: side)
    }

    func isOn(_ toggle: Element) -> Bool { (drawsRustPage ? rustSide(of: toggle) : painter.toggleChoice(toggle)) ?? (currentValue(toggle.style) != 0) }

    func activate(_ e: Element, _ local: CGPoint, _ p: CGPoint, _ modifiers: UInt32, flipping toggle: Element?, to side: Bool? = nil) {
        guard let toggle else { return activate(e, local, p, modifiers) }
        let side = side ?? !isOn(toggle), isKept = toggle.style.binding == nil && LoomToggleChoice.isKept(by: toggle, in: e)
        activate(e, local, p, modifiers, turning: side)
        if isKept, drawsRustPage { _ = rustSide(of: toggle, turnedTo: side) } else if isKept { painter.toggleChoices[ObjectIdentifier(toggle)] = LoomToggleChoice(toggle, side: side) }
    }
}
