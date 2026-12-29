import Foundation
import LoomCore

typealias LoomGlassSurface = IOSurface

final class LoomMetalGlassLayer: LoomActionlessCALayer {
    static func captureRoot(for host: CALayer, still: Bool = false) -> CALayer {
        var root = host
        while let up = root.superlayer, !(up.delegate is LoomHost) { root = up }
        return (still ? nil : window(around: root)) ?? painted(around: root)
    }

    static func painted(around root: CALayer) -> CALayer {
        guard let up = root.superlayer, let view = up.delegate as? LoomView, let planes = view.rustPage?.snapshotPlanes,
              [view.renderer.root, planes.lower, planes.main, planes.upper].contains(where: { $0 === root }) else { return root }
        return up
    }

    private static func window(around root: CALayer) -> CALayer? {
        var own: CALayer?, outer: CALayer?, next = root.superlayer
        while let layer = next {
            if layer.delegate is LoomView {
                if own == nil { own = layer } else { outer = layer }
            }
            next = layer.superlayer
        }
        return outer
    }
}

final class LoomMetalGlass {
    static var enabled = ProcessInfo.processInfo.environment["TG_LOOM_METAL_GLASS"] == "1" || LoomGlassBackends.shared.isRequestedByEnvironment
    static var reduceTransparency: () -> Bool = { LoomAccessibilityDisplay.reduceTransparency() }
    static var stills = false
    static var sharesCaptures = true
    static var keepsCaptures = true
    static var stacksGlass = true
    private(set) static var revision = 0
    static var stillKey = true
    static var clock: (() -> Double)?
    static var frameGrid: MetalGlassSegmentedLens.FrameGrid?
    static var workingSpace: CGColorSpace?
    static var usable: Bool {
        guard enabled, !reduceTransparency() else { return false }
        if #available(macOS 10.14, *) { return LoomMetalGlassPipelines.shared != nil }
        return false
    }

    private static let hosts = NSHashTable<AnyObject>.weakObjects()
    private static var mediaObserver: NSObjectProtocol?

    static func track(_ host: LoomMetalGlassHost) {
        hosts.add(host)
        if mediaObserver == nil {
            mediaObserver = NotificationCenter.default.addObserver(forName: LoomMediaData.didChange, object: nil, queue: .main) { _ in contentsChanged() }
        }
    }

    static func contentsChanged() {
        revision &+= 1
        for case let host as LoomMetalGlassHost in hosts.allObjects { host.markMetalGlassDirty() }
    }

    weak var layer: LoomLayer?
    var look = MetalGlassLook()
    var followsLayerRadius = false
    var path: CGPath?
    weak var group: LoomMetalGlassGroup?
    private(set) lazy var own = LoomMetalGlassGroup(spacing: -1)
    var press: MetalGlassPress?
    var pressState: MetalGlassPress.State?
    var glowsOnly = false
    var pressLink: LoomFrameLink?
    var restTransform: CATransform3D?
    var highlight: CGRect? {
        didSet { if highlight != oldValue { group?.dirty = true } }
    }
    fileprivate(set) var shownHighlight: CGRect?
    var keepsClean = false
    var icons: LoomTabIconInk<CALayer>?

    deinit { pressLink?.invalidate() }

    func radius(live: Bool) -> CGFloat {
        guard followsLayerRadius, live, let shown = layer?.presentation() else { return look.radius }
        return shown.cornerRadius
    }

    func pressed(in root: CALayer, live: Bool) -> (state: MetalGlassPress.State, frame: CGRect, radius: Double)? {
        guard var st = pressState, st.glowOpacity > 1e-4 || st.bigGlowOpacity > 1e-4, let layer else { return nil }
        let frame = LoomMetalGlassGroup.rootFrame(layer, in: root, live: live)
        if glowsOnly { st.scale = Double(frame.width / max(1, layer.bounds.width)) }
        return (st, frame, Double(min(look.radius * CGFloat(st.scale), min(frame.width, frame.height) / 2)))
    }

    fileprivate func highlighted(in root: CALayer, live: Bool) -> MetalGlassVibrant? {
        guard let highlight, let layer, layer.bounds.width > 0, layer.bounds.height > 0 else { return nil }
        let frame = LoomMetalGlassGroup.rootFrame(layer, in: root, live: live)
        let x = frame.width / layer.bounds.width, y = frame.height / layer.bounds.height
        let rect = CGRect(x: frame.minX + highlight.minX * x, y: frame.minY + highlight.minY * y, width: highlight.width * x, height: highlight.height * y)
        return MetalGlassVibrant(matrix: GlassTabInk.highlight(dark: look.dark), clamp: 0, shape: (rect, Double(min(rect.width, rect.height)) / 2))
    }

    init(layer: LoomLayer) {
        self.layer = layer
    }
}

extension Hasher {
    mutating func combine(transform t: CATransform3D) {
        combine(t.m11); combine(t.m12); combine(t.m13); combine(t.m14)
        combine(t.m21); combine(t.m22); combine(t.m23); combine(t.m24)
        combine(t.m31); combine(t.m32); combine(t.m33); combine(t.m34)
        combine(t.m41); combine(t.m42); combine(t.m43); combine(t.m44)
    }
}

final class LoomMetalGlassGroup {
    let output = LoomMetalGlassLayer()
    weak var owner: CALayer?
    static let spacingKey = "loomGlassSpacing"
    var spacing: CGFloat
    private(set) var members: [LoomMetalGlassWeak] = []
    private var drawState = MetalGlassGroupDrawState()
    var dirty: Bool {
        get { drawState.dirty }
        set { drawState.dirty = newValue }
    }
    private var targets = LoomMetalGlassTargets()
    var draws: Int { drawState.draws }
    private(set) var contentKey: Int?
    private(set) var latest: (texture: MTLTexture, origin: [Int])?
    private(set) var clean: (texture: MTLTexture, origin: [Int])?
    private(set) var bare: (texture: MTLTexture, origin: [Int])?
    private(set) var lastCaptureSeconds = 0.0
    private(set) var lastGPUSeconds = 0.0
    var lastActive: Bool { drawState.lastActive }
    var inFlight: Int { drawState.inFlight }
    private(set) var lastCopiedLayers = 0
    private(set) var usesField = false
    private(set) var onTop = false
    private var fieldPath: CGPath?
    private var fieldGroup: [CGPath] = []
    private let seen = LoomMetalGlassKeptBackdrop()
    private let between = LoomMetalGlassKeptBackdrop()
    private(set) var lensedLatest: (texture: MTLTexture, origin: [Int])?

    init(spacing: CGFloat) {
        self.spacing = spacing
        output.anchorPoint = .zero
        output.isGeometryFlipped = false
        output.contentsGravity = .resize
    }

    var current: [LoomMetalGlass] { members.compactMap { $0.glass } }
    var masksOutput: Bool { output.mask != nil || current.contains { $0.look.clip || $0.path != nil || $0.press != nil } }

    func add(_ g: LoomMetalGlass) {
        members.removeAll { $0.glass == nil }
        if !members.contains(where: { $0.glass === g }) { members.append(LoomMetalGlassWeak(g)) }
        g.group = self
        dirty = true
    }

    func remove(_ g: LoomMetalGlass) {
        g.icons?.show([])
        members.removeAll { $0.glass == nil || $0.glass === g }
        if g.group === self { g.group = nil }
        dirty = true
    }

    func mount(on owner: CALayer) {
        self.owner = owner
        attach(to: owner)
    }

    private func attach(to owner: CALayer) {
        if onTop {
            if output.superlayer !== owner || owner.sublayers?.last !== output { owner.addSublayer(output) }
        } else if output.superlayer !== owner || owner.sublayers?.first !== output {
            owner.insertSublayer(output, at: 0)
        }
    }

    func unmount() {
        output.removeFromSuperlayer()
        output.contents = nil
        owner = nil
        targets.clear()
        latest = nil
        clean = nil
        bare = nil
        seen.kept = nil
        between.kept = nil
        lensedLatest = nil
        for glass in current { glass.icons?.show([]) }
        drawState.invalidate()
    }

    private func shownSpacing(on owner: CALayer, live: Bool) -> CGFloat {
        guard spacing >= 0, live, let shown = owner.presentation()?.value(forKey: Self.spacingKey) as? NSNumber else { return spacing }
        return CGFloat(shown.doubleValue)
    }

    func move(spacing next: CGFloat, on owner: CALayer, curve: LoomCurve?) {
        guard spacing != next else { return }
        let shown = shownSpacing(on: owner, live: true)
        owner.setValue(NSNumber(value: Double(next)), forKey: Self.spacingKey)
        if let curve {
            owner.add(curve.animation(keyPath: Self.spacingKey, from: NSNumber(value: Double(shown)), to: NSNumber(value: Double(next))), forKey: Self.spacingKey)
        } else {
            owner.removeAnimation(forKey: Self.spacingKey)
        }
        spacing = next
        dirty = true
    }

    private static func growth(of glass: LoomMetalGlass, frame: CGRect) -> CGFloat {
        if let scale = glass.pressState?.scale, scale != 1 { return CGFloat(scale) }
        guard glass.press != nil, let bounds = glass.layer?.bounds, bounds.width > 0, bounds.height > 0 else { return 1 }
        return min(frame.width / bounds.width, frame.height / bounds.height)
    }

    static func rootFrame(_ layer: CALayer, in root: CALayer, live: Bool) -> CGRect {
        if live, let p = layer.presentation(), let r = root.presentation() { return p.convert(p.bounds, to: r) }
        return layer.convert(layer.bounds, to: root)
    }

    struct Plan {
        var root: MetalGlassScene
        var scene: MetalGlassScene
        var pyramid: MetalGlassPyramidPlan
        var geometry: MetalGlassCapture
        var canvas: CGRect
        var originPixels: [Int]
        var rootPixels: [Int]
        var width: Int
        var height: Int
        var sdfPath: CGPath?
        var sdfRect = CGRect.zero
        var sdfGroup: [(path: CGPath, rect: CGRect, rounded: MetalGlassElement?)] = []
        var sdfSmoothness = 0.0
        var sdfClamp = 0.0
        var sdfBlur = 0.0
        var sdfDark = false
        var lit: [Int]?
        var lensed: (layer: CALayer, rect: CGRect, local: CGPoint, frame: CGRect)?

        var core: MetalGlassPlan {
            MetalGlassPlan(root: root, scene: scene, pyramid: pyramid, geometry: geometry,
                           canvas: [Double(canvas.minX), Double(canvas.minY), Double(canvas.width), Double(canvas.height)],
                           originPixels: originPixels, rootPixels: rootPixels, width: width, height: height)
        }

        var shader: MetalGlassScene {
            var s = root
            s.originPx = [Double(originPixels[0]), Double(originPixels[1])]
            return s
        }

        func rootRect(_ r: CGRect) -> [Float] {
            [Float(r.minX + canvas.minX), Float(r.minY + canvas.minY), Float(r.width), Float(r.height)]
        }
    }

    func plan(root: CALayer, scale: CGFloat, live: Bool, gamma: Double) -> Plan? {
        guard let owner else { return nil }
        let glasses = current.filter { $0.layer != nil && $0.layer?.isHidden == false }
        guard let first = glasses.first, let (look, _) = MetalGlassLook.shared(glasses.map(\.look)) else { return nil }
        var shown: [MetalGlassLook] = []
        var layout = GlassSceneLayout(look: look, spacing: shownSpacing(on: owner, live: live), single: glasses.count == 1)
        let grouped = layout.merges(paths: glasses.contains { $0.path != nil })
            && Self.buildableGroup(glasses, root: root, live: live, layout: layout, scale: Double(scale))
        var shape: (path: CGPath, rect: CGRect)?
        var members: [(path: CGPath, rounded: MetalGlassElement?)] = []
        for g in glasses.prefix(MetalGlassUniforms.maxElements) {
            guard let l = g.layer else { continue }
            let frame = Self.rootFrame(l, in: root, live: live)
            guard GlassSceneLayout.usable(frame) else { continue }
            shown.append(g.look)
            let radius = g.radius(live: live) * Self.growth(of: g, frame: frame)
            if grouped, l.bounds.width > 0, l.bounds.height > 0 {
                let r = GlassSceneLayout.radius(radius, in: l.bounds)
                let outline = g.path ?? CGPath(roundedRect: l.bounds, cornerWidth: r, cornerHeight: r, transform: nil)
                if let mapped = Self.pathShape(outline, bounds: l.bounds, frame: frame, dark: layout.look.dark) {
                    let rounded = g.path == nil ? GlassSceneLayout.rounded(frame, radius: radius) : nil
                    members.append((mapped.path, rounded))
                    layout.add(mapped.path.boundingBoxOfPath)
                    continue
                }
            }
            if layout.single, let path = g.path, l.bounds.width > 0, l.bounds.height > 0,
               let mapped = Self.pathShape(path, bounds: l.bounds, frame: frame, dark: layout.look.dark),
               Self.buildable(mapped.path, rect: mapped.rect, scale: Double(scale)) {
                shape = mapped
                layout.add(mapped.path.boundingBoxOfPath)
                continue
            }
            layout.add(frame, radius: radius)
        }
        let growth = first.layer.map { Double(Self.growth(of: first, frame: Self.rootFrame($0, in: root, live: live))) } ?? 1
        guard owner.superlayer != nil,
              let (core, group) = layout.plan(size: root.bounds.size, scale: Double(scale), gamma: gamma,
                                              pressScale: growth, members: members.count, tabBar: glasses.contains { $0.keepsClean }) else { return nil }
        var plan = Plan(core)
        plan.lit = MetalGlassLook.shared(shown)?.lit
        if layout.look.contentLensing, let layer = layout.single ? first.layer : owner {
            let own = Self.rootFrame(layer, in: root, live: live)
            let frame = layout.single ? own : layout.union
            let bounds = layout.single || !GlassSceneLayout.usable(own) ? layer.bounds : GlassSceneLayout.local(frame, in: own, bounds: layer.bounds)
            let lens = core.lens(frame: frame, bounds: bounds)
            plan.lensed = (layer, lens.rect, lens.local, lens.frame)
        }
        var shift = CGAffineTransform(translationX: -plan.canvas.minX, y: -plan.canvas.minY)
        if let group {
            for (member, box) in zip(members, group.rects) {
                guard let path = member.path.copy(using: &shift) else {
                    plan.sdfGroup = []
                    return plan
                }
                plan.sdfGroup.append((path, core.localRect(box), member.rounded.map(core.roundedMember)))
            }
            plan.sdfRect = core.localRect(group.rect)
            plan.sdfSmoothness = layout.smoothness
            plan.sdfClamp = group.clamp
            plan.sdfBlur = Double(layout.look.outlineBlur ?? 0)
            plan.sdfDark = layout.look.dark
        } else if let shape, GlassSceneLayout.singleField(shape.rect, scale: scale) {
            plan.sdfPath = shape.path.copy(using: &shift)
            plan.sdfRect = core.localRect(shape.rect)
            plan.sdfDark = layout.look.dark
        }
        return plan
    }

    private static func hash(_ c: CALayer, into h: inout Hasher) -> Bool {
        h.combine(ObjectIdentifier(c))
        h.combine(c.position.x)
        h.combine(c.position.y)
        h.combine(c.bounds.width)
        h.combine(c.bounds.height)
        h.combine(c.opacity)
        h.combine(LoomBlur.radius(c))
        h.combine(c.shownContents.map(ObjectIdentifier.init))
        h.combine(c.backgroundColor)
        if !CATransform3DIsIdentity(c.transform) { h.combine(transform: c.transform) }
        if let live = c as? LiveTextLayer { h.combine(live.version) }
        if c.filters?.isEmpty == false { h.combine(c.value(forKeyPath: "filters.gaussianBlur.inputRadius") as? Double) }
        return c.animationKeys()?.isEmpty == false
    }

    static func hashContent(_ layer: CALayer, skipping output: CALayer, into h: inout Hasher) -> Bool {
        var active = false
        func visit(_ l: CALayer) {
            for c in l.sublayers ?? [] where c !== output && !c.isHidden {
                if hash(c, into: &h) { active = true }
                visit(c)
            }
        }
        visit(layer)
        return active
    }

    static func pathShape(_ path: CGPath, bounds: CGRect, frame f: CGRect, dark: Bool = false) -> (path: CGPath, rect: CGRect)? {
        let box = path.boundingBoxOfPath
        guard box.width >= 1, box.height >= 1, MetalGlassPathSDF.usable([Double(box.minX), Double(box.minY), Double(box.maxX), Double(box.maxY)]) else { return nil }
        let sx = f.width / bounds.width, sy = f.height / bounds.height
        var toRoot = CGAffineTransform(translationX: f.minX, y: f.minY).scaledBy(x: sx, y: sy).translatedBy(x: -bounds.minX, y: -bounds.minY)
        guard let mapped = path.copy(using: &toRoot) else { return nil }
        let r = MetalGlassPathSDF.imageRect(box: [Double(box.minX), Double(box.minY), Double(box.width), Double(box.height)], dark: dark)
        let rect = CGRect(x: r[0], y: r[1], width: r[2], height: r[3]).applying(toRoot)
        return (mapped, rect)
    }

    private static var verdicts = MetalGlassPathVerdicts<CGPath>()

    static func fillable(_ path: CGPath, scale: Double) -> Bool {
        guard #available(macOS 10.14, *) else { return true }
        return verdicts.fillable(path, box: path.boundingBoxOfPath, scale: scale, elements: LoomSurfaceValues.elementCount) { LoomMetalGlassPipelines.steps($0, rect: $1) }
    }

    static func buildable(_ path: CGPath, rect: CGRect, scale: Double) -> Bool {
        guard #available(macOS 10.14, *) else { return true }
        return verdicts.buildable(path, rect: rect, scale: scale, elements: LoomSurfaceValues.elementCount) { LoomMetalGlassPipelines.steps($0, rect: $1) }
    }

    static func buildableGroup(_ glasses: [LoomMetalGlass], root: CALayer, live: Bool, layout: GlassSceneLayout, scale: Double) -> Bool {
        var boxes: [CGRect] = []
        var paths: [(path: CGPath, box: CGRect)] = []
        for g in glasses.prefix(MetalGlassUniforms.maxElements) {
            guard let l = g.layer, l.bounds.width > 0, l.bounds.height > 0 else { continue }
            let f = rootFrame(l, in: root, live: live)
            guard let path = g.path else {
                boxes.append(f)
                continue
            }
            guard let mapped = pathShape(path, bounds: l.bounds, frame: f, dark: layout.look.dark) else { continue }
            let box = mapped.path.boundingBoxOfPath
            boxes.append(box)
            paths.append((mapped.path, box))
        }
        return layout.buildableGroup(boxes, paths: paths) { path, rect in
            buildable(path, rect: rect, scale: scale)
        }
    }

    static func plan(_ scene: MetalGlassScene, pad: Double) -> Plan? {
        MetalGlassPlan(scene: scene, pad: pad).map(Plan.init)
    }

    static func plan(_ scene: MetalGlassScene, sharing base: Plan) -> Plan {
        Plan(base.core.sharing(scene))
    }

    func hash(root: CALayer, plan: Plan, skipped: Set<ObjectIdentifier>, into h: inout Hasher) -> Bool {
        guard let owner else { return false }
        return LoomMetalGlassGroup.hashBackdrop(root: root, stop: owner, plan: plan, skipped: skipped, into: &h)
    }

    static func hashBackdrop(root: CALayer, stop owner: CALayer, plan: Plan, skipped: Set<ObjectIdentifier>, into h: inout Hasher) -> Bool {
        var active = false
        let limit = LoomLayerCopyLimit(stop: owner, skipped: skipped, clip: plan.canvas)
        var reached = false
        func visit(_ l: CALayer, _ clip: CGRect?) {
            for c in l.sublayers ?? [] {
                if reached { return }
                if c === owner {
                    reached = true
                    return
                }
                let check = limit.excludes(c, in: l, clip: clip)
                if check.skip { continue }
                if hash(c, into: &h) { active = true }
                h.combine(c.bounds.minX)
                h.combine(c.bounds.minY)
                if let shape = c as? CAShapeLayer { h.combine(shape.path.map(ObjectIdentifier.init)); h.combine(shape.fillColor) }
                visit(c, check.clip)
            }
        }
        visit(root, plan.canvas)
        h.combine(plan.scene)
        h.combine(plan.geometry)
        h.combine(plan.sdfPath)
        h.combine(plan.sdfRect.minX)
        h.combine(plan.sdfRect.minY)
        h.combine(plan.sdfRect.width)
        h.combine(plan.sdfRect.height)
        h.combine(plan.sdfBlur)
        return active
    }

    @available(macOS 10.14, *)
    func draw(root: CALayer, scale: CGFloat, background: CGColor, space: LoomMetalGlassSpace, skipped: Set<ObjectIdentifier>, still: Bool, waits: Bool = false, batch: LoomMetalGlassBatch? = nil, stack: LoomMetalGlassStack? = nil) -> Bool {
        guard let pipelines = LoomMetalGlassPipelines.shared, let owner, let plan = batch?.plan(self) ?? stack?.plan(self) ?? plan(root: root, scale: scale, live: !still, gamma: space.gamma) else {
            output.contents = nil
            for glass in current { glass.icons?.show([]) }
            return false
        }
        usesField = plan.sdfPath != nil || !plan.sdfGroup.isEmpty
        onTop = plan.lensed != nil
        if plan.sdfPath != fieldPath {
            fieldPath = plan.sdfPath
            dirty = true
        }
        let groupPaths = plan.sdfGroup.map(\.path)
        if groupPaths != fieldGroup {
            fieldGroup = groupPaths
            dirty = true
        }
        let under = stack.flatMap { $0.upper === self && $0.lower.latest != nil && $0.lower.lensedLatest != nil ? $0 : nil }
        var h = Hasher()
        var active: Bool
        if let batch, let content = batch.content(self) {
            h.combine(content.key)
            active = content.active
            contentKey = content.key
            batch.hashGlassesBelow(self, into: &h)
        } else {
            active = hash(root: root, plan: plan, skipped: under.map { skipped.union([ObjectIdentifier($0.lower.output)]) } ?? skipped, into: &h)
            contentKey = nil
        }
        if let under {
            h.combine(ObjectIdentifier(under.lower))
            h.combine(under.lower.draws)
        }
        if let lensed = plan.lensed {
            active = LoomMetalGlassGroup.hashContent(lensed.layer, skipping: output, into: &h) || active
        }
        h.combine(space.name)
        let highlights = current.map(\.highlight)
        let highlighted = current.compactMap { glass in
            glass.highlighted(in: root, live: !still).map { (glass, $0, glass.icons?.snapshot(in: root, live: !still)) }
        }
        for (glass, highlight, snapshot) in highlighted {
            if let (rect, radius) = highlight.shape {
                h.combine(rect.minX)
                h.combine(rect.minY)
                h.combine(rect.width)
                h.combine(rect.height)
                h.combine(radius)
            }
            if let snapshot {
                h.combine(snapshot.signature)
                h.combine(glass.icons?.ink?.neutral)
                h.combine(glass.icons?.ink?.selected)
                active = active || snapshot.active
            }
        }
        let key = h.finalize()
        let outputLayer = output
        switch drawState.step(signature: key, still: still || waits, active: active,
                              hasOutput: outputLayer.contents != nil, outputIsSurface: outputLayer.contents is IOSurface) {
        case .reuse:
            place(plan, owner: owner, root: root, scale: scale, live: !still)
            return false
        case .wait:
            return false
        case .draw:
            break
        }
        let start = CACurrentMediaTime()
        let backdrop: MTLTexture
        if let batch {
            guard let made = batch.backdrop(self) else { return false }
            backdrop = made
            lastCopiedLayers = batch.copiedLayers
        } else if let under, let made = compose(under, root: root, plan: plan, scale: scale, background: background, space: space, skipped: skipped, waits: waits, on: pipelines) {
            backdrop = made
        } else {
            guard let made = capture(into: seen, root: root, stop: owner, plan: plan, scale: scale, background: background, space: space, skipped: skipped, still: still, reaching: stack != nil, on: pipelines) else { return false }
            backdrop = made
        }
        lastCaptureSeconds = CACurrentMediaTime() - start
        guard let target = targets.texture(for: plan, on: pipelines.device, space: space) else { return false }
        var lensedContent: (MTLTexture, CGRect)?
        if let lensed = plan.lensed {
            let k = scale
            let limit = LoomLayerCopyLimit(stop: CALayer(), skipped: skipped.union([ObjectIdentifier(output)]))
            guard let copy = LoomLayerCopy(lensed.layer, presentation: !still, limit: limit),
                  let tex = pipelines.capture(copy, origin: lensed.local, width: Int((lensed.rect.width * k).rounded()), height: Int((lensed.rect.height * k).rounded()),
                                              scale: scale, background: CGColor(gray: 0, alpha: 0), space: space.cgSpace, owner: output) else { return false }
            lensedContent = (tex, lensed.rect)
            lensedLatest = (tex, [plan.originPixels[0] + Int((lensed.rect.minX * k).rounded()), plan.originPixels[1] + Int((lensed.rect.minY * k).rounded())])
        }
        let gpu = CACurrentMediaTime()
        let pressed = glasses(pressedIn: root, plan: plan, live: !still)
        let dark = current.first?.look.dark ?? false
        let tinted = highlighted.map(\.1)
        let keeps = current.contains { $0.keepsClean }
        if !keeps { (clean, bare) = (nil, nil) }
        let press = tinted.map { GlassProgramPress(state: .rest, frame: plan.canvas, radius: 0, dark: dark, highlight: $0) }
            + pressed.map { GlassProgramPress(state: $0.0, frame: $0.1.offsetBy(dx: plan.canvas.minX, dy: plan.canvas.minY), radius: $0.2, dark: dark) }
        var inked: [(glass: LoomMetalGlass, icons: [CALayer], masks: (inside: MTLTexture, outside: MTLTexture))] = []
        for (glass, highlight, snapshot) in highlighted {
            guard let icons = glass.icons, let shape = highlight.shape, let snapshot,
                  let masks = icons.masks.render(snapshot, plan: plan, highlight: shape, scale: scale, space: space.cgSpace, live: !still, pipelines: pipelines) else { continue }
            inked.append((glass, snapshot.icons.map(\.layer), masks))
        }
        let canvas = CGSize(width: plan.root.canvas[0], height: plan.root.canvas[1]), s = plan.scene.scale, gamma = plan.scene.renderOptions.targetGamma
        let clean: (MTLCommandBuffer, MTLTexture) -> (texture: MTLTexture, origin: [Int])? = { cb, out in
            pipelines.snapshot(cb, out, role: "clean.\(ObjectIdentifier(self).hashValue)").map { ($0, plan.originPixels) }
        }
        let content: ((MTLCommandBuffer, MTLTexture) -> Bool)? = pressed.isEmpty ? nil : { cb, out in
            if keeps { self.clean = clean(cb, out) }
            for (st, local, radius) in pressed {
                let frame = local.offsetBy(dx: plan.canvas.minX, dy: plan.canvas.minY)
                let map: (CGPoint) -> CGPoint = { CGPoint(x: frame.minX + $0.x * CGFloat(st.scale), y: frame.minY + $0.y * CGFloat(st.scale)) }
                if !LoomGlassSegmentedRenderer.glows(st, shape: frame, map: map, scale: st.scale, pipelines: pipelines, cb: cb, out: out, canvas: canvas,
                                                     s: s, gamma: gamma, radius: radius, dark: self.current.first?.look.dark ?? false) { return false }
            }
            return true
        }
        let finish: ((MTLCommandBuffer, MTLTexture) -> Bool)? = tinted.isEmpty && !keeps ? nil : { cb, out in
            if keeps, pressed.isEmpty { self.clean = clean(cb, out) }
            if keeps { self.bare = pipelines.snapshot(cb, out, role: "bare.\(ObjectIdentifier(self).hashValue)").map { ($0, plan.originPixels) } }
            for highlight in tinted where !pipelines.highlight(cb, out, highlight, over: self.clean?.texture, canvas: canvas, scale: s, gamma: gamma) { return false }
            for entry in inked {
                guard let ink = entry.glass.icons?.ink else { continue }
                let accent = ink.components(ink.selected, in: space.cgSpace)
                for (matrix, mask) in [(GlassTabInk.neutral(dark: dark), entry.masks.outside), (GlassTabInk.selected(accent, dark: dark), entry.masks.inside)] {
                    guard pipelines.vibrant(cb, out, MetalGlassVibrant(matrix: matrix, clamp: 0, mask: plan.canvas, floors: true), mask: mask, canvas: canvas, scale: s, gamma: gamma) else { return false }
                }
            }
            return true
        }
        let rimmed: (() -> MTLTexture?)? = keeps && !pressed.isEmpty ? { self.clean?.texture } : nil
        let showIcons = { [weak self] in
            for glass in self?.current ?? [] { glass.icons?.show(inked.first { $0.glass === glass }?.icons ?? []) }
        }
        drawState.begin(signature: key)
        if still {
            guard let composite = pipelines.render(plan, backdrop: backdrop, overlay: target, keepComposite: true, press: press, content: content, rimmed: rimmed, finish: finish, lensed: lensedContent) else { return false }
            lastGPUSeconds = CACurrentMediaTime() - gpu
            let image = LoomShaders.readBack(plan.lensed != nil ? target : composite)
            output.contents = space.name == LoomMetalGlassSpace.sRGB.name ? image : image?.copy(colorSpace: space.cgSpace)
            drawState.finish()
            for glass in current { glass.shownHighlight = glass.highlight }
            showIcons()
            place(plan, owner: owner, root: root, scale: scale, live: false)
            return true
        }
        if waits {
            let frame = targets.advance()
            latest = (target, plan.originPixels)
            guard pipelines.render(plan, backdrop: backdrop, overlay: target, keepComposite: false, press: press, content: content, rimmed: rimmed, finish: finish, lensed: lensedContent) != nil else { return false }
            lastGPUSeconds = CACurrentMediaTime() - gpu
            for (glass, highlight) in zip(current, highlights) { glass.shownHighlight = highlight }
            frame.present(on: output)
            place(plan, owner: owner, root: root, scale: scale, live: true)
            showIcons()
            drawState.finish()
            LoomLayerTransaction.flush()
            return true
        }
        let before = (latest: latest, next: targets.next)
        let frame = targets.advance()
        drawState.submit()
        latest = (target, plan.originPixels)
        guard pipelines.render(plan, backdrop: backdrop, overlay: target, keepComposite: false, press: press, content: content, rimmed: rimmed, finish: finish, lensed: lensedContent, buffer: batch?.buffer ?? stack?.buffer, completion: { [weak self, weak owner, weak root] ok, seconds in
            guard let self else { return }
            self.drawState.complete()
            self.lastGPUSeconds = seconds
            guard ok, let owner, let root, self.owner === owner else { return }
            for (glass, highlight) in zip(self.current, highlights) { glass.shownHighlight = highlight }
            LoomLayerTransaction.begin(animated: false)
            frame.present(on: self.output)
            self.place(plan, owner: owner, root: root, scale: scale, live: true)
            showIcons()
            LoomLayerTransaction.commit()
        }) != nil else {
            drawState.rejectSubmission()
            (latest, targets.next) = before
            return false
        }
        drawState.finish()
        return true
    }

    @available(macOS 10.14, *)
    private func compose(_ stack: LoomMetalGlassStack, root: CALayer, plan: Plan, scale: CGFloat, background: CGColor, space: LoomMetalGlassSpace,
                         skipped: Set<ObjectIdentifier>, waits: Bool, on pipelines: LoomMetalGlassPipelines) -> MTLTexture? {
        guard let owner, let beneath = stack.lower.owner, let glass = stack.lower.latest, let content = stack.lower.lensedLatest,
              let below = capture(into: seen, root: root, stop: beneath, plan: plan, scale: scale, background: background, space: space, skipped: skipped, still: false, reaching: true, on: pipelines),
              let above = capture(into: between, root: root, stop: owner, plan: plan, scale: scale, background: CGColor(gray: 0, alpha: 0), space: space,
                                  skipped: skipped.union(stack.fade.earlier), still: false, hollow: stack.fade.shared.count, reaching: true, on: pipelines),
              let cb = waits ? pipelines.queue.makeCommandBuffer() : stack.buffer.commandBuffer else { return nil }
        func offset(_ origin: [Int]) -> [Int] { [origin[0] - plan.originPixels[0], origin[1] - plan.originPixels[1]] }
        let out = pipelines.stack(cb, below: below, glass: (glass.texture, offset(glass.origin)), content: (content.texture, offset(content.origin)),
                                  opacity: stack.fade.opacity, above: above, owner: self)
        if waits { pipelines.submit(cb) }
        return out
    }

    @available(macOS 10.14, *)
    private func capture(into slot: LoomMetalGlassKeptBackdrop, root: CALayer, stop owner: CALayer, plan: Plan, scale: CGFloat, background: CGColor,
                         space: LoomMetalGlassSpace, skipped: Set<ObjectIdentifier>, still: Bool, hollow: Int = 0, reaching: Bool = false, on pipelines: LoomMetalGlassPipelines) -> MTLTexture? {
        let canvas = [plan.originPixels[0], plan.originPixels[1], plan.width, plan.height]
        let keeps = LoomMetalGlass.keepsCaptures && !still
        var area = canvas, settled = false
        if keeps, let kept = slot.kept, signature(of: kept.area, root: root, stop: owner, scale: scale, background: background, space: space, skipped: skipped) == kept.signature {
            if !MetalGlassBackdropArea.contains(kept.area, canvas) {
                area = MetalGlassBackdropArea.grown(kept.area, to: canvas, within: plan.rootPixels, reaching: reaching)
            } else if kept.settled, let texture = pipelines.keptBackdrop(of: slot.keeper, width: kept.area[2], height: kept.area[3]) {
                lastCopiedLayers = 0
                return cut(texture, area: kept.area, canvas: canvas, owner: slot.cropper, on: pipelines)
            } else {
                (area, settled) = (kept.area, true)
            }
        }
        slot.kept = nil
        let rect = MetalGlassSharedCapture.frame(of: area, scale: scale)
        let limit = LoomLayerCopyLimit(stop: owner, skipped: skipped, clip: rect)
        guard let copy = LoomLayerCopy(root, presentation: !still, limit: limit),
              let made = pipelines.capture(origin: rect.origin, width: area[2], height: area[3], scale: scale, background: background, space: space.cgSpace,
                                           owner: slot.keeper, make: { LoomMetalGlassGroup.hollowed(copy.make(), depth: hollow) }) else { return nil }
        lastCopiedLayers = limit.copied
        if keeps, let signature = signature(of: area, root: root, stop: owner, scale: scale, background: background, space: space, skipped: skipped) {
            slot.kept = (area, signature, settled)
        }
        return area == canvas ? made : cut(made, area: area, canvas: canvas, owner: slot.cropper, on: pipelines)
    }

    private static func hollowed(_ copy: CALayer, depth: Int) -> CALayer {
        var next: CALayer? = copy
        for _ in 0..<depth {
            next?.backgroundColor = nil
            next?.contents = nil
            next?.borderWidth = 0
            next?.shadowOpacity = 0
            next = next?.sublayers?.first
        }
        return copy
    }

    @available(macOS 10.14, *)
    private func cut(_ texture: MTLTexture, area: [Int], canvas: [Int], owner: AnyObject, on pipelines: LoomMetalGlassPipelines) -> MTLTexture? {
        if area == canvas { return texture }
        guard let cb = pipelines.queue.makeCommandBuffer(),
              let out = pipelines.crop(cb, from: texture, at: [canvas[0] - area[0], canvas[1] - area[1]], width: canvas[2], height: canvas[3], owner: owner) else { return nil }
        pipelines.submit(cb)
        return out
    }

    private func signature(of area: [Int], root: CALayer, stop owner: CALayer, scale: CGFloat, background: CGColor, space: LoomMetalGlassSpace,
                           skipped: Set<ObjectIdentifier>) -> Int? {
        let limit = LoomLayerCopyLimit(stop: owner, skipped: skipped, clip: MetalGlassSharedCapture.frame(of: area, scale: scale))
        var h = Hasher()
        h.combine(LoomMetalGlass.revision)
        h.combine(area)
        h.combine(scale)
        h.combine(background)
        h.combine(space.name)
        var reached = false, path = [root], stamped = 0
        func visit(_ l: CALayer, _ clip: CGRect?) -> Bool {
            if LoomMetalGlassGroup.paints(l) {
                while stamped < path.count {
                    guard LoomMetalGlassGroup.stamp(path[stamped], into: &h) else { return false }
                    stamped += 1
                }
            }
            for c in l.sublayers ?? [] {
                if reached { break }
                if c === owner {
                    reached = true
                    break
                }
                let check = limit.excludes(c, in: l, clip: clip)
                if check.skip { continue }
                path.append(c)
                guard visit(c, check.clip) else { return false }
                path.removeLast()
            }
            if stamped == path.count {
                h.combine(0)
                stamped -= 1
            }
            return true
        }
        guard visit(root, MetalGlassSharedCapture.frame(of: area, scale: scale)) else { return nil }
        return h.finalize()
    }

    private static let unstampedKinds: [AnyClass] = [CATextLayer.self, CAReplicatorLayer.self, CAEmitterLayer.self, CAMetalLayer.self, CATiledLayer.self]

    private static func paints(_ c: CALayer) -> Bool {
        c.contents != nil || (c.backgroundColor?.alpha ?? 0) > 0 || c.borderWidth > 0 || c.shadowOpacity > 0 || c.needsDisplay()
            || c.animationKeys()?.isEmpty == false || c.filters?.isEmpty == false || c.backgroundFilters?.isEmpty == false || c.compositingFilter != nil
            || c is CAShapeLayer || c is CAGradientLayer || unstampedKinds.contains { c.isKind(of: $0) }
    }

    private static func stamp(_ c: CALayer, into h: inout Hasher) -> Bool {
        guard !unstampedKinds.contains(where: { c.isKind(of: $0) }), !hash(c, into: &h), !c.needsDisplay(), c.filters?.isEmpty != false, c.backgroundFilters?.isEmpty != false, c.compositingFilter == nil else { return false }
        if let contents = c.contents {
            let type = CFGetTypeID(contents as CFTypeRef)
            guard type == CGImage.typeID || type == IOSurfaceGetTypeID() else { return false }
        }
        h.combine(c.bounds.minX)
        h.combine(c.bounds.minY)
        h.combine(c.anchorPoint.x)
        h.combine(c.anchorPoint.y)
        h.combine(c.zPosition)
        h.combine(transform: c.sublayerTransform)
        h.combine(c.contentsGravity.rawValue)
        h.combine(c.contentsRect.minX)
        h.combine(c.contentsRect.minY)
        h.combine(c.contentsRect.width)
        h.combine(c.contentsRect.height)
        h.combine(c.contentsCenter.minX)
        h.combine(c.contentsCenter.minY)
        h.combine(c.contentsCenter.width)
        h.combine(c.contentsCenter.height)
        h.combine(c.contentsScale)
        h.combine(c.magnificationFilter.rawValue)
        h.combine(c.minificationFilter.rawValue)
        h.combine(c.borderColor)
        h.combine(c.borderWidth)
        h.combine(c.cornerRadius)
        if #available(macOS 10.15, *) { h.combine(c.cornerCurve.rawValue) }
        h.combine(c.maskedCorners.rawValue)
        h.combine(c.masksToBounds)
        h.combine(c.isDoubleSided)
        h.combine(c.isGeometryFlipped)
        h.combine(c.shadowColor)
        h.combine(c.shadowOpacity)
        h.combine(c.shadowOffset.width)
        h.combine(c.shadowOffset.height)
        h.combine(c.shadowRadius)
        h.combine(c.shadowPath)
        h.combine(c.allowsGroupOpacity)
        h.combine(c.shouldRasterize)
        h.combine(c.rasterizationScale)
        if let shape = c as? CAShapeLayer {
            h.combine(shape.path)
            h.combine(shape.fillColor)
            h.combine(shape.fillRule.rawValue)
            h.combine(shape.strokeColor)
            h.combine(shape.lineWidth)
            h.combine(shape.lineCap.rawValue)
            h.combine(shape.lineJoin.rawValue)
            h.combine(shape.miterLimit)
            h.combine(shape.strokeStart)
            h.combine(shape.strokeEnd)
            h.combine(shape.lineDashPattern)
            h.combine(shape.lineDashPhase)
        }
        if let gradient = c as? CAGradientLayer {
            for color in gradient.colors ?? [] { h.combine(CFHash(color as CFTypeRef)) }
            h.combine(gradient.locations)
            h.combine(gradient.startPoint.x)
            h.combine(gradient.startPoint.y)
            h.combine(gradient.endPoint.x)
            h.combine(gradient.endPoint.y)
            h.combine(gradient.type.rawValue)
        }
        guard let mask = c.mask else { return true }
        func whole(_ layer: CALayer) -> Bool {
            stamp(layer, into: &h) && (layer.sublayers ?? []).allSatisfy(whole)
        }
        return whole(mask)
    }

    func glasses(pressedIn root: CALayer, plan: Plan, live: Bool) -> [(MetalGlassPress.State, CGRect, Double)] {
        current.compactMap { g in
            g.pressed(in: root, live: live).map { ($0.state, $0.frame.offsetBy(dx: -plan.canvas.minX, dy: -plan.canvas.minY), $0.radius) }
        }
    }

    private func place(_ plan: Plan, owner: CALayer, root: CALayer, scale: CGFloat, live: Bool) {
        let frame: CGRect
        if live, let p = owner.presentation(), let r = root.presentation() {
            frame = p.convert(plan.canvas, from: r)
        } else {
            frame = owner.convert(plan.canvas, from: root)
        }
        if output.frame != frame { output.frame = frame }
        if output.contentsScale != scale { output.contentsScale = scale }
        attach(to: owner)
        var masked = current.count == 1 && (current.first?.look.clip == true || !usesField) ? current.first?.path : nil
        if let path = masked, !LoomMetalGlassGroup.fillable(path, scale: Double(scale)) { masked = nil }
        if masked == nil, current.count == 1, let g = current.first, g.look.clip, let l = g.layer {
            let r = min(g.look.radius * CGFloat(g.pressState?.scale ?? 1), min(l.bounds.width, l.bounds.height) / 2)
            masked = CGPath(roundedRect: l.bounds, cornerWidth: r, cornerHeight: r, transform: nil)
        }
        if let path = masked, let l = current.first?.layer {
            let mask = output.mask as? LoomGlassOutlineMask ?? LoomGlassOutlineMask()
            let at = owner.convert(CGPoint.zero, from: l)
            var shift = CGAffineTransform(translationX: at.x - frame.minX, y: at.y - frame.minY)
            mask.frame = CGRect(origin: .zero, size: frame.size)
            mask.path = path.copy(using: &shift)
            if output.mask !== mask { output.mask = mask }
        } else if output.mask != nil {
            output.mask = nil
        }
    }
}

extension LoomMetalGlassGroup.Plan {
    init(_ core: MetalGlassPlan) {
        root = core.root
        scene = core.scene
        pyramid = core.pyramid
        geometry = core.geometry
        canvas = CGRect(x: core.canvas[0], y: core.canvas[1], width: core.canvas[2], height: core.canvas[3])
        originPixels = core.originPixels
        rootPixels = core.rootPixels
        width = core.width
        height = core.height
    }
}

extension CALayer: TabInkLayer {}

final class LoomInkedIconMask: LoomActionlessCALayer {}

extension LoomTabIconInk where Layer == CALayer {
    convenience init() {
        self.init { LoomInkedIconMask() }
    }

    func snapshot(in root: CALayer, live: Bool) -> TabInkSnapshot<CALayer> {
        snapshot(in: root, frame: { LoomMetalGlassGroup.rootFrame($0, in: root, live: live) }) { layer, changed in
            [layer.observe(\.contents) { _, _ in changed() }, layer.observe(\.sublayers) { _, _ in changed() }]
        }
    }

    static func bare(_ icon: CALayer, live: Bool) -> CALayer? {
        guard let layer = LoomLayerCopy(icon, presentation: live)?.make() else { return nil }
        if icon.mask is LoomInkedIconMask { layer.mask = nil }
        return layer
    }
}

final class MetalTabInkMasks {
    private var cache = TabInkMaskCache<MTLTexture>()
    private let owners = (CALayer(), CALayer())

    @available(macOS 10.14, *)
    func render(_ snapshot: TabInkSnapshot<CALayer>, plan: LoomMetalGlassGroup.Plan, highlight: (CGRect, Double),
                scale: CGFloat, space: CGColorSpace, live: Bool, pipelines: LoomMetalGlassPipelines) -> (inside: MTLTexture, outside: MTLTexture)? {
        guard !snapshot.icons.isEmpty else { return nil }
        let capture = LoomCaptureCanvas(width: plan.width, height: plan.height, scale: scale)
        let layout = TabInkMaskPlan(canvas: plan.canvas, capture: capture, highlight: highlight)
        return cache.resolve(layout, signature: snapshot.signature, active: snapshot.active) {
            let outline = CGPath(roundedRect: layout.outline, cornerWidth: layout.corner.width, cornerHeight: layout.corner.height, transform: nil)
            let copies = snapshot.icons.compactMap { icon in
                LoomLayerCopy(icon.layer, presentation: live).map { ($0, layout.placement(frame: icon.frame, bounds: icon.bounds)) }
            }
            guard !copies.isEmpty else { return nil }
            return layout.masks { pass, outer in
                pipelines.capture(origin: .zero, width: capture.width, height: capture.height, scale: capture.scale,
                                  background: CGColor(gray: 0, alpha: 0), space: space, owner: pass == .inside ? owners.0 : owners.1) {
                    let sheet = LoomLensLayers.plain(), fill = LoomLensLayers.plain(), shape = LoomLensLayers.plain()
                    for layer in [sheet, fill, shape] { layer.frame = layout.area }
                    for (source, placement) in copies {
                        let copy = source.make()
                        copy.mask = nil
                        copy.anchorPoint = .zero
                        copy.transform = CATransform3DMakeScale(placement.scale.width, placement.scale.height, 1)
                        copy.position = placement.position
                        shape.addSublayer(copy)
                    }
                    fill.backgroundColor = CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 1, 1, 1])
                    fill.mask = shape
                    let window = CAShapeLayer(), path = CGMutablePath()
                    if let outer { path.addRect(outer) }
                    path.addPath(outline)
                    window.path = path
                    window.fillRule = pass == .outside ? .evenOdd : .nonZero
                    sheet.mask = window
                    sheet.addSublayer(fill)
                    let holder = LoomLensLayers.plain()
                    holder.addSublayer(sheet)
                    return holder
                }
            }
        }
    }
}

private let pageLayerClass: AnyClass? = NSClassFromString("LoomDisplayLayer")

extension CALayer: MetalGlassCaptureLayer {
    var glassKind: MetalGlassLayerKind {
        if type(of: self) == LoomLayer.self || type(of: self) == CALayer.self || type(of: self) == pageLayerClass { return .plain }
        return self is TextLayer || self is ImageLayer || self is LiveTextLayer || self is LoomMetalGlassLayer ? .measured : .unknown
    }

    var glassContents: MetalGlassLayerContents {
        guard let contents else { return .none }
        guard CFGetTypeID(contents as CFTypeRef) == CGImage.typeID else { return .unknown }
        let image = contents as! CGImage
        return .image(width: image.width, height: image.height)
    }

    var fitsGlassContents: Bool { contentsGravity == .resize || contentsGravity == .resizeAspect }
    var fillsGlass: Bool { backgroundColor != nil }
    var filtersGlass: Bool { filters?.isEmpty == false }
    var filtersGlassBackdrop: Bool { backgroundFilters?.isEmpty == false }
    var blendsGlass: Bool { compositingFilter != nil }
    var glassTransform: LoomTransform3D { LoomTransform3D(transform) }
}

@available(macOS 10.14, *)
final class LoomMetalGlassBatch {
    private struct Glass {
        let group: LoomMetalGlassGroup
        let plan: LoomMetalGlassGroup.Plan
        var content: MetalGlassContent?
    }

    private let pipelines: LoomMetalGlassPipelines
    private let root: CALayer
    private let scale: CGFloat
    private let background: CGColor
    private let space: LoomMetalGlassSpace
    private let skipped: Set<ObjectIdentifier>
    private var layout = MetalGlassBatchLayout<Glass>()
    private var index: [ObjectIdentifier: Int] = [:]
    private var planned = false
    private var shared: (texture: MTLTexture, origin: [Int])?
    let buffer: LoomMetalGlassBuffer
    private var outputs = Set<ObjectIdentifier>()
    private(set) var copiedLayers = 0

    init?(_ groups: [LoomMetalGlassGroup], root: CALayer, scale: CGFloat, background: CGColor, space: LoomMetalGlassSpace, skipped: Set<ObjectIdentifier>) {
        guard groups.count > 1, let pipelines = LoomMetalGlassPipelines.shared else { return nil }
        self.pipelines = pipelines
        buffer = LoomMetalGlassBuffer(pipelines)
        self.root = root
        self.scale = scale
        self.background = background
        self.space = space
        self.skipped = skipped
        let owners = groups.compactMap { g in g.owner.map { (layer: $0 as CALayer, glass: g) } }
        outputs = layout.collect(owners, in: root, skipped: skipped, scale: scale, frame: { LoomMetalGlassGroup.rootFrame($0, in: root, live: true) }) { g in
            g.plan(root: root, scale: scale, live: true, gamma: space.gamma).map { plan in
                MetalGlassCandidate(glass: Glass(group: g, plan: plan), output: ObjectIdentifier(g.output), canvas: plan.canvas, origin: plan.originPixels,
                                    width: plan.width, height: plan.height, isApart: plan.lensed != nil || g.masksOutput)
            }
        }
        guard layout.members.count > 1 else { return nil }
        for (i, member) in layout.members.enumerated() { index[ObjectIdentifier(member.glass.group)] = i }
    }

    func contains(_ g: LoomMetalGlassGroup) -> Bool { index[ObjectIdentifier(g)] != nil }

    func plan(_ g: LoomMetalGlassGroup) -> LoomMetalGlassGroup.Plan? { index[ObjectIdentifier(g)].map { layout.members[$0].glass.plan } }

    func hashGlassesBelow(_ g: LoomMetalGlassGroup, into h: inout Hasher) {
        guard let i = index[ObjectIdentifier(g)] else { return }
        for j in layout.members[i].below {
            h.combine(ObjectIdentifier(layout.members[j].glass.group))
            h.combine(layout.members[j].glass.group.draws)
            h.combine(layout.members[j].clip)
        }
    }

    func content(_ g: LoomMetalGlassGroup) -> MetalGlassContent? { index[ObjectIdentifier(g)].map(content(at:)) }

    private func content(at i: Int) -> MetalGlassContent {
        if let known = layout.members[i].glass.content { return known }
        let g = layout.members[i].glass.group
        var h = Hasher()
        let active = g.hash(root: root, plan: layout.members[i].glass.plan, skipped: skipped.union(outputs), into: &h)
        h.combine(space.name)
        let made = MetalGlassContent(key: h.finalize(), active: active, isDirty: g.dirty, drawnKey: g.contentKey, hasOutput: g.output.contents != nil)
        layout.members[i].glass.content = made
        return made
    }

    func backdrop(_ g: LoomMetalGlassGroup) -> MTLTexture? {
        guard let i = index[ObjectIdentifier(g)], let cb = buffer.commandBuffer else { return nil }
        let plan = layout.members[i].glass.plan
        if !planned { capture() }
        let out: MTLTexture
        if let shared, let cropped = pipelines.crop(cb, from: shared.texture, at: [plan.originPixels[0] - shared.origin[0], plan.originPixels[1] - shared.origin[1]],
                                                    width: plan.width, height: plan.height, owner: g) {
            out = cropped
        } else {
            guard let own = capture([plan.originPixels[0], plan.originPixels[1], plan.width, plan.height], owner: g) else { return nil }
            out = own
        }
        let below = layout.members[i].below.compactMap { j in
            layout.members[j].glass.group.latest.map { l in (texture: l.texture, place: layout.placement(of: j, drawnAt: l.origin, in: i)) }
        }
        return below.isEmpty || pipelines.over(cb, below, onto: out) ? out : nil
    }

    private func capture() {
        planned = true
        var stale = MetalGlassSharedCapture()
        for i in layout.members.indices {
            let isStale = content(at: i).stale
            stale.add(i, of: layout, isStale: isStale)
        }
        guard let area = stale.area, let texture = capture(area, owner: root) else { return }
        shared = (texture, [area[0], area[1]])
    }

    private func capture(_ px: [Int], owner: AnyObject) -> MTLTexture? {
        guard let first = layout.members.first?.glass, let stop = first.group.owner else { return nil }
        let area = MetalGlassSharedCapture.frame(of: px, scale: CGFloat(first.plan.root.scale))
        let limit = LoomLayerCopyLimit(stop: stop, skipped: skipped, clip: area)
        guard let copy = LoomLayerCopy(root, presentation: true, limit: limit) else { return nil }
        copiedLayers = limit.copied
        return pipelines.capture(copy, origin: area.origin, width: px[2], height: px[3], scale: scale, background: background, space: space.cgSpace, owner: owner)
    }
}

@available(macOS 10.14, *)
final class LoomMetalGlassBuffer {
    private let pipelines: LoomMetalGlassPipelines
    private var made: MTLCommandBuffer?
    private var held: Int?
    var completions: [(Bool, Double) -> Void] = []

    init(_ pipelines: LoomMetalGlassPipelines) { self.pipelines = pipelines }

    var commandBuffer: MTLCommandBuffer? {
        if made == nil {
            made = pipelines.queue.makeCommandBuffer()
            if made != nil { held = pipelines.holdTextures() }
        }
        return made
    }

    func commit() {
        guard let cb = made else { return }
        let done = completions
        cb.addCompletedHandler { cb in
            let ok = cb.error == nil
            let seconds = cb.loomGPUSeconds / Double(max(1, done.count))
            DispatchQueue.main.async {
                LoomLayerTransaction.begin()
                for completion in done { completion(ok, seconds) }
                LoomLayerTransaction.commit()
            }
        }
        pipelines.submit(cb, holding: held)
    }
}

struct LoomMetalGlassTargets {
    struct Frame {
        fileprivate let surface: IOSurface

        func present(on layer: CALayer) {
            layer.contents = surface
        }
    }

    private var ring = LoomSurfaceRing<IOSurface>()
    var next: Int {
        get { ring.next }
        set { ring.next = newValue }
    }

    mutating func clear() {
        ring.clear()
    }

    @available(macOS 10.14, *)
    mutating func texture(for plan: LoomMetalGlassGroup.Plan, on device: MTLDevice, space: LoomMetalGlassSpace? = nil, resetOnResize: Bool = true) -> MTLTexture? {
        let width = plan.width, height = plan.height
        let surface = ring.current(space: space?.name, restarts: resetOnResize, fits: { $0.width == width && $0.height == height }, make: {
            let colorSpace = space.map { $0.cgSpace.copyPropertyList() } ?? LoomShaders.stillColorSpace
            return LoomShaders.shared.makeStillTarget(width: width, height: height, space: colorSpace)?.0
        })
        guard let surface else { return nil }
        return device.makeTexture(descriptor: LoomMetalGlassPipelines.surfaceDescriptor(width, height), iosurface: surface, plane: 0)
    }

    mutating func advance() -> Frame {
        Frame(surface: ring.advance())
    }
}

struct LoomMetalGlassSpace {
    let name: String
    let cgSpace: CGColorSpace
    let gamma: Double

    static let sRGB = LoomMetalGlassSpace(name: "sRGB", cgSpace: LoomRasterSpace.sRGB, gamma: 2.2)

    static func of(_ space: CGColorSpace?) -> LoomMetalGlassSpace {
        guard let space, space.model == .rgb else { return .sRGB }
        let name = (space.name as String?) ?? (space.copyICCData().map { "icc\(($0 as Data).hashValue)" } ?? "")
        if name.isEmpty || name == (CGColorSpace.sRGB as String) { return .sRGB }
        return LoomMetalGlassSpace(name: name, cgSpace: space, gamma: estimatedGamma(space) ?? 2.2)
    }

    private static var recent: (space: CGColorSpace, made: LoomMetalGlassSpace)?

    static func shown(_ display: CGColorSpace?) -> LoomMetalGlassSpace {
        guard let space = LoomMetalGlass.workingSpace ?? display else { return .sRGB }
        if let recent, CFEqual(recent.space, space) { return recent.made }
        let made = LoomMetalGlassSpace.of(space)
        recent = (space, made)
        return made
    }

    static func estimatedGamma(_ space: CGColorSpace) -> Double? {
        guard space.copyICCData() != nil, let linear = CGColorSpace(name: CGColorSpace.extendedLinearSRGB) else { return nil }
        func g(_ v: CGFloat) -> Double? {
            guard let c = CGColor(colorSpace: space, components: [v, v, v, 1])?.converted(to: linear, intent: .defaultIntent, options: nil),
                  let comps = c.components, comps.count >= 3, comps[1] > 0 else { return nil }
            return log(Double(comps[1])) / log(Double(v))
        }
        guard let a = g(0.25), let b = g(0.5), let c = g(0.75), abs(a - c) < 1e-3 else { return nil }
        return (b * 1000).rounded() / 1000
    }
}

struct LoomMetalGlassWeak {
    weak var glass: LoomMetalGlass?
    init(_ g: LoomMetalGlass) { glass = g }
}

typealias LoomMetalGlassBoard = LoomGlassBoard<LoomMetalGlassGroup, LoomGlassSegmentedControl>

extension LoomMetalGlassGroup: LoomGlassBoardMember {
    var isMounted: Bool { owner != nil && !current.isEmpty }
    var isBusy: Bool { lastActive || current.contains { $0.pressLink != nil } }

    func follow(keyWindow: Bool) -> Bool {
        var changed = false
        for glass in current where glass.look.keyWindow != keyWindow {
            glass.look.keyWindow = keyWindow
            changed = true
        }
        return changed
    }
}

extension LoomGlassSegmentedControl: LoomGlassBoardMember {
    var isMounted: Bool { host?.superlayer != nil }

    func follow(keyWindow: Bool) -> Bool {
        guard key != keyWindow else { return false }
        key = keyWindow
        return true
    }
}

@available(macOS 10.14, *)
final class LoomMetalGlassPipelines {
    private static var made = false
    private static var instance: LoomMetalGlassPipelines?
    static var shared: LoomMetalGlassPipelines? {
        if made { return instance }
        made = true
        instance = LoomMetalGlassPipelines()
        return instance
    }

    let device: MTLDevice
    let queue: MTLCommandQueue
    let library: MTLLibrary
    let kernels: MTLLibrary
    let compiledAtRunTime: Bool
    private var pipelines: [String: MTLRenderPipelineState] = [:]
    private var computes: [String: MTLComputePipelineState] = [:]
    var textures = LoomTextureCache<MTLTexture>(floor: 16 << 20)
    static var idleRelease = 3.0
    private var release = MetalGlassTextureRelease()
    private var renderer: CARenderer?
    private var rendererSpace: CGColorSpace?
    private(set) var fields: [String: [(path: CGPath, texture: MTLTexture)]] = [:]
    static var forceFetchFree = false
    private(set) lazy var deviceFetches = LoomMetalGlassPipelines.fetches(device)

    static var forceUncompressed = false
    private lazy var deviceCompresses: Bool = {
        guard #available(macOS 12.5, *) else { return false }
        return device.supportsFamily(.apple8)
    }()

    var compresses: Bool { deviceCompresses && !LoomMetalGlassPipelines.forceUncompressed }

    static func fetches(_ device: MTLDevice) -> Bool {
        if #available(macOS 10.15, *) { return device.supportsFamily(.apple1) }
        return false
    }

    var framebufferFetch: Bool { deviceFetches && !LoomMetalGlassPipelines.forceFetchFree }
    var gcOrigin: [Float] = [0, 0, 1]
    private lazy var parked: MTLTexture? = device.makeTexture(descriptor: LoomMetalGlassPipelines.surfaceDescriptor(1, 1))
    private(set) lazy var noField: MTLTexture? = {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba16Float, width: 1, height: 1, mipmapped: false)
        d.usage = .shaderRead
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        t.replace(region: MTLRegionMake2D(0, 0, 1, 1), mipmapLevel: 0, withBytes: [UInt8](repeating: 0, count: 8), bytesPerRow: 8)
        return t
    }()

    private init?() {
        guard let device = LoomShaders.shared.device, let queue = LoomShaders.shared.queue else { return nil }
        self.device = device
        self.queue = queue
        if let bundled = LoomShaders.builtinBundle().flatMap({ try? device.makeDefaultLibrary(bundle: $0) }),
           bundled.makeFunction(name: "glass_frag") != nil, bundled.makeFunction(name: "lg_capture") != nil, bundled.makeFunction(name: "gc_vibrant_frag") != nil, bundled.makeFunction(name: "loom_glass_diff_frag") != nil {
            library = bundled
            kernels = bundled
            compiledAtRunTime = false
        } else {
            let options = MTLCompileOptions()
            options.fastMathEnabled = true
            guard let glass = LoomShaders.source("LoomMetalGlass"), let levels = LoomShaders.source("LoomMetalGlassPyramid"),
                  let compiled = try? device.makeLibrary(source: LoomMetalGlassPipelines.fetches(device) ? glass : MetalGlassFetchFree.program(glass), options: options),
                  let pyramid = try? device.makeLibrary(source: levels, options: options) else { return nil }
            library = compiled
            kernels = pyramid
            compiledAtRunTime = true
        }
    }

    static func surfaceDescriptor(_ width: Int, _ height: Int) -> MTLTextureDescriptor {
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: width, height: height, mipmapped: false)
        d.usage = [.shaderRead, .renderTarget]
        return d
    }

    func pipeline(_ vertex: String, _ fragment: String, _ format: MTLPixelFormat, blend: Bool, overlay: MTLPixelFormat? = nil, writesOverlay: Bool = false,
                  from library: MTLLibrary? = nil) -> MTLRenderPipelineState? {
        let key = "\(vertex)/\(fragment)/\(format.rawValue)/\(blend)/\(overlay?.rawValue ?? 0)"
        if let p = pipelines[key] { return p }
        let library = library ?? self.library
        let d = MTLRenderPipelineDescriptor()
        d.vertexFunction = library.makeFunction(name: vertex)
        d.fragmentFunction = library.makeFunction(name: fragment)
        guard d.vertexFunction != nil, d.fragmentFunction != nil, let a = d.colorAttachments[0] else { return nil }
        a.pixelFormat = format
        if let overlay {
            d.colorAttachments[1].pixelFormat = overlay
            if writesOverlay { a.writeMask = [] } else { d.colorAttachments[1].writeMask = [] }
        }
        if blend { a.blendOver() }
        guard let p = try? device.makeRenderPipelineState(descriptor: d) else { return nil }
        pipelines[key] = p
        return p
    }

    func compute(_ name: String) -> MTLComputePipelineState? {
        if let p = computes[name] { return p }
        guard let f = kernels.makeFunction(name: name), let p = try? device.makeComputePipelineState(function: f) else { return nil }
        computes[name] = p
        return p
    }

    func cached(_ role: String, _ w: Int, _ h: Int, _ format: MTLPixelFormat, mips: Int = 1, writable: Bool = false, memoryless: Bool = false) -> MTLTexture? {
        let key = Self.textureKey(role, w, h, format, mips: mips, writable: writable, memoryless: memoryless)
        if let t = textures.value(key) { return t }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: format, width: w, height: h, mipmapped: mips > 1)
        d.mipmapLevelCount = mips
        d.usage = writable ? [.shaderRead, .shaderWrite, .pixelFormatView] : [.shaderRead, .renderTarget, .pixelFormatView]
        d.storageMode = .private
        if memoryless, #available(macOS 11.0, *) {
            d.usage = .renderTarget
            d.storageMode = .memoryless
        }
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        _ = textures.insert(key, t, bytes: t.allocatedSize)
        return t
    }

    private static func textureKey(_ role: String, _ w: Int, _ h: Int, _ format: MTLPixelFormat, mips: Int = 1, writable: Bool = false, memoryless: Bool = false) -> String {
        "\(role)/\(w)x\(h)/\(format.rawValue)/\(mips)/\(writable)/\(memoryless)"
    }

    private static func backdropRole(_ owner: AnyObject?) -> String { "backdrop.\(owner.map { ObjectIdentifier($0).hashValue } ?? 0)" }

    func keptBackdrop(of owner: AnyObject, width: Int, height: Int) -> MTLTexture? {
        textures.value(Self.textureKey(Self.backdropRole(owner), width, height, .bgra8Unorm))
    }

    func lossyTexture(_ plan: MetalGlassLossyTexture) -> MTLTexture? {
        if let t = textures.value(plan.key) { return t }
        let d = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: plan.width, height: plan.height, mipmapped: plan.mips > 1)
        d.mipmapLevelCount = plan.mips
        d.usage = [.shaderRead, .renderTarget]
        d.storageMode = .private
        if compresses, #available(macOS 12.5, *) { d.compressionType = .lossy }
        guard let t = device.makeTexture(descriptor: d) else { return nil }
        _ = textures.insert(plan.key, t, bytes: t.allocatedSize)
        return t
    }

    private func level(_ cb: MTLCommandBuffer, _ fragment: String, from source: MTLTexture, into target: MTLTexture, level l: Int = 0, parameters: [Int32]? = nil, values: [Float] = []) -> Bool {
        guard let state = pipeline("lg_level_vert", fragment, target.pixelFormat, blend: false, from: kernels) else { return false }
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = target
        rp.colorAttachments[0].level = l
        rp.colorAttachments[0].loadAction = .dontCare
        rp.colorAttachments[0].storeAction = .store
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rp) else { return false }
        enc.setRenderPipelineState(state)
        enc.setFragmentTexture(source, index: 0)
        if let parameters { enc.setFragmentBytes(parameters, length: parameters.count * 4, index: 0) } else { enc.setFragmentBytes(values, length: values.count * 4, index: 0) }
        enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        enc.endEncoding()
        return true
    }

    private func bringBack(_ enc: MTLComputeCommandEncoder, _ lossy: MTLTexture, level l: Int, flip: Bool, into target: MTLTexture) -> Bool {
        guard let back = compute("lg_level_back") else { return false }
        let p: [UInt32] = [flip ? 1 : 0, UInt32(l)]
        enc.setComputePipelineState(back)
        enc.setTexture(lossy, index: 0)
        enc.setTexture(target, index: 1)
        enc.setBytes(p, length: 8, index: 0)
        dispatch(enc, target.width, target.height)
        return true
    }

    func beginPass() { textures.beginPass() }

    func holdTextures() -> Int { textures.submit() }

    @discardableResult
    func submit(_ cb: MTLCommandBuffer, holding held: Int? = nil) -> Int {
        let serial = textures.submit()
        cb.addCompletedHandler { [weak self] _ in
            DispatchQueue.main.async {
                self?.textures.complete(serial)
                if let held { self?.textures.complete(held) }
            }
        }
        cb.commit()
        if let delay = release.used(at: CACurrentMediaTime(), delay: LoomMetalGlassPipelines.idleRelease) { scheduleRelease(after: delay) }
        return serial
    }

    private func finish(_ cb: MTLCommandBuffer, _ out: MTLTexture, _ completion: ((Bool, Double) -> Void)?) -> MTLTexture? {
        guard let completion else {
            finish(cb)
            return cb.error == nil ? out : nil
        }
        cb.addCompletedHandler { done in
            let ok = done.error == nil
            let seconds = done.loomGPUSeconds
            DispatchQueue.main.async { completion(ok, seconds) }
        }
        submit(cb)
        return out
    }

    func finish(_ cb: MTLCommandBuffer) {
        let serial = submit(cb)
        cb.waitUntilCompleted()
        textures.complete(serial)
    }

    private func scheduleRelease(after delay: Double) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self else { return }
            if let rest = self.release.waited(until: CACurrentMediaTime(), delay: LoomMetalGlassPipelines.idleRelease) {
                self.scheduleRelease(after: rest)
            } else {
                self.releaseIdle()
            }
        }
    }

    func releaseIdle() {
        _ = textures.removeIdle()
        fields.removeAll()
        if let parked { renderer?.setDestination(parked) }
    }

    func purge() {
        textures = LoomTextureCache(floor: textures.floor)
        fields.removeAll()
        renderer = nil
    }

    static func steps(_ path: CGPath, rect: CGRect? = nil) -> [MetalGlassPathSDF.Step] {
        var steps: [MetalGlassPathSDF.Step] = []
        path.applyWithBlock { element in
            let e = element.pointee
            func p(_ i: Int) -> [Double] {
                let point = e.points[i]
                guard let rect else { return [Double(point.x), Double(point.y)] }
                return [Double(point.x - rect.minX), Double(rect.maxY - point.y)]
            }
            switch e.type {
            case .moveToPoint: steps.append(.move(p(0)))
            case .addLineToPoint: steps.append(.line(p(0)))
            case .addQuadCurveToPoint: steps.append(.quad(p(0), p(1)))
            case .addCurveToPoint: steps.append(.cubic(p(0), p(1), p(2)))
            case .closeSubpath: steps.append(.close)
            @unknown default: break
            }
        }
        return steps
    }

    static func coverageContext(_ path: CGPath, rect: CGRect, scale: Double, width w: Int, height h: Int, bytesPerRow: Int) -> CGContext? {
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: bytesPerRow, space: CGColorSpaceCreateDeviceGray(),
                                  bitmapInfo: CGImageAlphaInfo.alphaOnly.rawValue) else { return nil }
        ctx.setShouldAntialias(true)
        ctx.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
        ctx.translateBy(x: -rect.minX, y: -rect.minY)
        ctx.addPath(path)
        ctx.setFillColor(gray: 1, alpha: 1)
        ctx.fillPath()
        return ctx
    }

    private func coverageTexture(_ path: CGPath, rect: CGRect, scale: Double, width w: Int, height h: Int) -> MTLTexture? {
        guard let ctx = Self.coverageContext(path, rect: rect, scale: scale, width: w, height: h, bytesPerRow: 0), let data = ctx.data else { return nil }
        let md = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .a8Unorm, width: w, height: h, mipmapped: false)
        md.usage = .shaderRead
        guard let mask = device.makeTexture(descriptor: md) else { return nil }
        mask.replace(region: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0, withBytes: data, bytesPerRow: ctx.bytesPerRow)
        return mask
    }

    private func fieldImage(_ image: MetalGlassFieldPasses.Image, _ w: Int, _ h: Int) -> MTLTexture? {
        switch image {
        case .distance: cached("field.dist", w, h, .r32Float)
        case .seeds: cached("field.seedA", w, h, .rg32Uint)
        case .spareSeeds: cached("field.seedB", w, h, .rg32Uint)
        case .across: cached("field.tmp", w, h, .r16Float)
        case .blurred: cached("field.blur", w, h, .r16Float)
        }
    }

    private func encodeField(_ path: CGPath, rect: CGRect, scale: Double, distances: (zero: Double, one: Double), into out: MTLTexture, commandBuffer cb: MTLCommandBuffer) -> Bool {
        let w = out.width, h = out.height, pixel = Float(1 / scale), thr = MetalGlassPathSDF.threshold
        let plan = MetalGlassFieldPasses(steps: LoomMetalGlassPipelines.steps(path, rect: rect), width: w, height: h)
        let images = plan.images.compactMap { fieldImage($0, w, h) }
        guard images.count == plan.images.count else { return false }
        var mask: [MTLTexture] = []
        if plan.floods {
            guard let coverage = coverageTexture(path, rect: rect, scale: scale, width: w, height: h) else { return false }
            mask = [coverage]
        }
        func texture(_ image: MetalGlassFieldPasses.Image) -> MTLTexture { images[plan.index(image)] }
        for pass in plan.passes {
            let done: Bool
            switch pass {
            case let .exact(outline):
                guard let buffer = device.makeBuffer(bytes: outline, length: outline.count * 4, options: .storageModeShared) else { return false }
                done = fieldPass(cb, "sdf_gen_path", into: texture(.distance), textures: [], floats: [pixel, Float(outline.count / 4)], buffer: buffer)
            case let .edges(target):
                done = fieldPass(cb, "brim_init", into: texture(target), textures: mask, bytes: MetalGlassPathSDF.halves([thr]))
            case let .jump(jump, source, target):
                done = fieldPass(cb, "brim_jump", into: texture(target), textures: [texture(source)] + mask, bytes: MetalGlassPathSDF.halves([Float(jump), 0, thr]))
            case let .nearest(source):
                done = fieldPass(cb, "sdf_gen_field", into: texture(.distance), textures: [texture(source)] + mask, floats: [thr, 0, pixel, 0])
            case let .blur(parameters, source, target):
                done = fieldPass(cb, "sdf_gen_blur", into: texture(target), textures: [texture(source)], floats: parameters)
            case .gradients:
                done = fieldPass(cb, "sdf_gen_gradients", into: out, textures: [texture(.distance), texture(.blurred)],
                                 floats: [1, 0, 1, 0, Float(distances.zero), Float(distances.one)])
            }
            guard done else { return false }
        }
        return true
    }

    func field(_ path: CGPath, rect: CGRect, scale: Double, distances: (zero: Double, one: Double)? = nil, dark: Bool = false, commandBuffer cb: MTLCommandBuffer) -> MTLTexture? {
        guard let plan = MetalGlassFieldPlan(rect: rect, scale: scale, bounds: path.boundingBoxOfPath, distances: distances, dark: dark) else { return nil }
        let w = plan.width, h = plan.height
        if let t = fields[plan.cacheKey]?.first(where: { $0.path == path })?.texture { return t }
        let od = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .rgba16Float, width: w, height: h, mipmapped: false)
        od.usage = [.shaderRead, .renderTarget]
        od.storageMode = .private
        guard let out = device.makeTexture(descriptor: od),
              encodeField(path, rect: rect, scale: scale, distances: plan.distances, into: out, commandBuffer: cb) else { return nil }
        let held = fields.values.joined().reduce((count: 0, pixels: 0)) { ($0.count + 1, $0.pixels + $1.texture.width * $1.texture.height) }
        if plan.shouldClearCache(heldFields: held.count, heldPixels: held.pixels) { fields.removeAll() }
        fields[plan.cacheKey, default: []].append((path, out))
        return out
    }

    func groupField(_ group: [(path: CGPath, rect: CGRect, rounded: MetalGlassElement?)], rect: CGRect, smoothness: Double, clamp: Double, blur: Double = 0, scale: Double,
                    commandBuffer cb: MTLCommandBuffer) -> MTLTexture? {
        guard let union = MetalGlassFieldUnion(group.map { ($0.rect, $0.path.boundingBoxOfPath.size) }, rect: rect, smoothness: smoothness, clamp: clamp, scale: scale),
              let a = cached("group.a", union.width, union.height, .rgba16Float), let b = cached("group.b", union.width, union.height, .rgba16Float) else { return nil }
        var fields: [MTLTexture] = []
        for (member, part) in zip(group, union.parts) {
            let made: MTLTexture?
            if let element = member.rounded {
                made = cached("group.rounded.\(fields.count)", part.width, part.height, .rgba16Float)
                let values = MetalGlassPathSDF.roundedParameters(element, in: member.rect, pixel: Float(scale))
                if let made, !fieldPass(cb, "loom_sdf_rounded_frag", into: made, textures: [], floats: values) { return nil }
            } else {
                made = field(member.path, rect: member.rect, scale: scale, distances: union.distances, commandBuffer: cb)
            }
            guard let made else { return nil }
            fields.append(made)
        }
        let rp = MTLRenderPassDescriptor(clearing: a, to: MTLClearColor(red: clamp, green: 0, blue: 0, alpha: 0))
        guard let clear = cb.makeRenderCommandEncoder(descriptor: rp) else { return nil }
        clear.endEncoding()
        let sides = [a, b]
        for (field, part) in zip(fields, union.parts) {
            guard fieldPass(cb, "sdf_group_union", into: sides[part.into], textures: [sides[part.from], field], floats: part.parameters) else { return nil }
        }
        guard let soften = MetalGlassFieldSoften(blur: blur, scale: scale) else { return sides[union.result] }
        guard let c = cached("group.c", union.width, union.height, .rgba16Float),
              fieldPass(cb, "sdf_field_soften", into: c, textures: [sides[union.result]], floats: soften.parameters(horizontal: true)),
              fieldPass(cb, "sdf_field_soften", into: sides[1 - union.result], textures: [c], floats: soften.parameters(horizontal: false)),
              fieldPass(cb, "sdf_field_normals", into: c, textures: [sides[1 - union.result]], floats: [MetalGlassFieldSoften.normalStep]) else { return nil }
        return c
    }

    private func fieldPass(_ cb: MTLCommandBuffer, _ fragment: String, into t: MTLTexture, textures: [MTLTexture], bytes: [UInt8]? = nil, floats: [Float]? = nil, buffer: MTLBuffer? = nil) -> Bool {
        guard let state = pipeline("sdf_gen_vert", fragment, t.pixelFormat, blend: false) else { return false }
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = t
        rp.colorAttachments[0].loadAction = .dontCare
        rp.colorAttachments[0].storeAction = .store
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rp) else { return false }
        enc.setRenderPipelineState(state)
        for (i, x) in textures.enumerated() { enc.setFragmentTexture(x, index: i) }
        if let bytes { enc.setFragmentBytes(bytes, length: bytes.count, index: 0) }
        if let floats { enc.setFragmentBytes(floats, length: floats.count * 4, index: 0) }
        if let buffer { enc.setFragmentBuffer(buffer, offset: 0, index: 1) }
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()
        return true
    }

    func capture(_ copy: LoomLayerCopy, origin: CGPoint, width: Int, height: Int, scale: CGFloat, background: CGColor, space: CGColorSpace, owner: AnyObject? = nil) -> MTLTexture? {
        capture(origin: origin, width: width, height: height, scale: scale, background: background, space: space, owner: owner, make: copy.make)
    }

    func capture(origin: CGPoint, width: Int, height: Int, scale: CGFloat, background: CGColor, space: CGColorSpace, owner: AnyObject? = nil, make: () -> CALayer) -> MTLTexture? {
        guard let texture = cached(Self.backdropRole(owner), width, height, .bgra8Unorm), let clear = queue.makeCommandBuffer() else { return nil }
        let color = LoomCaptureClear(background.converted(to: space, intent: .defaultIntent, options: nil)?.components)
        let pass = MTLRenderPassDescriptor(clearing: texture, to: MTLClearColorMake(color.red, color.green, color.blue, color.alpha))
        guard let encoder = clear.makeRenderCommandEncoder(descriptor: pass) else { return nil }
        encoder.endEncoding()
        clear.commit()
        let r: CARenderer
        if let kept = renderer, rendererSpace === space {
            kept.setDestination(texture)
            r = kept
        } else {
            r = CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: space, kCARendererMetalCommandQueue: queue])
            renderer = r
            rendererSpace = space
        }
        LoomLayerTransaction.begin(animated: false)
        let root = make()
        root.isGeometryFlipped = false
        let canvas = LoomElementCapture.canvas(root, layout: LoomCaptureCanvas(width: width, height: height, scale: scale), origin: origin)
        r.layer = canvas
        r.bounds = canvas.bounds
        LoomLayerTransaction.commit()
        LoomLayerTransaction.flush()
        r.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        r.addUpdate(r.bounds)
        r.render()
        r.endFrame()
        r.layer = nil
        LoomLayerTransaction.flush()
        return texture
    }

    private func pass(_ cb: MTLCommandBuffer, target: MTLTexture, load: Bool) -> MTLRenderCommandEncoder? {
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = target
        rp.colorAttachments[0].loadAction = load ? .load : .clear
        rp.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        rp.colorAttachments[0].storeAction = .store
        return cb.makeRenderCommandEncoder(descriptor: rp)
    }

    func render(_ plan: LoomMetalGlassGroup.Plan, backdrop: MTLTexture, overlay: MTLTexture?, keepComposite: Bool, into target: MTLTexture? = nil,
                press: [GlassProgramPress] = [], content: ((MTLCommandBuffer, MTLTexture) -> Bool)? = nil, rimmed: (() -> MTLTexture?)? = nil,
                finish finishing: ((MTLCommandBuffer, MTLTexture) -> Bool)? = nil, lensed: (MTLTexture, CGRect)? = nil, buffer: LoomMetalGlassBuffer? = nil, completion: ((Bool, Double) -> Void)? = nil) -> MTLTexture? {
        guard let cb = buffer?.commandBuffer ?? queue.makeCommandBuffer() else { return nil }
        let W = backdrop.width, H = backdrop.height
        let merged = target == nil && content == nil && finishing == nil && lensed == nil && merges(plan) ? overlay.map { Overlay(target: $0, backdrop: backdrop, keep: Self.keep(plan)) } : nil
        guard let out = target ?? (keepComposite ? device.makeTexture(descriptor: LoomMetalGlassPipelines.surfaceDescriptor(W, H)) : cached("composite", W, H, .bgra8Unorm, memoryless: merged != nil)),
              merged != nil || copy(cb, from: backdrop, to: out) else { return nil }
        func draw(_ parts: GlassProgramParts, _ press: [GlassProgramPress] = [], onto out: MTLTexture, beforeRim: ((MTLCommandBuffer) -> Bool)? = nil) -> Bool {
            drawsGPUI(plan, over: out, commandBuffer: cb) { self.program($0, plan: plan, press: press, lensed: lensed, parts: parts) }
                || encode(plan, source: backdrop, out: out, commandBuffer: cb, content: lensed, parts: parts, beforeRim: beforeRim)
        }
        if let merged {
            guard encode(plan, source: backdrop, out: out, commandBuffer: cb, merged: merged) else { return nil }
        } else if let finishing {
            let saved = gcOrigin
            gcOrigin = [Float(plan.originPixels[0]), Float(plan.originPixels[1]), Float(plan.root.scale)]
            defer { gcOrigin = saved }
            guard draw([.body, .fringe], onto: out), content?(cb, out) ?? true, draw(.rim, onto: out), rimmed?().map({ draw(.rim, onto: $0) }) ?? true, finishing(cb, out) else { return nil }
        } else {
            guard draw(.whole, press, onto: out, beforeRim: content.map { c in { c($0, out) } }) else { return nil }
        }
        if merged == nil, let overlay, !diff(cb, composite: out, backdrop: backdrop, into: overlay, keep: Self.keep(plan)) { return nil }
        if let buffer, let completion {
            buffer.completions.append(completion)
            return out
        }
        return finish(cb, out, completion)
    }

    func crop(_ cb: MTLCommandBuffer, from src: MTLTexture, at o: [Int], width: Int, height: Int, owner: AnyObject) -> MTLTexture? {
        guard o[0] >= 0, o[1] >= 0, o[0] + width <= src.width, o[1] + height <= src.height,
              let out = cached("backdrop.\(ObjectIdentifier(owner).hashValue)", width, height, .bgra8Unorm), let blit = cb.makeBlitCommandEncoder() else { return nil }
        blit.copy(from: src, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: o[0], y: o[1], z: 0), sourceSize: MTLSize(width: width, height: height, depth: 1),
                  to: out, destinationSlice: 0, destinationLevel: 0, destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0))
        blit.endEncoding()
        return out
    }

    func stack(_ cb: MTLCommandBuffer, below: MTLTexture, glass: (texture: MTLTexture, at: [Int]), content: (texture: MTLTexture, at: [Int]),
               opacity: Float, above: MTLTexture, owner: AnyObject) -> MTLTexture? {
        guard let out = cached("stack.\(ObjectIdentifier(owner).hashValue)", below.width, below.height, .bgra8Unorm), copy(cb, from: below, to: out),
              let state = pipeline("gc_vert", "loom_glass_stack_frag", out.pixelFormat, blend: true), let enc = pass(cb, target: out, load: true) else { return nil }
        let c = gcC(CGSize(width: out.width, height: out.height))
        let at = [Int32(glass.at[0]), Int32(glass.at[1]), Int32(content.at[0]), Int32(content.at[1])]
        var share = opacity
        enc.setRenderPipelineState(state)
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        enc.setFragmentBytes(at, length: 16, index: 0)
        enc.setFragmentBytes(&share, length: 4, index: 1)
        enc.setFragmentTexture(glass.texture, index: 0)
        enc.setFragmentTexture(content.texture, index: 1)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()
        return over(cb, [(above, MetalGlassPlacement(x: 0, y: 0, clip: nil))], onto: out) ? out : nil
    }

    func over(_ cb: MTLCommandBuffer, _ glasses: [(texture: MTLTexture, place: MetalGlassPlacement)], onto out: MTLTexture) -> Bool {
        guard let state = pipeline("gc_vert", "loom_glass_over_frag", out.pixelFormat, blend: true), let enc = pass(cb, target: out, load: true) else { return false }
        let c = gcC(CGSize(width: out.width, height: out.height))
        enc.setRenderPipelineState(state)
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        for g in glasses {
            guard let r = g.place.scissor(width: g.texture.width, height: g.texture.height, canvasWidth: out.width, canvasHeight: out.height) else { continue }
            let at = [Int32(g.place.x), Int32(g.place.y)]
            enc.setScissorRect(MTLScissorRect(x: r.x, y: r.y, width: r.width, height: r.height))
            enc.setFragmentBytes(at, length: 8, index: 0)
            enc.setFragmentTexture(g.texture, index: 0)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        }
        enc.endEncoding()
        return true
    }

    func gcC(_ canvas: CGSize) -> [Float] { [Float(canvas.width), Float(canvas.height)] + gcOrigin }

    func copy(_ cb: MTLCommandBuffer, _ parts: [[Int]], from: MTLTexture, to: MTLTexture) -> Bool {
        guard !parts.isEmpty else { return true }
        guard let blit = cb.makeBlitCommandEncoder() else { return false }
        for p in parts {
            blit.copy(from: from, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: p[0], y: p[1], z: 0), sourceSize: MTLSize(width: p[2], height: p[3], depth: 1),
                      to: to, destinationSlice: 0, destinationLevel: 0, destinationOrigin: MTLOrigin(x: p[0], y: p[1], z: 0))
        }
        blit.endEncoding()
        return true
    }

    func copy(_ cb: MTLCommandBuffer, from src: MTLTexture, to dst: MTLTexture) -> Bool {
        guard let blit = cb.makeBlitCommandEncoder() else { return false }
        blit.copy(from: src, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0), sourceSize: MTLSize(width: min(src.width, dst.width), height: min(src.height, dst.height), depth: 1),
                  to: dst, destinationSlice: 0, destinationLevel: 0, destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0))
        blit.endEncoding()
        return true
    }

    func snapshot(_ cb: MTLCommandBuffer, _ out: MTLTexture, role: String) -> MTLTexture? {
        guard let t = cached(role, out.width, out.height, out.pixelFormat), copy(cb, from: out, to: t) else { return nil }
        return t
    }

    private static func keep(_ plan: LoomMetalGlassGroup.Plan) -> [Float]? {
        if let l = plan.lensed {
            let k = Float(plan.scene.scale)
            let f = l.frame
            return [Float(f.minX) * k, Float(f.minY) * k, Float(f.maxX) * k, Float(f.maxY) * k, 0]
        }
        guard plan.sdfPath == nil, plan.sdfGroup.isEmpty, plan.scene.elements.count == 1, let one = plan.scene.elements.first, one.frame.count == 4 else { return nil }
        return keep(CGRect(x: one.frame[0], y: one.frame[1], width: one.frame[2], height: one.frame[3]), radius: one.cornerRadius, scale: plan.scene.scale)
    }

    static func keep(_ rect: CGRect, radius: Double, scale: Double) -> [Float]? {
        let box = rect.insetBy(dx: 1, dy: 1)
        guard box.width > 0, box.height > 0 else { return nil }
        let corner = min(radius * 1.25, Double(min(box.width, box.height)) / 2)
        return [box.minX, box.minY, box.maxX, box.maxY].map { Float(Double($0) * scale) } + [Float(corner * scale)]
    }

    func diff(_ cb: MTLCommandBuffer, composite: MTLTexture, backdrop: MTLTexture, into overlay: MTLTexture, keep: [Float]? = nil) -> Bool {
        guard let state = pipeline("gc_vert", Self.changes(keep), overlay.pixelFormat, blend: false), let enc = pass(cb, target: overlay, load: false) else { return false }
        if let keep { enc.setFragmentBytes(keep.count < 10 ? keep + keep : keep, length: 40, index: 0) }
        let c = gcC(CGSize(width: overlay.width, height: overlay.height))
        enc.setRenderPipelineState(state)
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        enc.setFragmentTexture(composite, index: 0)
        enc.setFragmentTexture(backdrop, index: 1)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()
        return true
    }

    private static func changes(_ keep: [Float]?) -> String { keep == nil ? "loom_glass_diff_frag" : "loom_glass_diff_keep_frag" }

    struct Overlay {
        let target: MTLTexture
        let backdrop: MTLTexture
        let keep: [Float]?
    }

    private func merges(_ plan: LoomMetalGlassGroup.Plan) -> Bool {
        framebufferFetch && LoomGlassBackends.shared.gpui == nil && plan.scene.foreground == nil && plan.scene.renderOptions.drawGlass && !plan.scene.elements.isEmpty
    }

    private func mergedPass(_ cb: MTLCommandBuffer, _ out: MTLTexture, _ overlay: Overlay) -> MTLRenderCommandEncoder? {
        guard let under = pipeline("gc_vert", "loom_glass_under_frag", out.pixelFormat, blend: false, overlay: overlay.target.pixelFormat) else { return nil }
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = out
        rp.colorAttachments[0].loadAction = .dontCare
        rp.colorAttachments[0].storeAction = out.usage.contains(.shaderRead) ? .store : .dontCare
        rp.colorAttachments[1].texture = overlay.target
        rp.colorAttachments[1].loadAction = .dontCare
        rp.colorAttachments[1].storeAction = .store
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rp) else { return nil }
        let c = gcC(CGSize(width: out.width, height: out.height))
        enc.setRenderPipelineState(under)
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        enc.setFragmentTexture(overlay.backdrop, index: 1)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        return enc
    }

    func encode(_ plan: LoomMetalGlassGroup.Plan, source: MTLTexture, out: MTLTexture, commandBuffer cb: MTLCommandBuffer,
                foregroundAspect: Double? = nil, layerOpacity: Double? = nil, content: (MTLTexture, CGRect)? = nil, parts: GlassProgramParts = .whole,
                merged: Overlay? = nil, beforeRim: ((MTLCommandBuffer) -> Bool)? = nil) -> Bool {
        let scene = plan.scene
        guard scene.renderOptions.drawGlass, !scene.elements.isEmpty else { return beforeRim?(cb) ?? true }
        let W = out.width, H = out.height
        var layerBefore: MTLTexture?
        func open() -> Bool {
            guard layerOpacity != nil else { return true }
            layerBefore = snapshot(cb, out, role: "layer.before")
            return layerBefore != nil
        }
        func close() -> Bool {
            guard let o = layerOpacity, let b = layerBefore else { return true }
            return controlPass(cb, out, "gc_mix_frag", canvas: CGSize(width: W, height: H), params: [Float(o)], texture: b)
        }
        if let o = layerOpacity, o < 1, content == nil, parts == .whole, plan.sdfPath == nil, plan.sdfGroup.isEmpty {
            return encodeGroup(plan, source: source, out: out, commandBuffer: cb, foregroundAspect: foregroundAspect, opacity: o, beforeRim: beforeRim)
        }
        let saved = gcOrigin
        gcOrigin = [Float(plan.originPixels[0]), Float(plan.originPixels[1]), Float(plan.root.scale)]
        defer { gcOrigin = saved }
        let RW = plan.rootPixels[0], RH = plan.rootPixels[1]
        var u = MetalGlassPacker.pack(scene: plan.shader, capture: plan.pyramid.geometry)
        var sdf = noField
        var q: [Float] = [0, 0, 1, 1]
        if let path = plan.sdfPath, let t = field(path, rect: plan.sdfRect, scale: scene.scale, dark: plan.sdfDark, commandBuffer: cb) {
            sdf = t
            q = plan.rootRect(plan.sdfRect)
        } else if !plan.sdfGroup.isEmpty,
                  let t = groupField(plan.sdfGroup, rect: plan.sdfRect, smoothness: plan.sdfSmoothness, clamp: plan.sdfClamp, blur: plan.sdfBlur, scale: scene.scale, commandBuffer: cb) {
            sdf = t
            q = plan.rootRect(plan.sdfRect)
        }
        guard let sdf else { return false }
        let textured = sdf !== noField
        func frag(_ name: String) -> String { textured ? name + "_sdf" : name }
        let fetches = framebufferFetch && layerOpacity == nil
        var encoder: MTLRenderCommandEncoder?
        func end() {
            encoder?.endEncoding()
            encoder = nil
        }
        defer { end() }
        func draw(_ fragment: String, _ params: [Float]?, blend: Bool, texture: MTLTexture?) -> Bool {
            guard let state = pipeline("canvas_vert", fragment, out.pixelFormat, blend: blend, overlay: merged?.target.pixelFormat) else { return false }
            if encoder == nil { encoder = merged.map { mergedPass(cb, out, $0) } ?? pass(cb, target: out, load: true) }
            guard let enc = encoder else { return false }
            enc.setRenderPipelineState(state)
            enc.setVertexBytes(u, length: u.count * 4, index: 1)
            enc.setFragmentBytes(u, length: u.count * 4, index: 1)
            if let params { enc.setFragmentBytes(params, length: params.count * 4, index: 2) }
            if let texture { enc.setFragmentTexture(texture, index: 0) }
            enc.setFragmentTexture(sdf, index: 7)
            enc.setFragmentBytes(q, length: q.count * 4, index: 7)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            return true
        }
        if parts.contains(.body) {
            guard let pyr = buildPyramid(plan, source: source, commandBuffer: cb), open(), draw(frag("glass_frag"), nil, blend: true, texture: pyr) else { return false }
            if !fetches { end() }
            guard close() else { return false }
        }
        func stage(_ fragment: String, _ params: [Float]) -> Bool {
            if fetches { return draw(fragment + "_merged", params, blend: false, texture: nil) }
            guard let copy = snapshot(cb, out, role: "snapshot"), draw(fragment, params, blend: false, texture: copy) else { return false }
            end()
            return true
        }
        func refract(_ fragment: String, _ params: [Float], source: MTLTexture? = nil) -> Bool {
            end()
            guard let source = source ?? snapshot(cb, out, role: "snapshot"), draw(fragment, params, blend: true, texture: source) else { return false }
            end()
            return true
        }
        let gamma = scene.renderOptions.targetGamma
        if parts.contains(.body), let t = scene.tint, !stage(frag("tint_frag"), MetalGlassTintPacker.pack(t, gamma: gamma, offscreen8: true)) { return false }
        if parts.contains(.body), let f = scene.contentFill, plan.lit == nil || !textured {
            let whole = u
            if let lit = plan.lit {
                var pressed = plan.shader
                pressed.elements = lit.map { pressed.elements[$0] }
                u = MetalGlassPacker.pack(scene: pressed, capture: plan.pyramid.geometry)
            }
            defer { u = whole }
            guard stage(frag("tint_frag"), MetalGlassTintPacker.pack(f, gamma: gamma)) else { return false }
        }
        if parts.contains(.fringe), let f = scene.foreground, let (tex, rect) = content {
            let fp = MetalGlassForegroundPacker.pack(f, scale: scene.scale, width: tex.width, height: tex.height,
                                                     content: rect.offsetBy(dx: plan.canvas.minX, dy: plan.canvas.minY))
            if !refract("foreground_frag_sdf", fp, source: tex) { return false }
        } else if parts.contains(.fringe), let f = scene.foreground {
            let fp = MetalGlassForegroundPacker.pack(f, scale: scene.scale, width: RW, height: RH, aspect: foregroundAspect)
            if !open() || !refract(frag("foreground_frag"), fp) || !close() { return false }
        }
        if let beforeRim {
            end()
            if !beforeRim(cb) { return false }
        }
        if parts.contains(.rim), let rim = scene.rimValues(), !open() || !stage(frag("rim_frag"), rim) || !close() { return false }
        guard let merged else { return true }
        guard let state = pipeline("gc_vert", Self.changes(merged.keep) + "_merged", out.pixelFormat, blend: false, overlay: merged.target.pixelFormat, writesOverlay: true), let enc = encoder else { return false }
        let c = gcC(CGSize(width: W, height: H))
        enc.setRenderPipelineState(state)
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        if let keep = merged.keep { enc.setFragmentBytes(keep.count < 10 ? keep + keep : keep, length: 40, index: 0) }
        enc.setFragmentTexture(merged.backdrop, index: 1)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        return true
    }

    func overPass(_ cb: MTLCommandBuffer, _ out: MTLTexture, _ fragment: String, canvas: CGSize, params: [Float], texture: MTLTexture) -> Bool {
        guard let state = pipeline("gc_vert", fragment, out.pixelFormat, blend: true) else { return false }
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = out
        rp.colorAttachments[0].loadAction = .load
        rp.colorAttachments[0].storeAction = .store
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rp) else { return false }
        enc.setRenderPipelineState(state)
        let c = gcC(CGSize(width: canvas.width, height: canvas.height))
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        let ps = params.isEmpty ? [Float(0)] : params
        enc.setFragmentBytes(ps, length: ps.count * 4, index: 2)
        enc.setFragmentTexture(texture, index: 0)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()
        return true
    }

    private func encodeGroup(_ plan: LoomMetalGlassGroup.Plan, source: MTLTexture, out: MTLTexture, commandBuffer cb: MTLCommandBuffer,
                             foregroundAspect: Double?, opacity o: Double, beforeRim: ((MTLCommandBuffer) -> Bool)?) -> Bool {
        let scene = plan.scene
        let W = out.width, H = out.height
        let canvas = CGSize(width: W, height: H)
        guard let pyr = buildPyramid(plan, source: source, commandBuffer: cb), let off = cached("layer.group", W, H, out.pixelFormat) else { return false }
        let saved = gcOrigin
        gcOrigin = [Float(plan.originPixels[0]), Float(plan.originPixels[1]), Float(plan.root.scale)]
        defer { gcOrigin = saved }
        let RW = plan.rootPixels[0], RH = plan.rootPixels[1]
        let u = MetalGlassPacker.pack(scene: plan.shader, capture: plan.pyramid.geometry)
        let q: [Float] = [0, 0, 1, 1]
        guard let sdf = noField else { return false }
        func into(_ fragment: String, _ params: [Float]?, _ tex: MTLTexture) -> Bool {
            guard let state = pipeline("canvas_vert", fragment, out.pixelFormat, blend: false), let enc = pass(cb, target: off, load: false) else { return false }
            enc.setRenderPipelineState(state)
            enc.setVertexBytes(u, length: u.count * 4, index: 1)
            enc.setFragmentBytes(u, length: u.count * 4, index: 1)
            if let params { enc.setFragmentBytes(params, length: params.count * 4, index: 2) }
            enc.setFragmentTexture(tex, index: 0)
            enc.setFragmentTexture(sdf, index: 7)
            enc.setFragmentBytes(q, length: q.count * 4, index: 7)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            enc.endEncoding()
            return true
        }
        guard into("glass_frag", nil, pyr), controlPass(cb, out, "gc_group_frag", canvas: canvas, params: [Float(o)], texture: off) else { return false }
        if let f = scene.foreground {
            let fp = MetalGlassForegroundPacker.pack(f, scale: scene.scale, width: RW, height: RH, aspect: foregroundAspect)
            guard let snap = snapshot(cb, out, role: "snapshot"), into("foreground_frag", fp, snap),
                  overPass(cb, out, "gc_over_p_frag", canvas: canvas, params: [Float(o)], texture: off) else { return false }
        }
        if let beforeRim, !beforeRim(cb) { return false }
        if let rp = scene.rimValues(opacity: o) {
            guard let snap = snapshot(cb, out, role: "snapshot"), let state = pipeline("canvas_vert", "rim_frag", out.pixelFormat, blend: false),
                  let enc = pass(cb, target: out, load: true) else { return false }
            enc.setRenderPipelineState(state)
            enc.setVertexBytes(u, length: u.count * 4, index: 1)
            enc.setFragmentBytes(u, length: u.count * 4, index: 1)
            enc.setFragmentBytes(rp, length: rp.count * 4, index: 2)
            enc.setFragmentTexture(snap, index: 0)
            enc.setFragmentTexture(sdf, index: 7)
            enc.setFragmentBytes(q, length: q.count * 4, index: 7)
            enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            enc.endEncoding()
        }
        return true
    }

    private func dispatch(_ enc: MTLComputeCommandEncoder, _ w: Int, _ h: Int) {
        let tw = 16, th = 16
        enc.dispatchThreadgroups(MTLSize(width: (w + tw - 1) / tw, height: (h + th - 1) / th, depth: 1), threadsPerThreadgroup: MTLSize(width: tw, height: th, depth: 1))
    }

    private func buildPyramid(_ glass: LoomMetalGlassGroup.Plan, source frame: MTLTexture, commandBuffer cb: MTLCommandBuffer) -> MTLTexture? {
        let plan = glass.pyramid, ro = glass.scene.renderOptions, stored = plan.storedSize
        let packsCapture = compresses && plan.compressesCapture(ro), packsLevels = compresses && plan.compressesLevels(ro) && !plan.skipsPyramid
        var open: MTLComputeCommandEncoder?
        defer { open?.endEncoding() }
        func encoder() -> MTLComputeCommandEncoder? {
            if open == nil { open = cb.makeComputeCommandEncoder() }
            return open
        }
        func run(_ kernel: String, from source: MTLTexture, into target: MTLTexture, _ size: (width: Int, height: Int), parameters: [Int32]? = nil, values: [Float] = []) -> Bool {
            guard let state = compute(kernel), let enc = encoder() else { return false }
            enc.setComputePipelineState(state)
            enc.setTexture(source, index: 0)
            enc.setTexture(target, index: 1)
            if let parameters { enc.setBytes(parameters, length: parameters.count * 4, index: 0) } else { enc.setBytes(values, length: values.count * 4, index: 0) }
            dispatch(enc, size.width, size.height)
            return true
        }
        let captured = plan.captureParameters(rootPixels: glass.rootPixels, originPixels: glass.originPixels)
        let cap: MTLTexture
        if packsCapture, packsLevels {
            guard let packed = lossyTexture(.capture(width: plan.capSize[0], height: plan.capSize[1])), level(cb, "lg_capture_frag", from: frame, into: packed, values: captured) else { return nil }
            cap = packed
        } else {
            guard let whole = cached("capture", plan.capSize[0], plan.capSize[1], plan.captureHalf ? .rgba16Float : .rgba8Unorm, writable: true) else { return nil }
            if packsCapture {
                guard let packed = lossyTexture(.capture(width: plan.capSize[0], height: plan.capSize[1])), level(cb, "lg_capture_frag", from: frame, into: packed, values: captured),
                      let enc = encoder(), bringBack(enc, packed, level: 0, flip: true, into: whole) else { return nil }
            } else if !run("lg_capture", from: frame, into: whole, (plan.capSize[0], plan.capSize[1]), values: captured) { return nil }
            cap = whole
        }
        if plan.skipsPyramid { return cap }
        guard let pyr = cached("pyramid8", stored[0], stored[1], .rgba8Unorm, mips: plan.mips, writable: true) else { return nil }
        func view(_ texture: MTLTexture, _ l: Int) -> MTLTexture? {
            texture.makeTextureView(pixelFormat: texture.pixelFormat, textureType: .type2D, levels: l..<(l + 1), slices: 0..<1)
        }
        let lossy = packsLevels ? lossyTexture(MetalGlassLossyTexture(width: stored[0], height: stored[1], mips: plan.mips)) : nil
        if packsLevels {
            open?.endEncoding()
            open = nil
            guard lossy != nil else { return nil }
        }
        for l in 0..<plan.mips {
            let size = l == plan.blurredLevel ? plan.blurredSize : plan.levelSize(l)
            let copies = plan.copiedLevels.contains(l), kernel = !copies ? "lg_downsample" : l == plan.blurredLevel ? "lg_copy_blur" : "lg_copy_base"
            let values = copies ? [] : plan.downsampleParameters(width: size.width, height: size.height)
            var parameters = copies ? plan.copyParameters(width: size.width, height: size.height, edgeMode: ro.pyramidEdgeMode) : nil
            guard let source = copies ? cap : view(lossy ?? pyr, l - 1) else { return nil }
            if let lossy {
                if packsCapture { parameters?[7] = 0 }
                guard level(cb, kernel + "_frag", from: source, into: lossy, level: l, parameters: parameters, values: values) else { return nil }
            } else {
                guard let target = view(pyr, l), run(kernel, from: source, into: target, size, parameters: parameters, values: values) else { return nil }
            }
        }
        if let lossy {
            for l in 0..<plan.mips {
                guard let enc = encoder(), let target = view(pyr, l), bringBack(enc, lossy, level: l, flip: plan.yUp, into: target) else { return nil }
            }
        }
        return pyr
    }
}

protocol LoomMetalGlassHost: LoomEffectHost {
    var metalGlass: LoomMetalGlassBoard { get }
}

extension LoomMetalGlassHost {
    static func metalGlassLook(_ v: Value, radius: CGFloat, theme: LoomTheme, keyWindow: Bool, pressed: Bool) -> MetalGlassLook {
        let spec = LoomGlassSpecPolicy(v, radius: radius, theme: theme)
        let tint = spec.tint(glassTint(spec, theme: theme).flatMap(LoomTheme.srgbComponents)) { LoomGlassSetup.baseTint?(theme, $0).flatMap(LoomTheme.srgbComponents) }
        return MetalGlassLook(spec, keyWindow: keyWindow, interacting: pressed, tint: tint)
    }

    func metalGlassContainer(_ e: Element) -> (Element, LoomLayer)? {
        var p = e.parent
        while let x = p {
            if x.style.glassGroup >= 0 {
                guard let l = x.renderObject as? LoomLayer else { return nil }
                return (x, l)
            }
            p = x.parent
        }
        return nil
    }

    func applyMetalGlass(_ l: LoomLayer, _ s: LoomBackdropStyle, _ e: Element?, _ v: Value) {
        let surface = l.surfaceIfNeeded()
        let glass = surface.metalGlass ?? LoomMetalGlass(layer: l)
        surface.metalGlass = glass
        glass.layer = l
        let key = LoomMetalGlass.stills ? LoomMetalGlass.stillKey : metalGlassKeyWindow
        glass.look = Self.metalGlassLook(v, radius: s.cornerRadius, theme: theme, keyWindow: key, pressed: l.pressTransform != nil && LoomGlassTouchPlan.isInteractive(s.backdrop))
        glass.path = glassOutline(l, s.pathData)
        glass.followsLayerRadius = s.cornerRadius > 0 && LoomGlassSpecPolicy(v, radius: s.cornerRadius, theme: theme).explicitRadius == nil
        let (target, owner): (LoomMetalGlassGroup, CALayer)
        if let e, let (container, cl) = metalGlassContainer(e) {
            let cs = cl.surfaceIfNeeded()
            let spacing = max(0, container.style.glassGroup)
            let group = cs.metalGlassGroup ?? LoomMetalGlassGroup(spacing: spacing)
            cs.metalGlassGroup = group
            moveMetalGlassSpacing(of: group, to: spacing, on: cl)
            (target, owner) = (group, cl)
        } else if e == nil, let holder = metalGlassHolder(l) {
            (owner, target) = holder
        } else {
            (target, owner) = (glass.own, l)
        }
        seatMetalGlass(glass, on: l, in: target, owner: owner)
    }

    private func seatMetalGlass(_ glass: LoomMetalGlass, on l: LoomLayer, in target: LoomMetalGlassGroup, owner: CALayer) {
        if target !== glass.own, glass.own.owner != nil {
            glass.own.unmount()
            metalGlass.drop(owner: l)
        }
        if let old = glass.group, old !== target { old.remove(glass) }
        target.add(glass)
        target.mount(on: owner)
        metalGlass.register(target, owner: owner)
        LoomMetalGlass.track(self)
        scheduleMetalGlass()
    }

    func moveMetalGlassSpacing(of group: LoomMetalGlassGroup, to spacing: CGFloat, on l: LoomLayer) {
        guard group.spacing != spacing else { return }
        group.move(spacing: spacing, on: l, curve: l.animating && !LoomLayerTransaction.actionsDisabled ? l.curve : nil)
        scheduleMetalGlass()
    }

    private func metalGlassHolder(_ l: CALayer) -> (CALayer, LoomMetalGlassGroup)? {
        sequence(first: l, next: \.superlayer).dropFirst().lazy.compactMap { layer in
            (layer as? LoomLayer)?.surface?.metalGlassGroup.map { (layer, $0) }
        }.first
    }

    func applyMetalGlassGroup(_ l: LoomLayer, spacing: CGFloat) {
        guard LoomMetalGlass.usable else {
            if let group = l.surface?.metalGlassGroup { recycleMetalGlassGroup(group, from: l) }
            return
        }
        let surface = l.surfaceIfNeeded()
        if surface.metalGlassGroup == nil { surface.metalGlassGroup = LoomMetalGlassGroup(spacing: spacing) }
    }

    func followPageGlass(_ l: LoomLayer) {
        if let group = l.surface?.metalGlassGroup, let spacing = l.value(forKey: LoomMetalGlassGroup.spacingKey) as? CGFloat { group.move(spacing: spacing, on: l, curve: nil) }
        guard let glass = l.surface?.metalGlass else { return }
        if let radius = l.value(forKey: "loomGlassRadius") as? CGFloat {
            glass.followsLayerRadius = false
            if glass.look.radius != radius {
                glass.look.radius = radius
                glass.group?.dirty = true
            }
        }
        let (owner, target) = metalGlassHolder(l) ?? (l, glass.own)
        if glass.group !== target { seatMetalGlass(glass, on: l, in: target, owner: owner) }
    }

    func recycleMetalGlass(_ glass: LoomMetalGlass, from l: LoomLayer) {
        if let g = glass.group {
            g.remove(glass)
            if g.current.isEmpty, let owner = g.owner {
                g.unmount()
                metalGlass.drop(owner: owner)
            } else {
                scheduleMetalGlass()
            }
        }
        if glass.own.owner != nil {
            glass.own.unmount()
            metalGlass.drop(owner: l)
        }
        l.surface?.metalGlass = nil
    }

    func recycleMetalGlassGroup(_ group: LoomMetalGlassGroup, from l: LoomLayer) {
        group.unmount()
        metalGlass.drop(owner: l)
        l.surface?.metalGlassGroup = nil
    }

    func metalPress(_ l: LoomLayer, local p: CGPoint, tracking: Bool, glow: MetalGlassPress? = nil) {
        guard let m = l.surface?.metalGlass else { return }
        if let glow, m.press == nil {
            m.press = glow
            m.glowsOnly = true
        }
        let t = LoomMetalGlass.clock?() ?? LoomScreenFrames.shared.hostTime()
        let grid = LoomMetalGlass.clock == nil ? LoomScreenFrames.shared.frameGrid : LoomMetalGlass.frameGrid
        m.press = MetalGlassPress.moved(m.press, to: p, tracking: tracking, size: l.bounds.size, grid: grid, time: t)
        if m.restTransform == nil, !m.glowsOnly { m.restTransform = l.transform }
        tickMetalPress(m, layer: l)
        guard m.pressLink == nil, !LoomMetalGlass.stills else { return }
        m.pressLink = LoomScreenFrames.shared.link(maxFps: 0) { [weak self, weak m, weak l] _ in
            DispatchQueue.main.async {
                guard let self, let m, let l, m.pressLink != nil else { return }
                self.tickMetalPress(m, layer: l)
            }
        }
    }

    func tickMetalPress(_ m: LoomMetalGlass, layer l: LoomLayer) {
        let now = LoomMetalGlass.clock?() ?? LoomScreenFrames.shared.modelTime
        let grid = LoomMetalGlass.clock == nil ? LoomScreenFrames.shared.frameGrid : LoomMetalGlass.frameGrid
        let st = m.press?.shown(at: now, grid: grid)
        if m.glowsOnly, st != nil, st == m.pressState { return }
        if !m.glowsOnly {
            let base = m.restTransform ?? l.transform
            LoomLayerTransaction.begin(animated: false)
            l.transform = st.map { CATransform3D($0.transform(size: l.bounds.size, anchor: l.anchorPoint, rest: LoomTransform3D(base))) } ?? base
            LoomLayerTransaction.commit()
        }
        m.pressState = st
        m.group?.dirty = true
        if st == nil {
            m.pressLink?.invalidate()
            m.pressLink = nil
            m.press = nil
            m.restTransform = nil
            m.glowsOnly = false
        }
        if LoomMetalGlass.stills {
            drawMetalGlass(still: true)
        } else {
            DispatchQueue.main.async { [weak self] in self?.drawMetalGlass(still: false) }
        }
    }

    func scheduleMetalGlass() {
        guard metalGlass.schedule() else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.metalGlass.startScheduled()
            self.drawMetalGlass(still: LoomMetalGlass.stills)
        }
        watchMetalGlass()
    }

    func markMetalGlassDirty() {
        guard !metalGlass.isEmpty else { return }
        scheduleMetalGlass()
    }

    private func watchMetalGlass() {
        guard metalGlass.stopFrames == nil, !LoomMetalGlass.stills, let view = hostView as? LoomView else { return }
        metalGlass.stopFrames = view.loomFrames(maxFps: 60) { [weak self] _ in
            guard let self else { return }
            if self.metalGlass.isEmpty {
                self.metalGlass.stopFrames?()
                self.metalGlass.stopFrames = nil
                return
            }
            DispatchQueue.main.async { [weak self] in self?.watchTick() }
        }
    }

    private func watchTick() {
        guard metalGlass.stopFrames != nil else { return }
        let drawn = drawMetalGlass(still: false)
        guard metalGlass.watch.rests(drawn: drawn, busy: metalGlass.busy) else { return }
        metalGlass.stopFrames?()
        metalGlass.stopFrames = nil
    }

    func refreshMetalGlassKeyState() {
        guard !metalGlass.isEmpty, !LoomMetalGlass.stills else { return }
        metalGlass.follow(keyWindow: metalGlassKeyWindow)
        scheduleMetalGlass()
    }

    func metalGlassSkipped() -> Set<ObjectIdentifier> {
        var skipped = Set<ObjectIdentifier>()
        if let view = hostView as? LoomView, view.rustPage?.isLive != true {
            func visit(_ e: Element) {
                if e.style.preventsCapture, let l = e.renderObject as? CALayer {
                    skipped.insert(ObjectIdentifier(l))
                    return
                }
                for c in e.children { visit(c) }
            }
            visit(view.runtime.root)
        }
        return skipped
    }

    func metalGlassSpace(still: Bool) -> LoomMetalGlassSpace {
        still ? .of(LoomMetalGlass.workingSpace) : .shown(windowColorSpace)
    }

    func drawMetalControl(_ c: LoomGlassSegmentedControl?) {
        guard #available(macOS 10.14, *), let c, !LoomMetalGlass.stills else { return }
        _ = c.draw(root: LoomMetalGlassLayer.captureRoot(for: root), scale: scale, background: theme.color(nil, default: "background"), space: metalGlassSpace(still: false),
                   skipped: metalGlassSkipped(), still: false)
    }

    @discardableResult
    func drawMetalGlass(still: Bool, waits: Bool = false) -> Int {
        guard #available(macOS 10.14, *), !metalGlass.isEmpty else { return 0 }
        LoomMetalGlassPipelines.shared?.beginPass()
        let start = CACurrentMediaTime()
        let background = theme.color(nil, default: "background")
        let space = metalGlassSpace(still: still || waits)
        let skipped = metalGlassSkipped()
        if !still { metalGlass.follow(keyWindow: waits ? LoomMetalGlass.stillKey : metalGlassKeyWindow) }
        let painted = LoomMetalGlassLayer.painted(around: root)
        let groups = metalGlass.ordered(from: painted) { $0.sublayers }
        let root = still ? painted : LoomMetalGlassLayer.captureRoot(for: root)
        let batch = still || waits || !LoomMetalGlass.sharesCaptures ? nil : LoomMetalGlassBatch(groups.map(\.group), root: root, scale: scale, background: background, space: space, skipped: skipped)
        let stack = still || !LoomMetalGlass.stacksGlass ? nil : LoomMetalGlassStack(groups.map(\.group), root: root, scale: scale, gamma: space.gamma)
        let drawn = metalGlass.draw(groups, group: {
            $0.draw(root: root, scale: scale, background: background, space: space, skipped: skipped, still: still, waits: waits, batch: batch?.contains($0) == true ? batch : nil,
                    stack: stack?.plan($0) == nil ? nil : stack)
        }, commit: {
            batch?.buffer.commit()
            stack?.buffer.commit()
        }, control: {
            $0.draw(root: root, scale: scale, background: background, space: space, skipped: skipped, still: still)
        })
        metalGlass.record(drawn: drawn, seconds: CACurrentMediaTime() - start)
        return drawn
    }
}

extension GlassProgramOutline {
    init?(_ path: CGPath, rect: CGRect, scale: Double) {
        guard #available(macOS 10.14, *) else { return nil }
        let steps = LoomMetalGlassPipelines.steps(path)
        self.init(steps: steps, box: Self.list(path.boundingBoxOfPath), rect: Self.list(rect)) { width, height in
            LoomMetalGlassPipelines.coverageContext(path, rect: rect, scale: scale, width: width, height: height, bytesPerRow: width)?.loomCoverage
        }
    }
}

extension CGContext {
    var loomCoverage: [UInt8]? {
        guard bytesPerRow == width, let data = makeImage()?.dataProvider?.data as Data?, data.count >= width * height else { return nil }
        return Array(data.prefix(width * height))
    }
}

@available(macOS 10.14, *)
extension LoomMetalGlassPipelines {
    func drawsGPUI(_ plan: LoomMetalGlassGroup.Plan, over out: MTLTexture, commandBuffer: MTLCommandBuffer, build: (GlassProgramBuilder) -> Bool) -> Bool {
        guard let gpui = LoomGlassBackends.shared.gpui else { return false }
        let frame = GlassProgramFrame(originPixels: plan.originPixels, size: [out.width, out.height])
        return GlassProgramDrawing.draw(frame: frame, build: build, encode: { gpui.encode($0, over: out, commandBuffer: commandBuffer) }, missed: gpui.missed)
    }

    private func program(_ builder: GlassProgramBuilder, plan: LoomMetalGlassGroup.Plan, press: [GlassProgramPress], lensed: (MTLTexture, CGRect)?, parts: GlassProgramParts) -> Bool {
        guard let shape = GlassProgramDrawing.shape(path: plan.sdfPath, rect: plan.sdfRect, dark: plan.sdfDark,
                                                   group: plan.sdfGroup, smoothness: plan.sdfSmoothness, clamp: plan.sdfClamp,
                                                   outline: { GlassProgramOutline($0, rect: $1, scale: plan.scene.scale) }) else { return false }
        var content: GlassProgramContent?
        if parts.contains(.fringe), let (texture, rect) = lensed {
            guard let copy = device.makeTexture(descriptor: Self.surfaceDescriptor(texture.width, texture.height)), let cb = queue.makeCommandBuffer(),
                  self.copy(cb, from: texture, to: copy) else { return false }
            finish(cb)
            guard cb.error == nil, let image = LoomShaders.readBack(copy), let data = image.dataProvider?.data as Data?,
                  let pixels = GlassProgramContent(bgra: data, width: texture.width, height: texture.height, bytesPerRow: image.bytesPerRow, rect: rect) else { return false }
            content = pixels
        }
        var glass = GlassProgramGlass(plan: plan.core, shape: shape, content: content, press: press, parts: parts)
        glass.lit = plan.lit
        glass.outlineBlur = plan.sdfBlur
        return builder.glass(glass)
    }
}

final class LoomGlassLabelTextures {
    private var cache: [String: MTLTexture] = [:]

    func texture(_ place: LoomGlassLabelPlacement, device: MTLDevice, draw: () -> CGContext?) -> MTLTexture? {
        if let kept = cache[place.key] { return kept }
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .r8Unorm, width: place.width, height: place.height, mipmapped: false)
        descriptor.usage = [.shaderRead]
        descriptor.storageMode = .shared
        guard let context = draw(), let data = context.data, let texture = device.makeTexture(descriptor: descriptor) else { return nil }
        texture.replace(region: MTLRegionMake2D(0, 0, place.width, place.height), mipmapLevel: 0, withBytes: data, bytesPerRow: context.bytesPerRow)
        if cache.count > 256 { cache.removeAll() }
        cache[place.key] = texture
        return texture
    }
}

@available(macOS 10.14, *)
extension LoomMetalGlassPipelines {
    func clipped(_ cb: MTLCommandBuffer, _ out: MTLTexture, plan: LoomMetalGlassGroup.Plan, scene: MetalGlassScene? = nil) -> MTLTexture? {
        guard let src = snapshot(cb, out, role: "control.clipsrc"), let dst = cached("control.clipped", out.width, out.height, out.pixelFormat),
              let state = pipeline("canvas_vert", "gc_clip_frag", out.pixelFormat, blend: false) else { return nil }
        let u = MetalGlassPacker.pack(scene: scene ?? plan.shader, capture: plan.pyramid.geometry)
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = dst
        rp.colorAttachments[0].loadAction = .dontCare
        rp.colorAttachments[0].storeAction = .store
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rp) else { return nil }
        enc.setRenderPipelineState(state)
        enc.setVertexBytes(u, length: u.count * 4, index: 1)
        enc.setFragmentBytes(u, length: u.count * 4, index: 1)
        enc.setFragmentTexture(src, index: 0)
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()
        return dst
    }

    func controlPass(_ cb: MTLCommandBuffer, _ out: MTLTexture, _ fragment: String, canvas: CGSize, params: [Float], texture: MTLTexture?,
                     texture1: MTLTexture? = nil, uniforms: [Float]? = nil, clears: Bool = false) -> Bool {
        let replacement = framebufferFetch ? nil : MetalGlassFetchFree.replacement(for: fragment)
        var fb: MTLTexture?
        if replacement != nil {
            fb = snapshot(cb, out, role: "control.fb")
            if fb == nil { return false }
        }
        guard let state = pipeline("gc_vert", replacement ?? fragment, out.pixelFormat, blend: false) else { return false }
        let rp = MTLRenderPassDescriptor()
        rp.colorAttachments[0].texture = out
        rp.colorAttachments[0].loadAction = clears ? .clear : .load
        rp.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        rp.colorAttachments[0].storeAction = .store
        guard let enc = cb.makeRenderCommandEncoder(descriptor: rp) else { return false }
        enc.setRenderPipelineState(state)
        let c = gcC(canvas)
        enc.setVertexBytes(c, length: c.count * 4, index: 1)
        enc.setFragmentBytes(params, length: params.count * 4, index: 2)
        if let uniforms { enc.setFragmentBytes(uniforms, length: uniforms.count * 4, index: 3) }
        if let texture { enc.setFragmentTexture(texture, index: 0) }
        if let texture1 { enc.setFragmentTexture(texture1, index: 1) }
        if let fb { enc.setFragmentTexture(fb, index: 6) }
        enc.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        enc.endEncoding()
        return true
    }

    func vibrant(_ cb: MTLCommandBuffer, _ out: MTLTexture, _ v: MetalGlassVibrant, mask: MTLTexture? = nil, canvas: CGSize, scale: Double, gamma: Double) -> Bool {
        let p = v.parameters(canvas: canvas, scale: scale, gamma: gamma)
        guard v.glow, !v.direct else { return controlPass(cb, out, "gc_vibrant_frag", canvas: canvas, params: p, texture: mask) }
        guard let snap = snapshot(cb, out, role: "control.glowsnap"), let off = cached("control.glowoff", out.width, out.height, out.pixelFormat),
              controlPass(cb, off, "gc_vibrant_off_frag", canvas: canvas, params: p, texture: mask, texture1: snap, clears: true) else { return false }
        return overPass(cb, out, "gc_over_frag", canvas: canvas, params: [], texture: off)
    }

    func soften(_ source: MTLTexture, inside rect: CGRect, scale: Double, _ cb: MTLCommandBuffer) -> MTLTexture? {
        guard let half = cached("control.soft0", source.width, source.height, source.pixelFormat), let whole = cached("control.soft1", source.width, source.height, source.pixelFormat) else { return nil }
        let x = Double(gcOrigin[0]), y = Double(gcOrigin[1]), size = CGSize(width: source.width, height: source.height)
        let box = [(Double(rect.minX) * scale - x - 0.001).rounded(.up), (Double(rect.minY) * scale - y - 0.001).rounded(.up), (Double(rect.maxX) * scale - x + 0.001).rounded(.down), (Double(rect.maxY) * scale - y + 0.001).rounded(.down)].map(Float.init)
        let sigma = Float(GlassTabInk.highlightBlur * scale)
        guard controlPass(cb, half, "gc_soften_frag", canvas: size, params: box + [1, 0, sigma], texture: source, clears: true),
              controlPass(cb, whole, "gc_soften_frag", canvas: size, params: box + [0, 1, sigma], texture: half, clears: true) else { return nil }
        return whole
    }

    func highlight(_ cb: MTLCommandBuffer, _ out: MTLTexture, _ v: MetalGlassVibrant, over bar: MTLTexture? = nil, canvas: CGSize, scale: Double, gamma: Double) -> Bool {
        var v = v
        v.glow = true
        guard let rect = v.shape?.0, let base = bar ?? snapshot(cb, out, role: "control.bar"), let soft = soften(base, inside: rect, scale: scale, cb),
              let made = cached("control.highlight", out.width, out.height, out.pixelFormat),
              controlPass(cb, made, "gc_vibrant_off_frag", canvas: canvas, params: v.parameters(canvas: canvas, scale: scale, gamma: gamma), texture: nil, texture1: soft, clears: true) else { return false }
        return overPass(cb, out, "gc_over_frag", canvas: canvas, params: [], texture: made)
    }

    func renderControl(_ plan: LoomMetalGlassGroup.Plan, backdrop: MTLTexture, overlay: MTLTexture?, keep: [Float]? = nil, keepComposite: Bool,
                       content: @escaping (MTLCommandBuffer, MTLTexture) -> Bool, completion: ((Bool, Double) -> Void)? = nil) -> MTLTexture? {
        guard let cb = queue.makeCommandBuffer() else { return nil }
        let w = backdrop.width, h = backdrop.height
        guard let out = keepComposite ? device.makeTexture(descriptor: LoomMetalGlassPipelines.surfaceDescriptor(w, h)) : cached("control.composite", w, h, .bgra8Unorm),
              copy(cb, from: backdrop, to: out), content(cb, out) else { return nil }
        if let overlay, !diff(cb, composite: out, backdrop: backdrop, into: overlay, keep: keep) { return nil }
        return finish(cb, out, completion)
    }
}

@available(macOS 10.14, *)
extension LoomGlassSegmentedRenderer {
    func encode(_ f: GlassProgramSegmented, plan: LoomMetalGlassGroup.Plan, pipelines: LoomMetalGlassPipelines, source: MTLTexture,
                out: MTLTexture, commandBuffer cb: MTLCommandBuffer) -> Bool {
        let scale = plan.scene.scale, gamma = plan.scene.renderOptions.targetGamma
        let canvas = CGSize(width: plan.root.canvas[0], height: plan.root.canvas[1])
        let places = labels.placements(f, scale: scale)
        let passes = GlassSegmentedPasses(f, root: plan.root, labels: places.map { $0?.rect })
        let saved = pipelines.gcOrigin
        pipelines.gcOrigin = [Float(plan.originPixels[0]), Float(plan.originPixels[1]), Float(scale)]
        defer { pipelines.gcOrigin = saved }
        func draw(_ pass: GlassSegmentedPasses.Pass, _ cb: MTLCommandBuffer) -> Bool {
            switch pass {
            case let .displacement(displacement):
                guard let clip = pipelines.clipped(cb, out, plan: plan), let snap = pipelines.snapshot(cb, out, role: "control.snap") else { return false }
                var scene = displacement.scene
                scene.originPx = [Double(plan.originPixels[0]), Double(plan.originPixels[1])]
                return pipelines.controlPass(cb, out, "gc_displace_native_frag", canvas: canvas, params: displacement.parameters(scale: scale), texture: snap,
                                             texture1: clip, uniforms: MetalGlassPacker.pack(scene: scene, capture: plan.pyramid.geometry))
            case let .vibrant(vibrant, label):
                guard let label, let place = places[label] else { return pipelines.vibrant(cb, out, vibrant, canvas: canvas, scale: scale, gamma: gamma) }
                let mask = textures.texture(place, device: pipelines.device) { labels.draw(f.layout.labels[label], at: place, scale: scale, light: f.dark) }
                return mask == nil || pipelines.vibrant(cb, out, vibrant, mask: mask, canvas: canvas, scale: scale, gamma: gamma)
            }
        }
        guard pipelines.encode(plan, source: source, out: out, commandBuffer: cb, beforeRim: { cb in passes.platter.allSatisfy { draw($0, cb) } }),
              passes.clones.allSatisfy({ draw($0, cb) }) else { return false }
        guard let lens = passes.lens else { return true }
        let flex = f.state.platter.scale
        var base = plan
        base.canvas = CGRect(x: plan.canvas.minX / flex, y: plan.canvas.minY / flex, width: plan.canvas.width / flex, height: plan.canvas.height / flex)
        return pipelines.encode(LoomMetalGlassGroup.plan(lens.scene, sharing: base), source: out, out: out, commandBuffer: cb,
                                foregroundAspect: lens.foregroundAspect, layerOpacity: lens.opacity)
    }

    static func glows(_ g: MetalGlassPress.State, shape pr: CGRect, map: (CGPoint) -> CGPoint, scale fs: Double, pipelines: LoomMetalGlassPipelines,
                      cb: MTLCommandBuffer, out: MTLTexture, canvas: CGSize, s: Double, gamma: Double, radius: Double? = nil, dark: Bool = false) -> Bool {
        MetalGlassVibrant.glows(g, shape: pr, map: map, scale: fs, radius: radius, dark: dark).allSatisfy {
            pipelines.vibrant(cb, out, $0, canvas: canvas, scale: s, gamma: gamma)
        }
    }
}

extension LoomGlassSegmentedControl {
    @available(macOS 10.14, *)
    func draw(root: LoomHostLayer, scale: CGFloat, background: CGColor, space: LoomMetalGlassSpace, skipped: Set<ObjectIdentifier>, still: Bool) -> Bool {
        guard let pipelines = LoomMetalGlassPipelines.shared, let root = root.appKitLayer, let host, host.superlayer != nil, !host.isHidden else {
            output.contents = nil
            return false
        }
        let area = LoomMetalGlassGroup.rootFrame(host, in: root, live: !still)
        guard area.width >= 1, area.height >= 1 else {
            output.contents = nil
            return false
        }
        let t = still ? (LoomMetalGlass.clock?() ?? LoomHostClock.now + 10) : modelTime()
        let f = input.frame(at: t, in: area)
        let canvas = [Double(root.bounds.width), Double(root.bounds.height)]
        guard let (plan, _) = LoomGlassSegmentedRenderer.shared.plan(f, canvas: canvas, scale: Double(scale), gamma: space.gamma) else { return false }
        var h = Hasher()
        let active = LoomMetalGlassGroup.hashBackdrop(root: root, stop: host, plan: plan, skipped: skipped, into: &h)
        h.combine(space.name)
        h.combine(plan.scene)
        h.combine(f.picture)
        let sig = h.finalize()
        let place = { (control: LoomGlassSegmentedControl, live: Bool) in
            guard let host = control.host else { return }
            if live, let p = host.presentation(), let r = root.presentation() {
                control.place(p.convert(plan.canvas, from: r), on: host, scale: scale)
            } else {
                control.place(host.convert(plan.canvas, from: root), on: host, scale: scale)
            }
        }
        switch pacing.step(signature: sig, isStill: still, isActive: active, hasOutput: output.contents != nil) {
        case .reuse:
            place(self, true)
            return false
        case .wait: return false
        case .draw: break
        }
        let start = LoomHostClock.now
        let limit = LoomLayerCopyLimit(stop: host, skipped: skipped, clip: plan.canvas)
        guard let copy = LoomLayerCopy(root, presentation: !still, limit: limit),
              let backdrop = pipelines.capture(copy, origin: plan.canvas.origin, width: plan.width, height: plan.height, scale: scale,
                                               background: background, space: space.cgSpace, owner: self) else { return false }
        lastCopiedLayers = limit.copied
        guard let target = targets.texture(for: plan, on: pipelines.device, space: space, resetOnResize: false) else { return false }
        let renderer = LoomGlassSegmentedRenderer.shared
        let content: (MTLCommandBuffer, MTLTexture) -> Bool = { cb, out in
            pipelines.drawsGPUI(plan, over: out, commandBuffer: cb) { renderer.program($0, frame: f, plan: plan) }
                || renderer.encode(f, plan: plan, pipelines: pipelines, source: backdrop, out: out, commandBuffer: cb)
        }
        pacing.begin(signature: sig)
        if still {
            guard let composite = pipelines.renderControl(plan, backdrop: backdrop, overlay: nil, keepComposite: true, content: content) else { return false }
            let image = LoomShaders.readBack(composite)
            output.contents = space.name == LoomMetalGlassSpace.sRGB.name ? image : image?.copy(colorSpace: space.cgSpace)
        } else {
            let rendered = targets.advance()
            pacing.submit()
            guard pipelines.renderControl(plan, backdrop: backdrop, overlay: target, keepComposite: false, content: content, completion: { [weak self] ok, seconds in
                guard let self else { return }
                self.pacing.complete()
                self.lastGPUSeconds = seconds
                guard ok, self.host != nil else { return }
                LoomLayerTransaction.still {
                    rendered.present(on: self.output)
                    place(self, true)
                }
            }) != nil else {
                pacing.complete()
                return false
            }
        }
        pacing.finish()
        lastSeconds = LoomHostClock.now - start
        if still { place(self, false) }
        return true
    }
}

@available(macOS 10.14, *)
extension LoomMetalGlassPipelines {
    private func bend(_ source: MTLTexture, _ step: GlassSegmentedPasses.Displacement, _ cb: MTLCommandBuffer, onto out: MTLTexture, inside solid: MTLTexture,
                      plan: LoomMetalGlassGroup.Plan, canvas: [Double], scale: Double, clears: Bool = false) -> Bool {
        var scene = step.scene
        scene.originPx = [Double(plan.originPixels[0]), Double(plan.originPixels[1])]
        return controlPass(cb, out, "gc_displace_native_frag", canvas: CGSize(width: canvas[0], height: canvas[1]), params: step.parameters(scale: scale), texture: source,
                           texture1: solid, uniforms: MetalGlassPacker.pack(scene: scene, capture: plan.pyramid.geometry), clears: clears)
    }

    private func bend(_ icons: MTLTexture, shade: MTLTexture?, _ cb: MTLCommandBuffer, onto out: MTLTexture, plan: LoomMetalGlassGroup.Plan, tabs: GlassTabLens, canvas: [Double], scale: Double) -> Bool {
        let steps = tabs.icons(canvas: canvas, scale: scale)
        guard steps.count == 2, let middle = cached("control.bent", out.width, out.height, out.pixelFormat), let solid = snapshot(cb, out, role: "control.snap") else { return false }
        return bend(icons, steps[0], cb, onto: middle, inside: solid, plan: plan, canvas: canvas, scale: scale, clears: true)
            && (shade.map { over(cb, [($0, MetalGlassPlacement(x: 0, y: 0, clip: nil))], onto: middle) } ?? true)
            && bend(middle, steps[1], cb, onto: out, inside: solid, plan: plan, canvas: canvas, scale: scale)
    }

    func lensContent(_ plan: LoomMetalGlassGroup.Plan, rect: CGRect, canvas: [Double], scale: Double, progress: Double, dark: Bool) -> (MTLCommandBuffer, MTLTexture) -> Bool {
        let pillOffset = dark ? 0.08 : -0.08
        return { cb, out in
            let saved = self.gcOrigin
            self.gcOrigin = [Float(plan.originPixels[0]), Float(plan.originPixels[1]), Float(scale)]
            defer { self.gcOrigin = saved }
            if self.drawsGPUI(plan, over: out, commandBuffer: cb, build: {
                $0.lens(rect: rect, canvas: canvas, scale: scale, progress: progress, dark: dark, drawsPill: true, followsTabs: false, plan: plan.core)
            }) { return true }
            if progress < 1, !self.vibrant(cb, out, MetalGlassVibrant(matrix: MetalGlassVibrant.offset(pillOffset), opacity: 1 - progress, shape: (rect, Double(rect.height) / 2)),
                                           canvas: CGSize(width: canvas[0], height: canvas[1]), scale: scale, gamma: 2.2) { return false }
            guard progress > 0.001 else { return true }
            let z = MetalGlassPress.lensSourceSize(lens: rect, scale: scale)
            return self.encode(plan, source: out, out: out, commandBuffer: cb, foregroundAspect: Double(z.width / z.height), layerOpacity: progress)
        }
    }

    func tabContent(_ plan: LoomMetalGlassGroup.Plan, tabs: GlassTabLens, canvas: [Double], scale: Double, dark: Bool, sheets: LoomTabSheets) -> (MTLCommandBuffer, MTLTexture) -> Bool {
        let rect = tabs.rect, size = CGSize(width: canvas[0], height: canvas[1]), gamma = plan.scene.renderOptions.targetGamma
        let area = CGRect(x: Double(plan.originPixels[0]) / scale, y: Double(plan.originPixels[1]) / scale, width: Double(plan.width) / scale, height: Double(plan.height) / scale)
        return { cb, out in
            let saved = self.gcOrigin
            self.gcOrigin = [Float(plan.originPixels[0]), Float(plan.originPixels[1]), Float(scale)]
            defer { self.gcOrigin = saved }
            func flat(_ picture: MTLTexture?, onto target: MTLTexture) -> Bool {
                picture.map { self.over(cb, [($0, MetalGlassPlacement(x: 0, y: 0, clip: nil))], onto: target) } ?? true
            }
            func layer(_ v: MetalGlassVibrant, over base: MTLTexture, mask: MTLTexture?, into role: String) -> MTLTexture? {
                guard let made = self.cached(role, out.width, out.height, out.pixelFormat),
                      self.controlPass(cb, made, "gc_vibrant_off_frag", canvas: size, params: v.parameters(canvas: size, scale: scale, gamma: gamma), texture: mask, texture1: base, clears: true) else { return nil }
                return made
            }
            func put(_ bar: (texture: MTLTexture, origin: [Int])?, onto target: MTLTexture) -> Bool {
                guard let bar else { return true }
                let place = MetalGlassPlacement(x: bar.origin[0] - plan.originPixels[0], y: bar.origin[1] - plan.originPixels[1], clip: nil)
                return self.over(cb, [(bar.texture, place)], onto: target)
            }
            guard put(sheets.bare, onto: out) else { return false }
            let step = tabs.backdrop(canvas: canvas, scale: scale)
            func bent(_ target: MTLTexture) -> Bool {
                guard let step else { return true }
                guard let snap = self.snapshot(cb, target, role: "control.snap") else { return false }
                return self.bend(snap, step, cb, onto: target, inside: snap, plan: plan, canvas: canvas, scale: scale)
            }
            func spread(_ target: MTLTexture) -> Bool {
                guard let step else { return true }
                guard let solid = self.snapshot(cb, out, role: "control.snap"), let moved = self.cached("control.spread", out.width, out.height, out.pixelFormat) else { return false }
                return self.bend(target, step, cb, onto: moved, inside: solid, plan: plan, canvas: canvas, scale: scale, clears: true)
                    && self.controlPass(cb, target, "gc_most_frag", canvas: size, params: [0], texture: moved)
            }
            let pill = MetalGlassVibrant(matrix: GlassTabInk.highlight(dark: dark), clamp: 0, opacity: 1 - tabs.optics, shape: (rect, Double(min(rect.width, rect.height)) / 2))
            func lit(_ target: MTLTexture, mask: MTLTexture? = nil) -> Bool {
                guard let (state, frame, radius) = sheets.press else { return true }
                let map: (CGPoint) -> CGPoint = { CGPoint(x: frame.minX + $0.x * CGFloat(state.scale), y: frame.minY + $0.y * CGFloat(state.scale)) }
                return MetalGlassVibrant.glows(state, shape: frame, map: map, scale: state.scale, radius: radius, dark: dark).allSatisfy {
                    var glow = $0
                    if mask != nil { glow.mask = area }
                    return self.vibrant(cb, target, glow, mask: mask, canvas: size, scale: scale, gamma: gamma)
                }
            }
            let same = MetalGlassVibrant(matrix: GlassTabInk.same, shape: pill.shape, glow: true)
            func neutral(_ target: MTLTexture) -> Bool {
                guard let ink = sheets.neutral else { return true }
                return self.vibrant(cb, target, MetalGlassVibrant(matrix: ink.matrix, clamp: 0, mask: area, floors: true), mask: ink.mask, canvas: size, scale: scale, gamma: gamma)
            }
            func around() -> Bool {
                neutral(out) && (sheets.neutral == nil || lit(out, mask: sheets.neutral?.mask)) && flat(sheets.rest, onto: out)
            }
            let raised = tabs.optics > 0.001
            guard !raised || around() else { return false }
            var early: (picture: MTLTexture, clean: MTLTexture)?
            if tabs.optics < 1 {
                guard let base = self.snapshot(cb, out, role: "control.bar"), put(sheets.clean, onto: base), !raised || neutral(base), bent(base), bent(out) else { return false }
                if tabs.optics > 0, tabs.iconOpacity < 1 {
                    guard let picture = self.snapshot(cb, base, role: "control.early"), self.highlight(cb, picture, pill, over: base, canvas: size, scale: scale, gamma: gamma),
                          let first = self.snapshot(cb, picture, role: "control.first"), lit(first),
                          let inside = layer(same, over: first, mask: nil, into: "control.ink"), flat(inside, onto: out),
                          let second = self.snapshot(cb, out, role: "control.second"), bent(second),
                          self.highlight(cb, second, pill, over: base, canvas: size, scale: scale, gamma: gamma),
                          self.controlPass(cb, second, "gc_mix_frag", canvas: size, params: [Float(tabs.iconOpacity)], texture: out),
                          self.copy(cb, from: second, to: out) else { return false }
                    early = (picture, base)
                } else {
                    guard self.highlight(cb, out, pill, over: base, canvas: size, scale: scale, gamma: gamma) else { return false }
                }
            } else {
                guard bent(out) else { return false }
            }
            let shades = raised && (sheets.inside != nil || sheets.selected != nil)
            guard shades || flat(sheets.below, onto: out) else { return false }
            var lifted = sheets.inside
            if let ink = sheets.selected {
                guard let bar = self.snapshot(cb, out, role: "control.under") else { return false }
                var color = MetalGlassVibrant(matrix: ink.matrix, clamp: 0, mask: area, glow: true, floors: true)
                if let early {
                    let tint = color
                    func inked(_ target: MTLTexture) -> Bool { self.vibrant(cb, target, tint, mask: ink.mask, canvas: size, scale: scale, gamma: gamma) }
                    guard inked(early.picture), lit(early.picture), self.copy(cb, from: early.picture, to: bar), bent(early.picture),
                          self.highlight(cb, early.picture, pill, over: early.clean, canvas: size, scale: scale, gamma: gamma), inked(early.picture),
                          self.controlPass(cb, early.picture, "gc_mix_frag", canvas: size, params: [Float(tabs.iconOpacity)], texture: bar),
                          self.copy(cb, from: early.picture, to: bar) else { return false }
                    color = MetalGlassVibrant(matrix: GlassTabInk.same, mask: area, glow: true)
                }
                guard let made = layer(color, over: bar, mask: ink.mask, into: "control.ink"),
                      early == nil || spread(made), early == nil || self.controlPass(cb, made, "gc_lift_frag", canvas: size, params: [0], texture: bar, texture1: out),
                      flat(lifted, onto: made) else { return false }
                lifted = made
            }
            guard raised else { return flat(lifted, onto: out) && around() }
            let z = MetalGlassPress.tabLensSourceSize(lens: rect, stretch: plan.core.root.shapeTransform, canvas: canvas, scale: scale)
            func glass(_ parts: GlassProgramParts) -> Bool {
                self.drawsGPUI(plan, over: out, commandBuffer: cb, build: {
                    $0.lens(rect: rect, canvas: canvas, scale: scale, progress: tabs.optics, dark: dark, drawsPill: false, followsTabs: true, parts: parts, plan: plan.core)
                }) || self.encode(plan, source: out, out: out, commandBuffer: cb, foregroundAspect: Double(z.width / z.height), parts: parts)
            }
            guard glass(.body), lifted.map({ self.bend($0, shade: shades ? sheets.below : nil, cb, onto: out, plan: plan, tabs: tabs, canvas: canvas, scale: scale) }) ?? true,
                  let kept = self.cached("control.edges", out.width, out.height, out.pixelFormat) else { return false }
            let edges = tabs.missedEdges(scale: scale, origin: plan.originPixels, size: [out.width, out.height])
            return self.copy(cb, edges, from: out, to: kept) && glass([.fringe, .rim]) && self.copy(cb, edges, from: kept, to: out)
        }
    }
}

struct LoomTabSheets {
    var below: MTLTexture?
    var inside: MTLTexture?
    var rest: MTLTexture?
    var selected: (mask: MTLTexture, matrix: [Double])?
    var neutral: (mask: MTLTexture, matrix: [Double])?
    var clean: (texture: MTLTexture, origin: [Int])?
    var bare: (texture: MTLTexture, origin: [Int])?
    var press: (state: MetalGlassPress.State, frame: CGRect, radius: Double)?
}

extension LoomGlassWarmUp {
    func start(_ gpui: LoomGlassGPUI, completion: ((Bool) -> Void)? = nil) {
        start(target: gpui.warmUpTarget, completion: completion)
    }
}

final class LoomGlassGPUI {
    private let renderer: ValueTransformer
    private var stats = LoomGlassDrawStats()

    init?(_ renderer: ValueTransformer) {
        guard (renderer.transformedValue(["glass"]) as? NSNumber)?.boolValue == true else { return nil }
        self.renderer = renderer
    }

    func missed(_ reason: String) -> Bool {
        if stats.missed(reason) { NSLog("Loom glass: Metal draws a frame because %@", reason) }
        return false
    }

    fileprivate func warmUpTarget() -> LoomGlassWarmUp.Target? {
        guard #available(macOS 10.14, *), let device = MTLCreateSystemDefaultDevice() else { return nil }
        return (device.registryID, { side in
            let descriptor = LoomMetalGlassPipelines.surfaceDescriptor(side, side)
            descriptor.storageMode = .private
            guard let frame = device.makeTexture(descriptor: descriptor),
                  let commandBuffer = device.makeCommandQueue()?.makeCommandBuffer() else { return nil }
            return { program in
                let encoded = self.warm(program, over: frame, commandBuffer: commandBuffer)
                if !encoded { NSLog("Loom glass: the GPUI renderer could not be warmed up") }
                return encoded
            }
        })
    }

    func warm(_ program: Data, over texture: MTLTexture, commandBuffer: MTLCommandBuffer) -> Bool {
        (renderer.transformedValue(["glassWarm", commandBuffer, texture, program]) as? NSNumber)?.boolValue == true
    }

    func encode(_ program: Data, over texture: MTLTexture, commandBuffer: MTLCommandBuffer) -> Bool {
        guard (renderer.transformedValue(["glass", commandBuffer, texture, program]) as? NSNumber)?.boolValue == true else { return false }
        stats.drew()
        return true
    }
}
