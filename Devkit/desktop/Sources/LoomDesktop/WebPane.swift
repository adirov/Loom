#if (os(Linux) || os(Windows)) && LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import LoomCore
import LoomNavigation
import LoomRenderer
@_spi(LoomDesktop) import LoomUI
import PlatformServices
#if os(Linux)
import LinuxPortal
#else
import WindowsClipboard
#endif
#if LOOM_SIGNAL_BRIDGE
import LoomSignalBridge
#endif

final class WebPane: LoomHostView, HostWebPane, PlacedPane, LoomFocusObserver {
    weak var page: HostWebPage?
    private var windowID: UInt32 = 0
    private weak var list: DocumentMenu?

    func place(_ frame: CGRect, clip: CGRect, in window: UInt32) {
        windowID = window
        page?.show(in: window, area: frame, clip: clip)
    }
    func unplace() { page?.hide() }
    #if os(Windows)
    func pageWasPressed(_ button: UInt32, at point: CGPoint) {
        if let window { DesktopStage.announcePress(button, at: convert(point, to: nil), in: window) }
    }
    #endif
    func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool {
        guard let host = Desktop.windows[windowID], let stage = host.stage else { return false }
        defer { RunLoopAlarm.follow() }
        return host.perform { stage.takesKey(name, modifiers: modifiers) }
    }

    func takeFocus(step: Int32) {
        window?.makeFirstResponder(self)
        page?.focus(step: step)
    }

    func focusChanged(_ focused: Bool) { if focused { page?.focus() } else { page?.unfocus() } }
    func pageTookFocus() { window?.makeFirstResponder(self) }
    func pageGaveFocus(back: Bool) {
        guard window?.focusTarget === self else { return }
        window?.makeFirstResponder(nil)
        Desktop.screen?.key("tab", modifiers: back ? 1 : 0)
    }

    override func frameSizeDidChange(from previous: CGSize) {
        super.frameSizeDidChange(from: previous)
        page?.sizeChanged()
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        page?.windowChanged()
    }

    #if !LOOM_SIGNAL_BRIDGE
    private func view(_ host: PlatformHost?) -> LoomHostView? { host as? LoomHostView }

    var exposedBounds: CGRect {
        sequence(first: self as LoomHostView) { $0.superview }.reduce(bounds) { shown, view in
            view.masksToBounds ? shown.intersection(convert(view.bounds, from: view)) : shown
        }
    }
    var isConcealed: Bool { isHiddenOrHasHiddenAncestor }
    var hostWindow: PlatformWindow? { window as? PlatformWindow }
    var parentHost: PlatformHost? { superview as? PlatformHost }
    var subhosts: [PlatformHost] { subviews.compactMap { $0 as? PlatformHost } }
    var compositingSurface: PlatformSurface? { nil }
    func isWithin(_ ancestor: PlatformHost) -> Bool { view(ancestor).map { isDescendant(of: $0) } ?? false }
    func point(_ point: CGPoint, toHost target: PlatformHost?) -> CGPoint { convert(point, to: view(target)) }
    func point(_ point: CGPoint, fromHost source: PlatformHost?) -> CGPoint { convert(point, from: view(source)) }
    func rect(_ rect: CGRect, toHost target: PlatformHost?) -> CGRect { convert(rect, to: view(target)) }
    func rect(_ rect: CGRect, fromHost source: PlatformHost?) -> CGRect { convert(rect, from: view(source)) }
    func attachSlot(_ slot: PlatformHost, below sibling: PlatformHost?) {
        if let slot = view(slot) { addSubview(slot, positioned: sibling == nil ? .above : .below, relativeTo: view(sibling)) }
    }
    func deliver(_ event: PlatformInputEvent) {}

    func observeLayout(_ changed: @escaping () -> Void) -> PlatformObservation {
        let token = NotificationCenter.default.observe(LoomHostView.frameDidChangeNotification, of: self, changed)
        return PlatformBlockObservation { NotificationCenter.default.removeObserver(token) }
    }
    #endif
}

#if os(Linux)
extension WebPane {
    private var opener: Screen? { Desktop.windows[windowID]?.stage.map { $0.embeddedScreens.first ?? $0.screen } }
    var isDark: Bool { opener?.type.palette.isDark ?? false }
    var pasteTitle: String { LoomEditCommand.paste.title { opener?.localized($0) } }

    func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void) {
        let commands = ["cut": LoomEditCommand.cut, "copy": .copy, "paste": .paste, "selectAll": .selectAll, "copyLink": .copyLink]
        let rows = options.enumerated().map { index, option in
            Value.record(["id": .int(index), "title": .string(option.command.flatMap { commands[$0]?.title { opener?.localized($0) } } ?? option.title), "enabled": .bool(option.isEnabled), "header": .bool(option.isHeader), "checked": .bool(option.isChecked)])
        }
        list = window.flatMap { window in
            let area = area.map { convert($0, to: nil) } ?? CGRect(origin: window.mouseLocationOutsideOfEventStream, size: .zero)
            return opener.flatMap { opener in Desktop.windows[windowID]?.perform { DocumentMenu.show(rows, from: opener, over: self, at: DocumentMenu.Place(covering: area), DocumentMenu.Answers(picked: { chosen($0?.asInt) })) } }
        }
        if list == nil { chosen(nil) }
    }

    func withdrawOptions() { list?.close() }
}

extension WebPane: PaintedPane {
    var text: PaneText? {
        guard let page, let field = page.field else { return nil }
        func ink(_ parts: [Double]) -> Ink { Ink(parts[0], parts[1], parts[2], parts[3]) }
        return PaneText(caret: field.caret, fontSize: field.fontSize, ink: ink(field.ink), paper: ink(field.paper), isSecret: field.isSecret, composed: page.composed)
    }
    func edit(_ change: PaneEdit) {
        switch change {
        case let .insert(text): page?.commit(text)
        case let .paste(text): page?.commit(text, as: "insert")
        case let .compose(text): page?.compose(text)
        }
    }
    var picture: UInt32? { page?.picture }
    var cursor: UInt32 { page?.cursor ?? 0 }
    func mouse(_ kind: UInt32, at point: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) { page?.mouse(kind, at: point, button: button, clicks: clicks, modifiers: modifiers) }
    func scroll(at point: CGPoint, dx: Double, dy: Double, modifiers: UInt32) -> Bool { page?.scroll(at: point, dx: dx, dy: dy, modifiers: modifiers) == true }
}
#endif
#endif
