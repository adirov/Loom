import CLoomHost
import Foundation
import LoomCore

extension Screen {
    func tabStops(keeping current: Element?, fieldsOnly: Bool = false) -> [Element] {
        func stops(_ e: Element) -> Bool { !e.style.disabled && (Field.takes(e) || e.kind == .timePicker || e.isInteractive) }
        return LoomFocusTraversal.order(in: runtime, keeping: current) { !fieldsOnly && stops($0) }.filter { $0 === current || stops($0) }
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

    func operate(_ name: String, modifiers: UInt32 = 0) -> Bool {
        guard let e = focused, hostHasFocus else { return nestedScreens.contains { $0.operate(name, modifiers: modifiers) } }
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage {
            guard let takes = hostedPage?.focusTakes(name) else { return true }
            if name != "escape", let host = hosting, host.parent.isBusy(host.element) {
                return takes || LoomFocusedControlKey.consumesWhenBusy(name)
            }
            if takes { rustKey(name, modifiers: modifiers, window: nil, reserved: true) }
            return takes
        }
        #endif
        let segment = e.kind == .segments && (name == "left" || name == "right")
        let taken = segment || LoomFocusedControlKey.handle(name, on: e, isBusy: isBusy(e), clear: unfocus,
            activate: { press(e, modifiers, flipping: e.kind == .toggle ? e : nil) }, adjust: { step(e, by: $0) })
        if taken { hideTooltips(); loom_host_redraw() }
        if segment { chooseSegment(e, right: name == "right") }
        return taken
    }

    private func chooseSegment(_ e: Element, right: Bool) {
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
