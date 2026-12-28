import Foundation
import LoomCore
import LoomCoreAnimationCA

public extension LoomRowMotion {
    func begin(view: LoomView?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], rows: () -> [AnyHashable: Element]) {
        begin(view: view, removing: removing, reshaping: reshaping, targets: { view, root in Self.targets(rows, in: view, root: root, presented: true) })
    }

    func end(_ motion: LoomRowMotionPlan, view: LoomView?, rows: () -> [AnyHashable: Element]) {
        end(motion, view: view, targets: { view, root in Self.targets(rows, in: view, root: root, presented: false, slide: motion.slides && !motion.resizes && !motion.follows) })
    }

    package static func cancelEntrance(of element: Element, in view: LoomView) {
        cancelEntrance(of: element, in: view, shownBy: view.rustPage?.layers(of: [element])[ObjectIdentifier(element)])
    }

    private static func targets(_ rows: () -> [AnyHashable: Element], in view: LoomView, root: CALayer, presented: Bool, slide: Bool = true) -> [AnyHashable: Target] {
        if view.rustDeferredLayout {
            guard slide, let scroll = view.firstScroll() else { return [:] }
            let layers = view.scrollContentLayers(of: scroll)
            guard var content = drawnTarget(of: scroll, view: view, root: root, presented: presented, shownBy: layers) else { return [:] }
            content.movesTogether = true
            content.frame.origin.y += scroll.contentInsetTop + scroll.contentLead - scroll.scrollPosition
            return [ObjectIdentifier(scroll): content]
        }
        let rows = rows()
        let shown = view.rustPage?.layers(of: Array(rows.values)) ?? [:]
        return rows.compactMapValues { element in
            LoomRowMotionRuntimePlan.isRowLifted(element, isLifted: view.isLifted) ? nil : drawnTarget(of: element, view: view, root: root, presented: presented, shownBy: shown[ObjectIdentifier(element)])
        }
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
