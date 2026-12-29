import Foundation
import LoomCore

extension LoomScrollPaths: LoomPageScene { var usesPageScene: Bool { true } }

extension LoomView {
    func scrollPathFollowers() -> (elements: [(element: Element, path: LoomScrollPath)], contents: [LoomScrollPathContent]) {
        if let page = rustPage, page.isLive { return ([], page.hostedPaths) }
        var contents: [LoomScrollPathContent] = []
        runtime.root.forEachDescendant { element in
            guard element.kind == .media, let content = (element.renderObject as? LoomLayer)?.hosted as? LoomScrollPathContent else { return }
            contents.append(content)
        }
        return (runtime.scrollPathElements(), contents)
    }

    func scrollPathLayers(of element: Element) -> [(layer: CALayer, scales: Bool)] {
        guard let own = element.renderObject as? CALayer else { return [] }
        return [(own, true)] + hostedLayers(in: element).map { ($0, false) }
    }
}

extension CALayer { var scrollPathTransform: LoomTransform3D { LoomTransform3D(transform) } }

struct LoomScrollPathRide {
    private let glide: LoomGlidePath?, offset: CGFloat
    let stepped: Bool

    init(_ scroll: Element, in view: LoomView) {
        (glide, offset) = (view.glidePath(of: scroll), scroll.scrollPosition)
        stepped = !view.rustScrollSurface && glide != nil && (scroll.renderObject as? ScrollLayer)?.glideTrack != nil
    }

    func track(of path: LoomScrollPath) -> LoomScrollPath.Track? {
        guard let glide else { return path.rest(at: offset) }
        return path.track(times: glide.times, offsets: glide.offsets, origin: offset, stepped: stepped)
    }

    func play(_ values: [LoomAnimatedValue], at times: [TimeInterval], _ keyPath: String, on layer: CALayer, forKey key: String) {
        let span = max(times[times.count - 1] - times[0], stepped ? 0 : 1.0 / 240) + (stepped ? LoomGlidePlan.hold : 0)
        let animation = CAKeyframeAnimation(keyPath, values: values.compactMap(\.layerValue), times: (times.map { ($0 - times[0]) / span } + (stepped ? [1] : [])).map { NSNumber(value: $0) }, seconds: span, mode: stepped ? .discrete : .linear)
        animation.isAdditive = keyPath == "position"
        animation.beginTime = glide.map { layer.convertTime(times[0], from: $0.content) } ?? layer.convertTime(CACurrentMediaTime(), from: nil) - 1
        animation.fillMode = .both
        animation.isRemovedOnCompletion = false
        layer.add(animation, forKey: key)
    }
}

private extension LoomAnimatedValue {
    var layerValue: NSValue? {
        switch self {
        case let .number(value): return NSNumber(value: Double(value))
        case let .point(point): return NSValue(point: point)
        case let .transform(transform): return NSValue(caTransform3D: CATransform3D(transform))
        default: return nil
        }
    }
}
