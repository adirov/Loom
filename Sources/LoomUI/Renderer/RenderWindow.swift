import CLoomHost
import Foundation
import LoomCore
import LoomGeometry
#if LOOM_PORTABLE
import LoomNavigation
import LoomUI
#endif

public struct RenderedField {
    public var session: UInt32
    public var isOffered = false
    public var text = ""
    public var isSecret = false
    public var anchor: UInt32 = 0
    public var caret: UInt32 = 0
    public var marked: Range<UInt32>?
    public var frame = CGRect.zero
    public var opensKeyboard: Bool?

    public init(session: UInt32, isOffered: Bool = false, text: String = "", isSecret: Bool = false, anchor: UInt32 = 0, caret: UInt32 = 0, marked: Range<UInt32>? = nil, frame: CGRect = CGRect(), opensKeyboard: Bool? = nil) {
        (self.session, self.text, self.isSecret, self.anchor, self.caret, self.marked) = (session, text, isSecret, anchor, caret, marked)
        (self.isOffered, self.frame, self.opensKeyboard) = (isOffered, frame, opensKeyboard)
    }
}

public protocol LoomRenderWindow: AnyObject {
    var id: UInt32 { get }
    var screen: Screen? { get }
    var shown: [Screen] { get }
    var stage: DesktopStage? { get }
    var isActive: Bool { get }
    var isOccluded: Bool { get }
    var isFullScreen: Bool? { get }
    var visibleScreenFrame: CGRect? { get }
    var pointer: PointerCapture { get }
    var frameScreen: LoomFrameScreen? { get }
    var announcements: Announcements { get set }
    var interfaceScale: CGFloat { get }

    func perform<T>(_ work: () throws -> T) rethrows -> T
    func retitle(_ title: String)
    func redraw()
    func wake(after seconds: Double)
    func pace(_ seconds: Double)
    func shield(_ isShielded: Bool)
    func signal()
    func setFullScreen(_ wanted: Bool?)
    func show(cursor: UInt32)
    func hold(cursor: UInt32?)
    func publish(_ field: RenderedField)
    func offerSelection(_ text: String)
    func pasteSelection()
    func copy(_ text: String)
    func dragText(_ text: String)
    func paste()
    func open(link: String)
    func dragFiles(_ paths: [String], from screen: Screen, picture: () -> (FlightPicture, CGRect)?) -> Bool
}

public extension LoomRenderWindow {
    var isActive: Bool { loom_host_active() }
    var isOccluded: Bool { loom_window_hidden(id) }
    var isFullScreen: Bool? { nil }
    var visibleScreenFrame: CGRect? { nil }
    var pointer: PointerCapture { .system }
    var frameScreen: LoomFrameScreen? { nil }
    var interfaceScale: CGFloat { 1 }
    internal func grid(density: CGFloat) -> LoomInterfaceScale { LoomInterfaceScale(factor: interfaceScale, density: density) }

    func redraw() { CLoomHost.loom_host_redraw() }
    func wake(after seconds: Double) { loom_host_wake(seconds) }
    func pace(_ seconds: Double) { loom_host_pace(seconds) }
    func shield(_ isShielded: Bool) { loom_host_shield(isShielded) }
    func signal() { loom_host_signal() }
    func setFullScreen(_ wanted: Bool?) { perform { loom_host_full_screen(wanted.map { $0 ? 1 : 0 } ?? 2) } }
    func show(cursor: UInt32) { loom_cursor(cursor) }
    func hold(cursor: UInt32?) { if let cursor { loom_cursor_hold(cursor) } else { loom_cursor_release() } }
    func offerSelection(_ text: String) { loom_host_select(text) }
    func pasteSelection() { loom_host_paste_selection() }
    func copy(_ text: String) { loom_host_copy(text) }
    func dragText(_ text: String) { _ = loom_host_drag_text(text) }
    func paste() { loom_host_paste() }
    func open(link: String) { loom_host_open_url(link) }

    func publish(_ field: RenderedField) {
        loom_host_keyboard(field.session, field.opensKeyboard != nil, field.opensKeyboard == true)
        if field.isOffered { return loom_host_offer_field(field.session) }
        loom_host_field(field.session, field.text, field.isSecret, field.anchor, field.caret, field.marked?.lowerBound ?? .max, field.marked?.upperBound ?? .max,
                        Float(field.frame.minX), Float(field.frame.minY), Float(field.frame.width), Float(field.frame.height))
    }
}

public enum RenderWindows {
    private final class Unopened: LoomRenderWindow {
        let id: UInt32 = 0
        var screen: Screen? { nil }
        var shown: [Screen] { [] }
        var stage: DesktopStage? { nil }
        var announcements = Announcements()

        func perform<T>(_ work: () throws -> T) rethrows -> T { try work() }
        func retitle(_ title: String) {}
        func dragFiles(_ paths: [String], from screen: Screen, picture: () -> (FlightPicture, CGRect)?) -> Bool { false }
    }

    public static var all: [LoomRenderWindow] = []
    public static var current: LoomRenderWindow = Unopened()
    public static var drawsFrames = false
    public static var ahead = 0.0
    public static var parts: [UInt32: [UInt32: (Double) -> Double?]] = [:]
    static var isAppActive: () -> Bool = loom_app_active
    static var isActive: Bool { all.count > 1 ? isAppActive() : Screen.isWindowActive() }
    private static var wasActive = false

    public static func followFocus() {
        let isActive = isActive
        if isActive, !wasActive { all.filter { $0 !== current }.forEach { window in window.perform { window.redraw() } } }
        wasActive = isActive
    }

    static func holding(_ screen: Screen) -> LoomRenderWindow { all.first { $0.shown.contains { $0 === screen } } ?? current }
}

#if LOOM_PORTABLE
public extension LoomRenderWindow {
    func whenOpen(_ work: () -> Void) {
        perform { if loom_host_select_window(id) == id { work() } }
    }
}

extension RenderWindows {
    public static func redraw(_ window: LoomHostWindow) {
        if let host = all.first(where: { $0.stage?.window === window }) {
            loom_host_redraw_window(host.id)
        } else if (window as? LoomViewWindow)?.system != nil {
            redraw()
        }
    }

    public static func redraw() {
        guard all.count > 1 else { return loom_host_redraw() }
        for window in all { window.whenOpen { loom_host_redraw() } }
    }
}

extension Screen {
    func redraw() {
        if let window = hostingView?.window { RenderWindows.redraw(window) } else { loom_host_redraw() }
    }
}
#else
extension Screen {
    func redraw() { loom_host_redraw() }
}
#endif

func loom_host_redraw() { RenderWindows.current.redraw() }
