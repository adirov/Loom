#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

extension LoomView {
    @_spi(LoomDesktop) public var scrollPathPage: LoomView? {
        sequence(first: self as LoomHostView, next: \.viewAround).lazy.compactMap { $0 as? LoomView }.first { $0.documentLayer == nil }
    }

    var pageOffset: CGFloat? {
        guard runtime.document.hasScrollPaths, let page = scrollPathPage else { return nil }
        page.surface.wakeForReading()
        return page.scrollIndex.first(in: page.runtime)?.scrollOffset.y
    }

    func scrollPathFollowers() -> (elements: [(element: Element, path: LoomScrollPath)], contents: [LoomScrollPathContent]) {
        ([], mountedLayers.filter(\.isCurrent).compactMap { $0.hosted as? LoomScrollPathContent })
    }

    func scrollPathLayers(of element: Element) -> [(layer: SimpleLayer, scales: Bool)] { [] }
}

extension SimpleLayer {
    var scrollPathTransform: LoomTransform3D { LoomTransform3D(affine: affineTransform) }
}

struct LoomScrollPathRide {
    private let offset: CGFloat
    let stepped = false

    init(_ scroll: Element, in view: LoomView) { offset = scroll.scrollOffset.y }

    func track(of path: LoomScrollPath) -> LoomScrollPath.Track? { path.rest(at: offset) }

    func play(_ values: [LoomAnimatedValue], at times: [TimeInterval], _ keyPath: String, on layer: SimpleLayer, forKey key: String) {
        var run = LoomLayerRun(keyPath, values: values.map { .plain($0) }, begin: LoomHostMotion.now() - 1, duration: 0)
        (run.additive, run.removes, run.fillsAfter) = (keyPath == "position", false, true)
        LoomLayerRuns.of(layer).add(run, forKey: key)
    }
}
#endif
