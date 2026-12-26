#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomNavigation
import LoomRenderer
@_spi(LoomDesktop) import LoomUI

final class PresentedWindows: LoomWindowPresenter {
    private struct Shown {
        let host: HostWindow
        let floats: Bool
        var owner: LoomViewWindow?
    }

    static let shared = PresentedWindows()
    private weak var main: LoomViewWindow?
    private var runs = false
    private var waiting: [LoomPresentedWindow] = []
    private var shown: [ObjectIdentifier: Shown] = [:]
    private var owners: [LoomViewWindow] { [main].compactMap { $0 } + shown.values.filter { !$0.floats }.compactMap(\.host.presented) }
    private var keyOwner: LoomViewWindow? { owners.first(where: \.isKeyWindow) ?? shown.values.first { $0.host.presented?.isKeyWindow == true }?.owner }
    private var windows: [LoomViewWindow] { ([main] + shown.values.map(\.host.presented)).compactMap { $0 } }

    var hasKeyWindow: Bool { windows.contains(where: \.isKeyWindow) }

    func start(with stage: DesktopStage) {
        (main, runs) = (stage.window, true)
        Desktop.main.wasClosed = { [weak self] in self?.mainClosed() }
        if let window = main as? LoomPresentedWindow { prepare(Desktop.main, for: window) }
        loom_host_on_close { PresentedWindows.shared.allowsClosing(Desktop.windows[$0]) }
        let early = waiting
        waiting = []
        for window in early where window !== main { present(window) }
    }

    func end() {
        for window in shown.values.compactMap(\.host.presented) { withdraw(window) }
        (main, runs, waiting, Desktop.main.wasClosed) = (nil, false, [], nil)
    }

    func host(of window: LoomPresentedWindow) -> HostWindow? { window === main ? Desktop.main : shown[ObjectIdentifier(window)]?.host }

    func present(_ window: LoomPresentedWindow) {
        guard runs else {
            if !waiting.contains(where: { $0 === window }) { waiting.append(window) }
            return
        }
        guard host(of: window) == nil else { return }
        if !window.isBecomingKey { window.isKeyWindow = false }
        let size = window.frame.size, floats = !window.canBecomeKey
        do {
            let host = try Desktop.makeWindow { _ in
                let stage = try DesktopStage(window, title: window.title)
                stage.screen.paintsBackground = !floats && !window.isBorderless
                stage.show()
            }
            shown[ObjectIdentifier(window)] = Shown(host: host, floats: floats, owner: floats ? keyOwner : nil)
            host.wasClosed = { [weak self, weak host] in
                guard let self, let host, host === self.host(of: window) else { return }
                forget(window)
                window.closedBySystem()
                settle()
            }
            if floats { loom_host_float_window(host.id) }
            (host.movesByBackground, host.isBorderless) = (window.isBorderless && !window.isShownFullScreen, window.isBorderless)
            if window.isBorderless { loom_host_bare_window(host.id) }
            prepare(host, for: window)
            let frame = window.origin == .zero && !floats && !window.isBorderless ? .zero : window.frame
            host.open(window.title, size: size, at: WindowPlace(frame: frame, state: window.isShownFullScreen ? .fullScreen : .normal), minimumSize: nil)
        } catch {
            Log.warn("\(error)")
        }
    }

    private func prepare(_ host: HostWindow, for window: LoomPresentedWindow) {
        if window.limits != LoomWindowLimits() { Desktop.limit(host.id, window.limits) }
        if window.staysOnTop { Desktop.stayOnTop(host.id, true) }
    }

    func withdraw(_ window: LoomPresentedWindow) {
        waiting.removeAll { $0 === window }
        guard let host = host(of: window) else { return window.isKeyWindow = false }
        host.close()
        forget(window)
        guard host !== Desktop.main else { return }
        host.wasClosed = nil
        host.ended()
    }

    func hidesInTray(_ window: LoomPresentedWindow) -> Bool { window === main && loom_host_hide_in_tray() }

    func activate(_ window: LoomPresentedWindow) {
        guard let host = host(of: window) else { return }
        becameKey(window)
        host.whenOpen { loom_host_activate() }
    }

    func place(_ window: LoomPresentedWindow, _ frame: CGRect) {
        guard let host = host(of: window) else { return }
        loom_host_reframe_window(host.id, WindowPlace(frame: frame).hosted)
    }

    func setFullScreen(_ window: LoomPresentedWindow, _ full: Bool) { host(of: window)?.stage?.turn(fullScreen: full) }
    func setOnTop(_ window: LoomPresentedWindow, _ onTop: Bool) { if let host = host(of: window) { Desktop.stayOnTop(host.id, onTop) } }
    func limit(_ window: LoomPresentedWindow) { if let host = host(of: window) { Desktop.limit(host.id, window.limits) } }

    func drag(_ window: LoomPresentedWindow) {
        host(of: window)?.whenOpen {
            Desktop.drag()
            Desktop.signal()
        }
    }

    func becameKey(_ window: LoomViewWindow) {
        guard runs, window.canBecomeKey else { return }
        for other in windows where other !== window { other.isKeyWindow = false }
        window.isKeyWindow = true
    }

    func allowsClosing(_ host: HostWindow?) -> Bool {
        guard let window = host === Desktop.main ? main as? LoomPresentedWindow : host?.presented else { return true }
        window.close()
        settle()
        return !window.isVisible
    }

    private func mainClosed() {
        if let main {
            forget(main)
            (main as? LoomPresentedWindow)?.closedBySystem()
        }
        settle()
    }

    private func forget(_ window: LoomViewWindow) {
        let owner = shown.removeValue(forKey: ObjectIdentifier(window))?.owner
        if window === main { main = nil }
        if window.isKeyWindow, let owner { RenderWindows.redraw(owner) }
        window.isKeyWindow = false
    }

    func settle() {
        let owners = owners
        for (id, popUp) in shown where popUp.floats {
            let owner = popUp.owner ?? keyOwner ?? owners.first
            shown[id]?.owner = owner
            guard !owners.contains(where: { $0 === owner }), let window = popUp.host.presented else { continue }
            withdraw(window)
            window.closedBySystem()
        }
    }
}

extension HostWindow {
    var presented: LoomPresentedWindow? { stage?.window as? LoomPresentedWindow }
    func movedBySystem() { presented?.movedBySystem() }
}
#endif
