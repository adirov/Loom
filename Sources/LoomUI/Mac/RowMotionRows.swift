import Foundation
import LoomCore
import LoomCoreAnimationCA

extension Element {
    var rowMotionOrigin: CGFloat { contentInsetTop + contentLead - scrollPosition }
}

extension LoomView: LoomRowMotionHost {
    func captureLayers(of element: Element, in batch: [ObjectIdentifier: [CALayer]]? = nil) -> [CALayer]? {
        guard let page = rustPage, page.isLive else { return nil }
        return (batch ?? page.layers(of: [element]))[ObjectIdentifier(element)] ?? page.layers(id: element.style.id)
    }

    public func rowImage(of layers: [CALayer], in frame: CGRect, relativeTo root: CALayer) -> CGImage? {
        LoomLayerSnapshot.image(of: layers, in: frame, relativeTo: root, scale: root.contentsScale)
    }
}

public extension LoomRowMotion {
    func begin(view: LoomView?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], rows: () -> [AnyHashable: Element]) {
        begin(view: view, removing: removing, reshaping: reshaping) { view, root in
            Self.targets(rows, in: view, root: root, presented: true, keys: reshaping.isEmpty ? removing : nil)
        }
    }

    func end(_ motion: LoomRowMotionPlan, view: LoomView?, rows: () -> [AnyHashable: Element]) {
        end(motion, view: view) { view, root in
            Self.targets(rows, in: view, root: root, presented: false, keys: motion.resizes ? nil : motion.fadeIn.union(motion.enterOffset.keys),
                         slide: motion.slides && !motion.resizes && !motion.follows)
        }
    }

    package static func cancelEntrance(of element: Element, in view: LoomView) {
        cancelEntrance(of: element, in: view, shownBy: view.captureLayers(of: element))
    }

    private static func targets(_ rows: () -> [AnyHashable: Element], in view: LoomView, root: CALayer, presented: Bool, keys: @autoclosure () -> Set<AnyHashable>?, slide: Bool = true) -> [AnyHashable: Target] {
        var targets: [AnyHashable: Target] = [:]
        var wanted: Set<AnyHashable>?
        if view.rustDeferredLayout, slide, let scroll = view.firstScroll(), scroll.anchorsBottom,
           var content = drawnTarget(of: scroll, view: view, root: root, presented: presented, shownBy: view.scrollContentLayers(of: scroll)) {
            (wanted, content.holdsRows) = (keys(), true)
            content.movesTogether = presented && wanted?.isEmpty == true && !content.layers.contains { $0.animation(forKey: positionKey) != nil }
            let origin = scroll.rowMotionOrigin
            content.frame.origin.y += origin
            if !presented, !view.rowPinFollowers.isEmpty {
                content.followSlide = { slide in
                    for follower in view.rowPinFollowers { follower.view?.plugin(LoomRowPins.self)?.followRows(slide, at: origin) }
                }
            }
            targets[ObjectIdentifier(scroll)] = content
        }
        if wanted?.isEmpty == true { return targets }
        let selected = wanted.map { keys in rows().filter { keys.contains($0.key) } } ?? rows()
        let shown = view.rustPage?.layers(of: Array(selected.values))
        for (key, element) in selected where !LoomRowMotionRuntimePlan.isRowLifted(element, isLifted: view.isLifted) {
            targets[key] = drawnTarget(of: element, view: view, root: root, presented: presented, shownBy: view.captureLayers(of: element, in: shown))
        }
        return targets
    }
}

public extension LoomLayerSnapshot {
    @_disfavoredOverload static func image(of layer: LoomHostLayer, native: (scale: CGFloat, space: CGColorSpace)? = nil) -> CGImage? {
        layer.appKitLayer.flatMap { image(of: $0, native: native) }
    }
}

public extension LoomView {
    func isLifted(_ element: Element) -> Bool { unprojectedFrame(of: element) != nil }
    func setPointerCursor(_ name: ((CGPoint) -> String?)?) { pointerCursor = name.map { find in { find($0).flatMap(LoomHostCursor.named) } } }
    func releaseRowPins(_ policy: LoomRowMotionPolicy?) { releaseRowPins(duration: policy?.duration ?? 0, timing: policy?.timing ?? CAMediaTimingFunction(name: .easeOut)) }
}
