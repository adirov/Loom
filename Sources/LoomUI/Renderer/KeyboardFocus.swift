import CLoomHost
import Foundation
import LoomCore

enum KeyboardFocus {
    static func stops(at e: Element) -> Bool {
        !e.style.disabled && (Field.takes(e) || e.kind == .timePicker || e.isInteractive)
    }
}

extension Screen {
    func tabStops(keeping current: Element?, fieldsOnly: Bool = false) -> [Element] {
        LoomFocusTraversal.order(in: runtime, keeping: current) { !fieldsOnly && KeyboardFocus.stops(at: $0) }.filter { $0 === current || KeyboardFocus.stops(at: $0) }
    }

    var focusRing: (frame: CGRect, radius: CGFloat)? {
        guard let focused else { return nil }
        if drawsRustPage {
            guard var ring = runtime.pageSession?.handle?.observe([.string("tabRing")]), ring.count() != nil, let frame = ring.rect(), let radius = ring.double() else { return nil }
            return (frame, CGFloat(radius))
        }
        return LoomFocusTraversal.ring(around: focused, in: runtime) { self.stableWindow($0).bounds(CGRect(origin: .zero, size: $0.frame.size)) }
    }

    public func wantFirstField() {
        guard wantedFocus == nil, !holdsKeyboard else { return }
        if !asksRust { wakeHostedPage() }
        if runtime.hasPendingChanges || asksRust || !focusFirstField() { wantedFocus = (nil, false) }
        loom_host_redraw()
    }

    func focusFirstField() -> Bool {
        guard !holdsKeyboard else { return false }
        return meta("typeFocus")?.asString.map { focusField($0, selectAll: false, reveals: false) } == true || focusField(nil, selectAll: false, reveals: false)
    }

    public func cancelDrag() -> Bool { cancelTextDrag() || cancelReorder() || cancelToggle() }

    public func endsOwnStep() -> Bool { cancelDrag() || closeSwipes() || operate("escape") }

    func takesFocusedKey(_ name: String) -> Bool { focused.map { LoomFocusedControlKey.action(for: name, on: $0) != nil || $0.kind == .segments && ["left", "right"].contains(name) } == true }

    func operate(_ name: String, modifiers: UInt32 = 0) -> Bool {
        guard let e = focused, hostHasFocus else { return nestedScreens.contains { $0.operate(name, modifiers: modifiers) } }
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage { guard takesFocusedKey(name) else { return false }; if name == "escape" || !isBusy(e) { rustKey(name, modifiers: modifiers, window: nil) }; return true }
        #endif
        if e.kind == .segments, name == "left" || name == "right" {
            chooseSegment(e, right: name == "right")
            return true
        }
        let taken = LoomFocusedControlKey.handle(name, on: e, isBusy: isBusy(e), clear: unfocus, activate: { press(e, modifiers, flipping: e.kind == .toggle ? e : nil) }, adjust: { step(e, by: $0) })
        if taken { hideTooltips(); loom_host_redraw() }
        return taken
    }

    private func chooseSegment(_ e: Element, right: Bool) {
        hideTooltips()
        loom_host_redraw()
        let count = LoomSegmentOption.read(e.style.steps).count
        guard !e.style.disabled, !isBusy(e), count > 0 else { return }
        let forward = right != e.rightToLeft
        let shown = LoomSegmentSelection.index(of: currentValue(e.style), count: count, overlapping: e.style.overlapping)
        let next = shown.map { $0 + (forward ? 1 : -1) } ?? (forward ? 0 : count - 1)
        guard (0..<count).contains(next) else { return }
        if painter.scrollsTitles(e) { painter.strip(e).reveal(next) }
        pick(e, next)
    }
}
