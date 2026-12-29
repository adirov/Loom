import LoomGeometry

protocol TabInkLayer: AnyObject {
    associatedtype Related
    var superlayer: Related? { get }
    var sublayers: [Related]? { get }
    var bounds: CGRect { get }
    var position: CGPoint { get }
    var isHidden: Bool { get }
    var opacity: Float { get }
    var shownContents: AnyObject? { get }
    var contentsRect: CGRect { get }
    var animatesGlass: Bool { get }
}

struct TabInkSnapshot<Layer: TabInkLayer> where Layer.Related == Layer {
    struct Icon {
        let layer: Layer
        let frame: CGRect
        let bounds: CGRect
    }

    let icons: [Icon]
    let signature: Int
    let active: Bool

    init(_ layers: [Layer], root: Layer, frame: (Layer) -> CGRect, observe: (Layer) -> Void) {
        var h = Hasher()
        var active = false
        func combine(_ rect: CGRect) {
            h.combine(rect.origin.x)
            h.combine(rect.origin.y)
            h.combine(rect.size.width)
            h.combine(rect.size.height)
        }
        func visit(_ layer: Layer) {
            observe(layer)
            h.combine(ObjectIdentifier(layer))
            h.combine(layer.isHidden)
            h.combine(layer.opacity)
            h.combine(layer.shownContents.map(ObjectIdentifier.init))
            combine(layer.contentsRect)
            if layer.animatesGlass { active = true }
            for child in layer.sublayers ?? [] {
                combine(child.bounds)
                let position = child.position
                h.combine(position.x)
                h.combine(position.y)
                visit(child)
            }
        }
        var icons: [Icon] = []
        icons.reserveCapacity(layers.count)
        for layer in layers {
            let bounds = layer.bounds
            guard bounds.width > 0, bounds.height > 0 else { continue }
            let rect = frame(layer)
            icons.append(Icon(layer: layer, frame: rect, bounds: bounds))
            combine(rect)
            combine(bounds)
            visit(layer)
            var parent = layer.superlayer
            while let ancestor = parent, ancestor !== root {
                if ancestor.animatesGlass { active = true }
                parent = ancestor.superlayer
            }
        }
        h.combine(active)
        self.icons = icons
        self.active = active
        signature = h.finalize()
    }
}

struct TabInkMaskPlan: Equatable {
    struct Placement {
        let position: CGPoint
        let scale: CGSize
    }

    enum Pass {
        case inside, outside
    }

    let canvas: CGRect
    let capture: LoomCaptureCanvas
    let outline: CGRect
    let corner: CGSize

    init(canvas: CGRect, capture: LoomCaptureCanvas, highlight: (CGRect, Double)) {
        self.canvas = canvas
        self.capture = capture
        outline = highlight.0.offsetBy(dx: -canvas.minX, dy: -canvas.minY)
        let radius = CGFloat(highlight.1)
        corner = CGSize(width: min(radius, outline.width / 2), height: min(radius, outline.height / 2))
    }

    var area: CGRect { CGRect(origin: .zero, size: canvas.size) }

    func placement(frame: CGRect, bounds: CGRect) -> Placement {
        Placement(position: CGPoint(x: frame.origin.x - canvas.minX, y: frame.origin.y - canvas.minY),
                  scale: CGSize(width: frame.width / bounds.width, height: frame.height / bounds.height))
    }

    func masks<Texture>(_ picture: (Pass, CGRect?) -> Texture?) -> (inside: Texture, outside: Texture)? {
        guard let inside = picture(.inside, nil), let outside = picture(.outside, area) else { return nil }
        return (inside, outside)
    }
}

struct TabInkMaskCache<Texture> {
    typealias Masks = (inside: Texture, outside: Texture)
    private var cached: (plan: TabInkMaskPlan, signature: Int, masks: Masks)?

    mutating func resolve(_ plan: TabInkMaskPlan, signature: Int, active: Bool, draw: () -> Masks?) -> Masks? {
        if !active, let cached, cached.signature == signature, cached.plan == plan { return cached.masks }
        cached = nil
        guard let masks = draw() else { return nil }
        if !active { cached = (plan, signature, masks) }
        return masks
    }
}
