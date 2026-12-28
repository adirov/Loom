import LoomCore
import LoomGeometry

struct LoomBackingTarget {
    private struct Part {
        weak var element: Element?
        let layer: LoomHostLayer
    }

    private let layer: LoomHostLayer?
    private let parts: [Part]
    private let layers: LoomElementCapture.BackingLayers

    init(_ element: Element, in view: LoomView, withHosted: Bool) {
        if view.rustPage?.isLive != true { view.drawForItself(element) }
        var parts: [Part] = []
        func collect(_ element: Element) {
            if let layer = element.renderObject as? LoomHostLayer {
                parts.append(Part(element: element, layer: layer))
            } else {
                for child in element.children where element.hostsChosenAlternative(child) && !child.style.hidden { collect(child) }
            }
        }
        if view.rustPage?.isLive != true { collect(element) }
        self.parts = parts
        layers = LoomElementCapture.BackingLayers(parts.lazy.map(\.layer), of: element, in: view, withHosted: withHosted)
        layer = element.renderObject as? LoomHostLayer
    }

    func isAttached(_ element: Element, in view: LoomView) -> Bool {
        if layers.onPage { return layers.isAttached(element, in: view) }
        guard element.renderObject === layer, !parts.isEmpty else { return false }
        return parts.allSatisfy { part in
            guard let content = part.element, content.renderObject === part.layer, content.rendered,
                  content === element || content.isDescendant(of: element) else { return false }
            return LoomElementCapture.contains(part.layer, in: view)
        }
    }

    var contentsScale: CGFloat { parts.first.flatMap { LoomElementCapture.contentsScale(of: $0.layer) } ?? 1 }

    func frame(of element: Element, in view: LoomView) -> CGRect {
        layers.onPage ? view.rect(of: element) : layer?.bounds ?? view.renderedFrame(element)
    }

    func picture(of element: Element, in view: LoomView, frame: CGRect, scale: CGFloat) -> LoomPixelImage? {
        if layers.onPage { return layers.picture(element, in: view, frame: frame, scale: scale) }
        if let layer { return LoomElementCapture.picture(of: layer, in: frame, scale: scale) }
        let shown = parts.compactMap { part in part.element.map { (part.layer, view.renderedFrame($0)) } }
        guard shown.count == parts.count else { return nil }
        return LoomElementCapture.picture(of: shown, in: frame, scale: scale)
    }

    func displayed(in frame: CGRect, element: Element?, view: LoomView) -> (frame: CGRect, image: LoomPixelImage)? {
        layers.displayed(in: frame, view: view)
    }

    func conceal(_ hidden: Bool, element: Element?, in view: LoomView?, for seconds: TimeInterval?) {
        layers.conceal(hidden, for: seconds)
    }
}
