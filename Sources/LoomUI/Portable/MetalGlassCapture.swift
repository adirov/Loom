import LoomCore
import LoomGeometry

enum MetalGlassLayerKind {
    case plain
    case measured
    case unknown
}

enum MetalGlassLayerContents: Equatable {
    case none
    case image(width: Int, height: Int)
    case unknown
}

protocol MetalGlassCaptureLayer: LoomCaptureLayer {
    var glassKind: MetalGlassLayerKind { get }
    var glassContents: MetalGlassLayerContents { get }
    var fitsGlassContents: Bool { get }
    var fillsGlass: Bool { get }
    var filtersGlass: Bool { get }
    var filtersGlassBackdrop: Bool { get }
    var blendsGlass: Bool { get }
    var animatesGlass: Bool { get }
    var glassTransform: LoomTransform3D { get }
    var contentsScale: CGFloat { get }
    var borderWidth: CGFloat { get }
    var shadowOpacity: Float { get }
    var cornerRadius: CGFloat { get }
    var opacity: Float { get }
    var zPosition: CGFloat { get }
    var shouldRasterize: Bool { get }
}

extension MetalGlassCaptureLayer where Related == Self {
    var paintsUnderGlass: Bool {
        glassKind != .plain || glassContents != .none || fillsGlass || borderWidth > 0 || shadowOpacity > 0 || filtersGlass || filtersGlassBackdrop || blendsGlass
    }

    var reachUnderGlass: CGFloat {
        guard glassKind != .unknown, shadowOpacity == 0, !filtersGlass else { return LoomCaptureTraversal.reach }
        let contents = glassContents
        guard contents != .none, !masksToBounds, !fitsGlassContents else { return 1 }
        guard case let .image(width, height) = contents, contentsScale > 0 else { return LoomCaptureTraversal.reach }
        return 1 + max(0, CGFloat(width) / contentsScale - bounds.width, CGFloat(height) / contentsScale - bounds.height)
    }

    private var changesGlass: Bool { opacity != 1 || reshapesGlass }

    private var reshapesGlass: Bool {
        mask != nil || (masksToBounds && cornerRadius > 0) || filtersGlass || blendsGlass || shouldRasterize || zPosition != 0
            || !glassTransform.onlyTranslates || animatesGlass
    }

    func paints(onlyWithin area: CGRect, apart: Self?, frame: (Self) -> CGRect) -> Bool {
        (sublayers ?? []).allSatisfy { child in
            guard !child.isHidden, child !== apart else { return true }
            let inside = area.contains(frame(child)) && child.shadowOpacity == 0 && !child.filtersGlass
            if inside, child.masksToBounds { return true }
            return (inside || !child.paintsUnderGlass) && child.paints(onlyWithin: area, apart: apart, frame: frame)
        }
    }

    func fade(beneath upper: Self, in root: Self) -> MetalGlassFade<Self>? {
        var kept = Set<ObjectIdentifier>(), next: Self? = upper
        while let layer = next {
            kept.insert(ObjectIdentifier(layer))
            next = layer === root ? nil : layer.superlayer
        }
        guard !kept.contains(ObjectIdentifier(self)) else { return nil }
        var faded = [self]
        while let parent = faded[faded.count - 1].superlayer, !kept.contains(ObjectIdentifier(parent)) {
            guard parent.sublayers?.filter({ !$0.isHidden }).count == 1 else { return nil }
            faded.append(parent)
        }
        guard faded.allSatisfy({ !$0.reshapesGlass && !$0.masksToBounds }) else { return nil }
        var child = faded[faded.count - 1], earlier: Set<ObjectIdentifier> = [ObjectIdentifier(child)], shared: [Self] = []
        while child !== root {
            guard let parent = child.superlayer, parent === root || !parent.changesGlass, let siblings = parent.sublayers,
                  zip(siblings, siblings.dropFirst()).allSatisfy({ $0.zPosition <= $1.zPosition }), let index = siblings.firstIndex(where: { $0 === child }),
                  !shared.isEmpty || siblings[(index + 1)...].contains(where: { kept.contains(ObjectIdentifier($0)) }) else { return nil }
            for sibling in siblings[..<index] { earlier.insert(ObjectIdentifier(sibling)) }
            shared.append(parent)
            child = parent
        }
        return MetalGlassFade(faded: faded, shared: shared, earlier: earlier)
    }

    func showsGlassAsItIs(in root: Self) -> Bool {
        var next: Self? = self
        while let layer = next, layer !== root {
            if layer.changesGlass { return false }
            next = layer.superlayer
        }
        return next === root
    }
}

struct MetalGlassFade<Layer: MetalGlassCaptureLayer> {
    let faded: [Layer]
    let shared: [Layer]
    let earlier: Set<ObjectIdentifier>
    var opacity: Float { faded.reduce(1) { $0 * ($1.isHidden ? 0 : $1.opacity) } }
}

struct MetalGlassCandidate<Glass> {
    let glass: Glass
    let output: ObjectIdentifier
    let canvas: CGRect
    let origin: [Int]
    let width: Int
    let height: Int
    let isApart: Bool
}

struct MetalGlassContent {
    let key: Int
    let active: Bool
    let stale: Bool

    init(key: Int, active: Bool, isDirty: Bool, drawnKey: Int?, hasOutput: Bool) {
        self.key = key
        self.active = active
        stale = active || isDirty || drawnKey != key || !hasOutput
    }
}

extension MetalGlassBatchLayout {
    mutating func collect<Layer: MetalGlassCaptureLayer, Owned>(
        _ owned: [(layer: Layer, glass: Owned)], in root: Layer, skipped: Set<ObjectIdentifier>, scale: CGFloat,
        frame: (Layer) -> CGRect, candidate: (Owned) -> MetalGlassCandidate<Glass>?
    ) -> Set<ObjectIdentifier> where Layer.Related == Layer {
        let glasses = Dictionary(owned.map { (ObjectIdentifier($0.layer), $0.glass) }, uniquingKeysWith: { first, _ in first })
        var leads = Set<ObjectIdentifier>()
        for entry in owned {
            var next: Layer? = entry.layer
            while let layer = next, leads.insert(ObjectIdentifier(layer)).inserted { next = layer.superlayer }
        }
        var remaining = glasses.count
        var outputs = Set<ObjectIdentifier>()
        func visit(_ parent: Layer, _ clip: CGRect) {
            for layer in parent.sublayers ?? [] {
                if remaining == 0 { return }
                let id = ObjectIdentifier(layer)
                if layer.isHidden || skipped.contains(id) || outputs.contains(id) || members.isEmpty && !leads.contains(id) { continue }
                let glass = glasses[id], paints = layer.paintsUnderGlass
                let area = glass != nil || paints || layer.masksToBounds ? frame(layer) : .null
                let inner = layer.masksToBounds ? clip.intersection(area) : clip
                if let glass {
                    remaining -= 1
                    if let found = candidate(glass), add(found.glass, canvas: found.canvas, origin: found.origin, width: found.width, height: found.height,
                                                         clip: inner, scale: scale, apart: found.isApart || !layer.showsGlassAsItIs(in: root)) {
                        outputs.insert(found.output)
                    }
                }
                if !members.isEmpty || glass != nil, paints { paint(area, reach: layer.reachUnderGlass, clip: clip) }
                visit(layer, inner)
            }
        }
        visit(root, .infinite)
        return outputs
    }
}

extension MetalGlassSharedCapture {
    static func frame(of area: [Int], scale: CGFloat) -> CGRect {
        CGRect(x: CGFloat(area[0]) / scale, y: CGFloat(area[1]) / scale, width: CGFloat(area[2]) / scale, height: CGFloat(area[3]) / scale)
    }
}
