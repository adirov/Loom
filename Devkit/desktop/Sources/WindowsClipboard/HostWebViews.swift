#if os(Windows) && LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import HostInput
import PlatformServices
import PlatformWindows

public protocol HostWebPane: PlatformHost {
    var page: HostWebPage? { get set }
    var isDark: Bool { get }
    func pageTookFocus()
    func pageGaveFocus(back: Bool)
    func pageWasPressed(_ button: UInt32, at point: CGPoint)
    func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool
}

public final class HostWebViews: WindowsWebHost {
    public static var makePane: () -> HostWebPane? = { nil }
    fileprivate static var pages: [UInt32: HostWebPage] = [:]
    private static var lastID: UInt32 = 0
    private static let observes: Void = loom_web_observe({ id, navigation, kind, flags, url in
        HostWebViews.pages[id]?.allows(navigation, kind: kind, flags: flags, String(cString: url)) ?? false
    }, { id, key, modifiers in
        HostPageKeys.name(of: key).flatMap { HostWebViews.pages[id]?.keys.takes($0, modifiers: modifiers) } ?? false
    }, { id, kind, number, value, first, second in
        HostWebViews.pages[id]?.receive(kind, number, value, String(cString: first), String(cString: second))
    })
    private let folder: URL

    public init(folder: URL) { self.folder = folder }

    static var lastPage: HostWebPage? { pages[lastID] }
    public static var isAvailable: Bool { loom_web_available() }

    private func path(_ schemes: [String]) -> String {
        folder.appendingPathComponent((["pages"] + schemes).joined(separator: "-")).path.replacingOccurrences(of: "/", with: "\\")
    }

    public func open(_ options: WindowsWebOptions, client: WindowsWebPageClient) -> WindowsWebPage? {
        _ = Self.observes
        guard (try? FileManager.default.createDirectory(atPath: path(options.schemes), withIntermediateDirectories: true)) != nil else { return nil }
        Self.lastID &+= 1
        let id = Self.lastID, page = HostWebPage(id, client, pane: Self.makePane())
        Self.pages[id] = page
        guard loom_web_open(id, path(options.schemes), options.profile ?? "", options.schemes.joined(separator: " "), options.isPrivate, options.isInspectable, options.isTransparent) else {
            Self.pages[id] = nil
            return nil
        }
        for script in [HostPageKeys.script(channel: "window.chrome && window.chrome.webview")] + options.scripts { loom_web_add_script(id, script) }
        return HostWebHandle(page)
    }

    public func clearCache() {
        if FileManager.default.fileExists(atPath: path([])) { loom_web_clear_cache(path([])) }
    }
}

private final class HostWebHandle: WindowsWebPage {
    private let page: HostWebPage

    init(_ page: HostWebPage) { self.page = page }
    deinit { page.close() }

    var host: PlatformHost? { page.pane }
    func navigate(to url: String) { page.navigate(to: url) }
    func reload() { loom_web_reload(page.id) }
    func stop() { loom_web_stop(page.id) }
    func close() { page.close() }
    func call(_ method: String, _ parameters: String, completion: @escaping (String?) -> Void) { page.call(method, parameters, completion) }

    func setBackground(_ color: PlatformColor) {
        func byte(_ value: CGFloat) -> UInt8 { UInt8((min(max(value, 0), 1) * 255).rounded()) }
        let parts = color.components.count < 4 ? Array(repeating: color.components.first ?? 0, count: 3) : color.components
        loom_web_set_background(page.id, byte(parts[0]), byte(parts[1]), byte(parts[2]))
    }
}

public final class HostWebPage {
    private enum Event: UInt32 {
        case committed, completed, download, address, title, history, message, window, dialog, permission, resource, answer, closed, crashed, focused, left, pressed
    }

    private struct Place: Equatable {
        let window: UInt32
        let area: CGRect
        let clip: CGRect
        let width: CGFloat
        let covers: [CGRect]
        let isReachable: Bool
        let isDark: Bool
        var scale: CGFloat { width > 0 ? area.width / width : 1 }
    }

    let id: UInt32
    fileprivate private(set) var pane: HostWebPane?
    private weak var client: WindowsWebPageClient?
    private var calls: [UInt64: (String?) -> Void] = [:]
    private var lastCall: UInt64 = 0
    private var place: Place? {
        didSet {
            guard place != oldValue else { return }
            WindowsPlatform.onMain { [weak self] in
                guard let self, HostWebViews.pages[id] === self, shown != place else { return }
                settle(in: place.map { loom_window_handle($0.window) } ?? 0)
            }
        }
    }
    private var shown: Place?
    private(set) var hasFocus = false
    private var focusStep: Int32?
    private var isMovingFocus = false
    fileprivate lazy var keys = HostPageKeys { [weak self] in self?.pane?.pageOffersKey($0, modifiers: $1) ?? false }

    fileprivate init(_ id: UInt32, _ client: WindowsWebPageClient, pane: HostWebPane?) {
        (self.id, self.client, self.pane) = (id, client, pane)
        pane?.page = self
    }

    public func show(in window: UInt32, area: CGRect, clip: CGRect, under covers: [CGRect] = [], isReachable: Bool = true) {
        place = Place(window: window, area: area, clip: clip, width: pane?.bounds.width ?? 0, covers: covers, isReachable: isReachable, isDark: pane?.isDark ?? false)
    }
    public func hide() { place = nil }

    public func focus(step: Int32 = 0) { moveFocus(step) }
    public func unfocus() { moveFocus(nil) }

    private func moveFocus(_ step: Int32?) {
        focusStep = step
        guard !isMovingFocus else { return }
        isMovingFocus = true
        WindowsPlatform.onMain { [weak self] in
            guard let self else { return }
            isMovingFocus = false
            guard HostWebViews.pages[id] === self else { return }
            if let focusStep { loom_web_focus(id, focusStep) } else { loom_web_unfocus(id) }
        }
    }

    public func sizeChanged() { client?.receive(.resized) }
    public func windowChanged() { client?.receive(.window(pane?.hostWindow)) }

    private func press(_ button: UInt32, at point: CGPoint) {
        guard let shown else { return }
        let place = CGPoint(x: (shown.clip.minX - shown.area.minX + point.x) / shown.scale, y: (shown.clip.minY - shown.area.minY + point.y) / shown.scale)
        WindowsPlatform.onMain { [weak self] in self?.pane?.pageWasPressed(button, at: place) }
    }

    func settle(in window: UInt64) {
        shown = place
        guard let place, window != 0 else { return loom_web_hide(id) }
        loom_web_place_under(id, window, LoomWebArea(place.area), LoomWebArea(place.clip), Double(place.scale), place.covers.map(LoomWebArea.init), place.covers.count, place.isReachable, place.isDark)
    }

    fileprivate func allows(_ navigation: UInt64, kind: Int32, flags: UInt32, _ url: String) -> Bool {
        let kinds: [WindowsWebNavigation.Kind] = [.reload, .history, .newDocument]
        let request = WindowsWebNavigation(id: navigation, url: url, kind: kinds.indices.contains(Int(kind)) ? kinds[Int(kind)] : .newDocument,
                                           isUserInitiated: flags & 1 != 0, isRedirect: flags & 2 != 0, hasBody: flags & 4 != 0)
        return (flags & 8 != 0 ? client?.allowsFrame(request) : client?.allows(request)) ?? false
    }

    fileprivate func receive(_ kind: UInt32, _ number: UInt64, _ value: Int32, _ first: String, _ second: String) {
        guard let event = Event(rawValue: kind) else { return }
        let id = id
        switch event {
        case .committed: client?.receive(.committed(number))
        case .completed: client?.receive(.completed(number, status: value < 0 ? nil : value))
        case .download: client?.receive(.download(nil))
        case .address: client?.receive(.address(first))
        case .title: client?.receive(.title(first))
        case .history: client?.receive(.history(canGoBack: value != 0))
        case .message where keys.hears(first): break
        case .message: client?.receive(.message(first, source: second, isMainFrame: value != 0))
        case .window: client?.receive(.newWindow(first, isUserInitiated: value != 0))
        case .answer: calls.removeValue(forKey: number)?(value != 0 ? first : nil)
        case .closed: client?.receive(.closed)
        case .crashed:
            failPendingCalls()
            WindowsPlatform.onMain { [weak self] in self?.client?.receive(.crashed) }
        case .focused:
            hasFocus = value != 0
            if hasFocus { pane?.pageTookFocus() }
        case .left: pane?.pageGaveFocus(back: value != 0)
        case .pressed: press(UInt32(value), at: CGPoint(x: Int(Int32(truncatingIfNeeded: number >> 32)), y: Int(Int32(truncatingIfNeeded: number))))
        case .dialog:
            let kinds: [WindowsWebDialog] = [.alert, .confirm, .prompt, .leave]
            guard let client, kinds.indices.contains(Int(value)) else { return loom_web_answer(id, number, 0) }
            client.receive(.dialog(kinds[Int(value)], first) { loom_web_answer(id, number, $0 ? 1 : 0) })
        case .permission:
            guard let client else { return loom_web_answer(id, number, 0) }
            client.receive(.permission(value == 1 ? .microphone : value == 2 ? .camera : .other) { loom_web_answer(id, number, $0 == .allow ? 1 : $0 == .deny ? 0 : -1) })
        case .resource:
            guard let client else { return loom_web_answer(id, number, 0) }
            client.receive(.resource(first) { response in
                guard let response else { return loom_web_answer(id, number, 0) }
                let headers = response.headers.map { "\(HostWebPage.line($0)):\(HostWebPage.line($1))" }.joined(separator: "\n"), body = [UInt8](response.body)
                loom_web_respond_bytes(id, number, Int32(clamping: response.status), headers, body.isEmpty ? [0] : body, body.count)
            })
        }
    }

    private static func line(_ text: String) -> String { String(String.UnicodeScalarView(text.unicodeScalars.filter { $0.value >= 32 })) }

    fileprivate func navigate(to url: String) { loom_web_navigate(id, url) }

    private func failPendingCalls() {
        let pending = calls.values
        calls = [:]
        for completion in pending { completion(nil) }
    }

    fileprivate func call(_ method: String, _ parameters: String, _ completion: @escaping (String?) -> Void) {
        guard HostWebViews.pages[id] === self else { return completion(nil) }
        lastCall += 1
        calls[lastCall] = completion
        loom_web_call(id, lastCall, method, parameters)
    }

    fileprivate func close() {
        guard HostWebViews.pages[id] === self else { return }
        HostWebViews.pages[id] = nil
        loom_web_close(id)
        pane?.page = nil
        pane?.removeFromSuperview()
        failPendingCalls()
    }
}

private extension LoomWebArea {
    init(_ rect: CGRect) {
        let left = Int32(rect.minX.rounded()), top = Int32(rect.minY.rounded())
        self.init(x: left, y: top, width: Int32(rect.maxX.rounded()) - left, height: Int32(rect.maxY.rounded()) - top)
    }
}
#endif
