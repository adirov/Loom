#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCore
import LoomNavigation
import LoomRenderer
@_spi(LoomDesktop) import LoomUI

final class PresentedWindows: LoomWindowPresenter {
    static let shared = PresentedWindows()
    private weak var main: LoomViewWindow?
    private var runs = false
    private var waiting: [LoomPresentedWindow] = []
    private var shown: [ObjectIdentifier: HostWindow] = [:]
    private var framePictures: [UInt32: [(LoomPixelImage?) -> Void]] = [:]
    private var owners: [LoomViewWindow] { [main].compactMap { $0 } + shown.values.filter { !$0.floats }.compactMap(\.presented) }
    private var opener: LoomViewWindow? { owners.first(where: \.isKeyWindow) ?? shown.values.first { $0.presented?.isKeyWindow == true }?.owner ?? owners.first }
    private var windows: [LoomViewWindow] { ([main] + shown.values.map(\.presented)).compactMap { $0 } }

    var hasKeyWindow: Bool { windows.contains(where: \.isKeyWindow) }
    var supportsOnTop: Bool { loom_host_can_stay_on_top() }

    func start(with stage: DesktopStage) {
        (main, runs) = (stage.window, true)
        Desktop.main.wasClosed = { [weak self] in self?.mainClosed() }
        LoomWindowScale.shared.show = { Desktop.percent = $0 }
        if let window = main as? LoomPresentedWindow { prepare(Desktop.main, for: window) }
        loom_host_on_close { PresentedWindows.shared.allowsClosing(Desktop.windows[$0]) }
        loom_host_on_frame_picture { PresentedWindows.shared.handed($0, width: Int($1), height: Int($2), pixels: $3) }
        let early = waiting
        waiting = []
        for window in early where window !== main { present(window) }
    }

    func end() {
        for window in shown.values.compactMap(\.presented) { withdraw(window) }
        (main, runs, waiting, Desktop.main.wasClosed, LoomWindowScale.shared.show) = (nil, false, [], nil, nil)
    }

    func host(of window: LoomViewWindow) -> HostWindow? { window === main ? Desktop.main : shown[ObjectIdentifier(window)] }

    func present(_ window: LoomPresentedWindow) {
        guard runs else {
            if !waiting.contains(where: { $0 === window }) { waiting.append(window) }
            return
        }
        guard host(of: window) == nil else { return }
        if !window.isBecomingKey { window.isKeyWindow = false }
        let floats = !window.canBecomeKey, opener = opener, from = opener.flatMap(host) ?? Desktop.main
        do {
            let host = try Desktop.makeWindow { _ in
                let stage = try DesktopStage(window, title: window.title)
                stage.screen.paintsBackground = !floats && !window.isBorderless
                stage.show()
            }
            shown[ObjectIdentifier(window)] = host
            (host.floats, host.owner) = (floats, floats ? opener : nil)
            host.wasClosed = { [weak self, weak host] in
                guard let self, let host, host === self.host(of: window) else { return }
                forget(window)
                window.closedBySystem()
                settle()
            }
            if floats { loom_host_float_window(host.id) }
            (host.movesByBackground, host.isBorderless) = (window.isBorderless && !window.isShownFullScreen, window.isBorderless)
            if window.isBorderless { loom_host_bare_window(host.id) } else if floats { host.interfaceScale = from.interfaceScale }
            host.workArea = from.workArea
            prepare(host, for: window)
            host.open(window.title, size: window.frame.size, at: WindowPlace(frame: .zero, state: window.isShownFullScreen ? .fullScreen : .normal), minimumSize: nil)
            if window.origin != .zero || floats || window.isBorderless { place(window, window.frame) }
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

    func lastFrame(of window: LoomPresentedWindow, _ done: @escaping (LoomPixelImage?) -> Void) {
        guard let host = host(of: window), host.perform({ loom_host_ask_frame_picture() }) else { return done(nil) }
        framePictures[host.id, default: []].append(done)
    }

    private func handed(_ id: UInt32, width: Int, height: Int, pixels: UnsafePointer<UInt8>?) {
        let image = pixels.flatMap { LoomPixelImage(width: width, height: height, bytesPerRow: width * 4, pixels: Array(UnsafeBufferPointer(start: $0, count: width * height * 4))) }
        framePictures.removeValue(forKey: id)?.forEach { $0(image) }
    }

    func hidesInTray(_ window: LoomPresentedWindow) -> Bool { window === main && loom_host_hide_in_tray() }

    func activate(_ window: LoomPresentedWindow) {
        guard let host = host(of: window) else { return }
        becameKey(window)
        loom_host_activate_window(host.id)
    }

    func place(_ window: LoomPresentedWindow, _ frame: CGRect) {
        if let host = host(of: window) { Desktop.reframeWindow(host.id, WindowPlace(frame: frame).hosted) }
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
        for popUp in shown.values where popUp.floats {
            popUp.owner = popUp.owner ?? opener
            guard !owners.contains(where: { $0 === popUp.owner }), let window = popUp.presented else { continue }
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
