import CLoomHost
import Foundation
import LoomCore

struct GlassMember {
    public var element: Element
    var rect: CGRect
    var look: GlassLook
    var path: GlassPath?
    var press: MetalGlassPress.State?
    var stretch: CGSize?
    var origin: CGPoint?
    var growth: Double?

    func sharesPass(with other: GlassMember) -> Bool {
        var shared = look
        shared.radius = other.look.radius
        let side = min(rect.width, rect.height), otherSide = min(other.rect.width, other.rect.height)
        return shared == other.look && abs(side - otherSide) < 0.01 && path == nil && other.path == nil
    }
}

struct GlassKey: Equatable {
    var numbers: [Double]
    var text: [String]
    var paths: [GlassPath?] = []
}

struct GlassCacheID: Hashable {
    public var element: ObjectIdentifier
    var part: Int
}

final class GlassRenderer {
    static let gamma = 2.2
    static let groupLimit = 4096.0

    var send: ([UInt8]) -> Bool = { loom_glass_paint($0, $0.count) }
    var keyWindow: () -> Bool = { GlassHost.capturing || RenderWindows.current.isActive }
    private(set) var builds = 0
    private(set) var paints = 0
    private(set) var contentCaptures = 0
    private(set) var contentBuilds = 0
    private var cache: [GlassCacheID: (key: GlassKey, bytes: [UInt8]?, frame: Int)] = [:]
    private var frame = 0
    private var captures = false
    private var refused = false

    func capture(_ body: () -> Void) -> Bool {
        let outer = (captures, refused)
        (captures, refused) = (true, false)
        body()
        let holds = !refused
        (captures, refused) = (outer.0, outer.1 || refused)
        return holds
    }

    var enabled: Bool { GlassSetting.active == .gpui }

    func begin() { frame += 1 }

    func end(keepingLast: Bool = false) {
        let oldest = keepingLast ? frame - 1 : frame
        if cache.contains(where: { $0.value.frame < oldest }) { cache = cache.filter { $0.value.frame >= oldest } }
    }

    func draw(_ id: GlassCacheID, _ key: GlassKey, build: () -> [UInt8]?) -> Bool {
        guard !captures else {
            refused = true
            return false
        }
        var key = key
        key.numbers += [Double(GlassHost.size.width), Double(GlassHost.size.height), GlassHost.scale]
        let bytes: [UInt8]?
        if let kept = cache[id], kept.key == key {
            bytes = kept.bytes
        } else {
            builds += 1
            bytes = build()
        }
        cache[id] = (key, bytes, frame)
        guard let bytes else { return false }
        if bytes.isEmpty { return true }
        paints += 1
        return send(bytes)
    }

    static func canvas(_ zoom: Double) -> [Double] {
        let size = GlassHost.canvas(at: zoom)
        return [Double(size.width), Double(size.height)]
    }

    static func visible(_ zoom: Double) -> CGRect { CGRect(origin: .zero, size: GlassHost.canvas(at: zoom)) }

    static func program(_ plan: MetalGlassPlan, _ build: (GlassProgramBuilder) -> Bool) -> [UInt8]? {
        GlassProgramDrawing.encode(frame: GlassProgramFrame.window(plan.rootPixels), build: build)
    }

    func glass(_ members: [GlassMember], id: ObjectIdentifier, tier: Int = 0, spacing: Double?, zoom: Double, opacity: Double) -> Bool {
        let members = Self.drawable(members, zoom: zoom)
        guard !members.isEmpty, GlassHost.size.width >= 1, GlassHost.size.height >= 1 else { return false }
        var key = GlassKey(numbers: [spacing ?? -2, zoom, opacity], text: [])
        for m in members {
            key.numbers += [Double(m.rect.minX), Double(m.rect.minY), Double(m.rect.width), Double(m.rect.height)] + m.look.numbers
            if let p = m.press { key.numbers += p.pictureNumbers }
            if let s = m.stretch { key.numbers += [Double(s.width), Double(s.height)] }
            if let o = m.origin { key.numbers += [Double(o.x), Double(o.y), m.growth ?? 1] }
            key.paths.append(m.path)
        }
        return draw(Self.identity(id, spacing: spacing, tier: tier), key) {
            Self.build(members, spacing: spacing, zoom: zoom, opacity: opacity)
        }
    }

    private static func drawable(_ members: [GlassMember], zoom: Double) -> [GlassMember] {
        Array(members.filter { min($0.rect.width, $0.rect.height) * CGFloat(zoom) >= 1 }.prefix(MetalGlassUniforms.maxElements))
    }

    private static func identity(_ element: ObjectIdentifier, spacing: Double?, tier: Int) -> GlassCacheID {
        GlassCacheID(element: element, part: spacing == nil ? 0 : tier == 0 ? 1 : 3 + tier)
    }

    func captureContent(_ members: [GlassMember], id element: ObjectIdentifier, spacing: Double?, zoom: Double, opacity: Double) -> (() -> Void)? {
        #if LOOM_PORTABLE
        let id = Self.identity(element, spacing: spacing, tier: 0), members = Self.drawable(members, zoom: zoom)
        let union = members.reduce(CGRect.null) { $0.union($1.rect) }
        guard cache[id]?.bytes?.isEmpty == false, GlassSceneLayout.usable(union) else { return nil }
        let scale = GlassHost.scale * zoom
        let box = MetalGlassForeground.contentOffscreen(glassPixels: union.glassBox.map { $0 * scale })
        let width = box[2], height = box[3]
        guard width <= 4096, height <= 4096, width * height <= 1 << 21, loom_glass_content_begin() else { return nil }
        contentCaptures += 1
        return { [self] in
            guard loom_glass_content_end(Float(Double(box[0]) / GlassHost.scale), Float(Double(box[1]) / GlassHost.scale), UInt32(width), UInt32(height)) else { return }
            var rgba = [UInt8](repeating: 0, count: width * height * 4)
            guard loom_glass_content_copy(&rgba, rgba.count) else { return }
            contentBuilds += 1
            let rect = box.map { Double($0) / scale }
            let content = GlassProgramContent(rgba: rgba, width: width, height: height, rect: rect)
            guard let bytes = Self.build(members, spacing: spacing, zoom: zoom, opacity: opacity, content: content) else { return }
            _ = loom_glass_content_paint(bytes, bytes.count)
        }
        #else
        return nil
        #endif
    }

    private static func radius(_ m: GlassMember) -> Double {
        Double(GlassSceneLayout.radius(CGFloat(m.look.radius), in: m.rect, stretch: m.stretch ?? CGSize(width: 1, height: 1)))
    }

    static func build(_ members: [GlassMember], spacing: Double?, zoom: Double, opacity: Double, content: GlassProgramContent? = nil) -> [UInt8]? {
        guard var (look, lit) = MetalGlassLook.shared(members.map(\.look)) else { return nil }
        look.contentLensing = content != nil
        let scale = GlassHost.scale * zoom
        let hasPath = members.contains { $0.path != nil }
        var layout = GlassSceneLayout(look: look, spacing: CGFloat(spacing ?? -1), single: members.count == 1)
        for member in members {
            if let path = member.path { layout.add(path.box) }
            else { layout.add(member.rect, radius: member.look.radius, stretch: member.stretch ?? CGSize(width: 1, height: 1)) }
        }
        let merged = layout.merges(paths: hasPath)
        guard let (plan, group) = layout.plan(size: GlassHost.canvas(at: zoom), scale: GlassHost.scale, gamma: gamma, zoom: zoom, pressScale: members[0].growth ?? 1,
                                             members: merged ? members.count : 0, clipPath: look.clip && hasPath, groupLimit: groupLimit) else {
            return layout.union.insetBy(dx: -64, dy: -64).intersects(visible(zoom)) ? nil : []
        }
        let origin = CGPoint(x: plan.canvas[0], y: plan.canvas[1])
        let shape: GlassProgramShape
        if merged && (hasPath || group != nil) {
            guard let group else { return nil }
            let parts: [(path: GlassPath?, rect: CGRect, rounded: MetalGlassElement?)] = zip(members, group.rects).map { member, box in
                if let path = member.path {
                    return (path, CGRect(glassBox: box), nil)
                }
                let element = MetalGlassElement(frame: member.rect.glassBox, cornerRadius: radius(member))
                return (nil, plan.localRect(box), plan.roundedMember(element))
            }
            guard let built = GlassProgramDrawing.shape(path: Optional<GlassPath?>.none, rect: plan.localRect(group.rect), dark: look.dark,
                                                        group: parts, smoothness: layout.smoothness, clamp: group.clamp,
                                                        outline: { $0?.outline(rect: $1, origin: origin, scale: scale) }) else { return nil }
            shape = built
        } else if members.count == 1, let path = members[0].path {
            let image = CGRect(glassBox: MetalGlassPathSDF.imageRect(box: path.box.glassBox, dark: look.dark))
            guard Double(image.width) * scale <= groupLimit, Double(image.height) * scale <= groupLimit,
                  let built = GlassProgramDrawing.shape(path: path, rect: image, dark: look.dark, group: [], smoothness: 0, clamp: 0,
                                                        outline: { $0.outline(rect: $1, origin: origin, scale: scale) }) else { return nil }
            shape = built
        } else {
            shape = .analytic
        }
        let presses: [GlassProgramPress] = members.compactMap { m in
            guard let state = m.press else { return nil }
            var press = GlassProgramPress(state: state, frame: m.rect, radius: radius(m), dark: m.look.dark)
            (press.origin, press.stretch) = (m.origin, m.stretch)
            return press
        }
        var local = content
        if let content { local?.rect = plan.localRect(content.rect).glassBox }
        return program(plan) {
            var drawn = GlassProgramGlass(plan: plan, shape: shape, content: local, opacity: opacity < 1 ? opacity : nil, press: presses)
            drawn.lit = lit
            drawn.outlineBlur = Double(look.outlineBlur ?? 0)
            return $0.glass(drawn)
        }
    }
}
