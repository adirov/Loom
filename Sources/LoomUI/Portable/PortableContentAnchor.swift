import Foundation
import LoomCore
#if LOOM_PORTABLE
import LoomNavigation
#else
import AppKit
#endif

public protocol InteractionContentViewProtocol: AnyObject {
    func contentInteractionView(for stableId: AnyHashable, animateIn: Bool) -> LoomPlatformView?
    func contentInteractionAnchor(for stableId: AnyHashable, animateIn: Bool) -> InteractionContentAnchor?
    func interactionControllerDidFinishAnimation(interactive: Bool, for stableId: AnyHashable)
}

public extension InteractionContentViewProtocol {
    func contentInteractionView(for stableId: AnyHashable, animateIn: Bool) -> LoomPlatformView? { nil }

    func contentInteractionAnchor(for stableId: AnyHashable, animateIn: Bool) -> InteractionContentAnchor? {
        contentInteractionView(for: stableId, animateIn: animateIn).map(InteractionContentAnchor.init(view:))
    }
}

public struct InteractionContentAnchor {
    public struct Region {
        public let view: LoomPlatformView
        public let rect: CGRect

        public init(view: LoomPlatformView, rect: CGRect) {
            self.view = view
            self.rect = rect
        }

        public init(host: LoomHost, rect: CGRect) {
            #if LOOM_PORTABLE
            self.init(view: host.hostView ?? LoomPlatformView(), rect: rect)
            #else
            self.init(view: host as! NSView, rect: rect)
            #endif
        }
    }

    public struct Resolved {
        public let screenFrame: CGRect
        fileprivate let view: LoomPlatformView
        fileprivate let region: CGRect?

        public func frame(in target: LoomPlatformView) -> CGRect? {
            InteractionContentAnchor.frame(in: target.window) { window in
                #if LOOM_PORTABLE
                target.convert(CGRect(origin: window.convertPoint(fromScreen: screenFrame.origin), size: screenFrame.size), from: nil)
                #else
                target.convert(window.convertFromScreen(screenFrame), from: nil)
                #endif
            }
        }

        public func snapshotView() -> LoomPlatformView? {
            #if LOOM_PORTABLE
            let area = region ?? view.bounds, snapshot = LoomHostView(frame: CGRect(origin: .zero, size: area.size))
            snapshot.layer?.contents = picture(in: area)
            return snapshot
            #else
            guard let region else { return view.copy() as? NSView }
            let snapshot = NSView(frame: NSRect(origin: .zero, size: region.size))
            snapshot.wantsLayer = true
            snapshot.layer?.contents = LoomModalMorph.controlImage(view, rect: region)
            return snapshot
            #endif
        }

        public func transitionImage() -> LoomImage? {
            #if LOOM_PORTABLE
            let area = region ?? view.bounds
            return picture(in: area).map { LoomImage($0, size: area.size) }
            #else
            if let region {
                return LoomModalMorph.controlImage(view, rect: region).map { LoomImage($0, size: region.size) }
            }
            guard let snapshot = snapshotView() else { return nil }
            return LoomModalMorph.picture(snapshot.layer?.contents).map { LoomImage($0, size: snapshot.frame.size) }
            #endif
        }

        #if LOOM_PORTABLE
        private func picture(in area: CGRect) -> LoomPixelImage? {
            region == nil && (view as? LoomInteractionView)?.capturesSnapshot == false ? nil : view.picture(in: area)
        }
        #endif
    }

    private let source: () -> (view: LoomPlatformView, region: CGRect?)?

    public init(view: LoomPlatformView) {
        source = { [weak view] in view.map { ($0, nil) } }
    }

    public init(host: LoomHost) {
        #if LOOM_PORTABLE
        self.init(view: host.hostView ?? LoomPlatformView())
        #else
        self.init(view: host as! NSView)
        #endif
    }

    public init(region: @escaping () -> Region?) {
        source = { region().map { ($0.view, $0.rect) } }
    }

    public func child(_ index: Int) -> InteractionContentAnchor? {
        source().flatMap { Self.child(index, in: $0.view.subviews) }.map(Self.init(view:))
    }

    public var isAttached: Bool { source()?.view.window != nil }

    public func resolve() -> Resolved? {
        guard let source = source(), let screenFrame = Self.resolve(in: source.view.window, rect: source.region ?? source.view.bounds, convert: { window, rect in
            #if LOOM_PORTABLE
            let shown = source.view.convert(rect, to: nil)
            return CGRect(origin: window.convertPoint(toScreen: shown.origin), size: shown.size)
            #else
            window.convertToScreen(source.view.convert(rect, to: nil))
            #endif
        }) else { return nil }
        return Resolved(screenFrame: screenFrame, view: source.view, region: source.region)
    }
}
