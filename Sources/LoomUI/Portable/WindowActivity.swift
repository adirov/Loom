import Foundation
import LoomCore

public enum LoomWindowChange {
    case attachment(LoomPlatformWindow?)
    case backingProperties(LoomPlatformWindow)
}

public enum LoomLiveResizeEvent {
    case began
    case ended
}

extension LoomView {
    func notifyWindowAttachment() { windowAttachment &+= 1; onWindowChange?(.attachment(window)) }

    func notifyWindowBackingChange() {
        if let window { onWindowChange?(.backingProperties(window)) }
    }

    func notifyLiveResize(_ resizing: Bool) { onLiveResize?(resizing ? .began : .ended) }
}

final class LoomWindowActivityObserver<Window: AnyObject, View: AnyObject> {
    enum Change {
        case key, main, display, application, occlusion

        var affectsGlass: Bool { self == .key || self == .main || self == .display }
    }

    private let registry: LoomWindowViewRegistry<Window, View>
    private let center: NotificationCenter
    private let changes: [Notification.Name: Change]
    private let deliver: (View, Change) -> Void
    private var observers: [NSObjectProtocol] = []

    init(center: NotificationCenter = .default, windowOfView: @escaping (View) -> Window?,
         changes: [Notification.Name: Change], deliver: @escaping (View, Change) -> Void) {
        self.center = center
        registry = LoomWindowViewRegistry(windowOfView: windowOfView)
        self.changes = changes
        self.deliver = deliver
    }

    deinit {
        for observer in observers { center.removeObserver(observer) }
    }

    func follow(_ window: Window?, insteadOf previous: Window?, for view: View) -> Bool {
        guard previous !== window else { return false }
        if let previous { detach(view, from: previous) }
        if let window { attach(view, to: window) }
        return true
    }

    func attach(_ view: View, to window: Window) {
        if observers.isEmpty {
            for (name, change) in changes {
                observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                    self?.notify(change, object: note.object)
                })
            }
        }
        registry.attach(view, to: window)
    }

    func detach(_ view: View, from window: Window) {
        registry.detach(view, from: window)
    }

    func attachedViewCount(in window: Window) -> Int {
        registry.attachedViewCount(in: window)
    }

    private func notify(_ change: Change, object: Any?) {
        let views: [View]
        if change == .application {
            views = registry.allViews()
        } else {
            guard let window = object as? Window else { return }
            views = registry.views(of: window)
        }
        for view in views { deliver(view, change) }
    }
}
