import CLoomHost
import Foundation
import LoomCore

extension Screen {
    func tabStop(after current: Element? = nil, back: Bool = false) -> Element? {
        #if LOOM_PORTABLE && !os(Android)
        let previous = current.flatMap { hostedPage?.handles([$0]).first?.id }
        guard var r = hostedPage?.observe([.string("tabStop"), .bool(!back), previous.map(Value.int) ?? .null]),
              let item = r.integer(8), item != .max, r.count() != nil, let id = r.integer(8) else { return nil }
        return runtime.projectedElement(instance: id)
        #else
        return LoomFocusTraversal.next(in: tabFields(keeping: current), after: current, forward: !back)
        #endif
    }

    var focusRing: (frame: CGRect, radius: CGFloat)? {
        guard focused != nil, var ring = runtime.pageSession?.handle?.observe([.string("tabRing")]), ring.count() != nil, let frame = ring.rect(), let radius = ring.double() else { return nil }
        return (frame, CGFloat(radius))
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
        guard focused != nil, hostHasFocus else { return nestedScreens.contains { $0.operate(name, modifiers: modifiers) } }
        #if LOOM_PORTABLE && !os(Android)
        guard let takes = hostedPage?.focusTakes(name) else { return true }
        if name != "escape", let host = hosting, host.parent.isBusy(host.element) {
            return takes || LoomFocusedControlKey.consumesWhenBusy(name)
        }
        if takes { rustKey(name, modifiers: modifiers, window: nil, reserved: true) }
        return takes
        #else
        guard let e = focused else { return false }
        return LoomFocusedControlKey.handle(name, on: e, isBusy: isBusy(e), clear: unfocus,
            activate: { press(e, modifiers, flipping: e.kind == .toggle ? e : nil) }, adjust: { step(e, by: $0) })
        #endif
    }
}
