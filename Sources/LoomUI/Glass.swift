import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class LoomGlassLayer: LoomActionlessCALayer {}

final class LoomGlassOutlineMask: LoomActionlessShape {}

enum LoomGlassTemplates: GlassTemplateSource {
    static var cache: [LoomGlassKey: Data] = [:]

    static func clone(_ key: LoomGlassKey) -> [CALayer]? {
        guard let d = data(key) else { return nil }
        let u = try? NSKeyedUnarchiver(forReadingFrom: d)
        u?.requiresSecureCoding = false
        return u?.decodeObject(forKey: NSKeyedArchiveRootObjectKey) as? [CALayer]
    }
}

final class LoomGlass {
    let root = LoomGlassLayer()
    private(set) var key: LoomGlassKey?
    private var sized: [CALayer] = []
    private var rounded: [CALayer] = []
    private var backdrop: CALayer?
    private var layerLayout = LoomGlassLayerLayout()
    private var surface = LoomGlassTemplatePlan.Surface.template
    private var fallback: Bool { surface != .template }
    private var fill: CAShapeLayer?

    init() {
        root.anchorPoint = .zero
        root.masksToBounds = false
        root.isGeometryFlipped = true
    }

    private func setSurface(_ next: LoomGlassTemplatePlan.Surface, tint: CGColor?) {
        if fallback && next == .template {
            root.removeAnimation(forKey: "cornerRadius")
            root.cornerRadius = 0
        }
        surface = next
        root.backgroundColor = next == .rounded ? tint : nil
        root.borderWidth = next.borderWidth
        root.masksToBounds = next.masksToBounds
    }

    func configure(key: LoomGlassKey, tint: CGColor, border: CGColor) {
        guard let replacement = LoomGlassTemplatePlan.replacement(for: key, replacing: self.key, clone: LoomGlassTemplates.clone) else { return }
        self.key = key
        root.sublayers = nil
        (fill, backdrop) = (nil, nil)
        (sized, rounded) = ([], [])
        layerLayout = LoomGlassLayerLayout()
        setSurface(replacement.surface, tint: tint)
        if replacement.surface == .template {
            root.borderColor = nil
            root.backgroundFilters = nil
            func walk(_ l: CALayer) {
                l.delegate = LoomActionlessDelegate.shared
                if LoomGlassTemplatePlan.matchesTemplateSize(l.frame) { sized.append(l) }
                if LoomGlassTemplatePlan.matchesTemplateCornerRadius(l.cornerRadius) { rounded.append(l) }
                if (l.filters as? [NSObject])?.contains(where: { ($0.value(forKey: "name") as? String) == LoomGlassTemplatePlan.backdropFilterName }) == true { backdrop = l }
                for s in l.sublayers ?? [] { walk(s) }
            }
            for p in replacement.layers {
                walk(p)
                if !sized.contains(where: { $0 === p }) { sized.append(p) }
                root.addSublayer(p)
            }
        } else {
            root.borderColor = border
            root.backgroundFilters = LoomAlphaFilter.blur(20).map { [$0] }
        }
    }

    func layout(size: CGSize, radius: CGFloat, curve: LoomCurve?) {
        guard let update = layerLayout.update(size: size, radius: radius, animated: curve != nil, includesBackdrop: !fallback && backdrop != nil) else { return }
        let animationCurve = update.animationStartRadius == nil ? nil : curve
        root.frame = update.frame
        if fallback {
            if let c = animationCurve, let start = update.animationStartRadius {
                root.add(c.animation(keyPath: "cornerRadius", from: start), forKey: "cornerRadius")
            }
            root.cornerRadius = update.radius
            return
        }
        for l in sized {
            if let c = animationCurve {
                let from = l.presentation() ?? l
                l.add(c.animation(keyPath: "bounds", from: NSValue(rect: from.bounds)), forKey: "bounds")
                l.add(c.animation(keyPath: "position", from: NSValue(point: from.position)), forKey: "position")
            }
            l.frame = update.frame
        }
        for l in rounded {
            if let c = animationCurve {
                l.add(c.animation(keyPath: "cornerRadius", from: (l.presentation() ?? l).cornerRadius), forKey: "cornerRadius")
            }
            l.cornerRadius = update.radius
        }
        if let b = backdrop, let parameters = update.backdrop {
            parameters.forEachParameter { name, value, start in
                let path = "filters.glassBackground.\(name)"
                if let c = animationCurve, let start {
                    b.add(c.animation(keyPath: path, from: start), forKey: path)
                }
                b.setValue(value, forKeyPath: path)
            }
        }
    }

    func outline(_ path: CGPath?, tint: CGColor?) {
        let next = surface.withOutline(hasPath: path != nil, hasTint: tint != nil)
        if next != surface {
            setSurface(next, tint: tint)
            if next == .rounded {
                fill?.removeFromSuperlayer()
                fill = nil
            }
        }
        guard next == .outline, let path, let tint else { return }
        let layer = fill ?? LoomGlassOutlineMask()
        if fill == nil {
            fill = layer
            root.insertSublayer(layer, at: 0)
        }
        layer.frame = root.bounds
        layer.path = path
        layer.fillColor = tint
    }

    func reset() {
        root.removeFromSuperlayer()
        for l in sized { l.removeAllAnimations() }
        for l in rounded { l.removeAllAnimations() }
        backdrop?.removeAllAnimations()
        root.removeAllAnimations()
    }
}

final class LoomRootLayer: CALayer {
    var pinned = LoomPinnedLayers()

    func isPinned(_ layer: CALayer) -> Bool { pinned.contains(layer) }

    override var sublayers: [CALayer]? {
        get { super.sublayers }
        set { super.sublayers = pinned.unpinned(newValue) }
    }

    override func addSublayer(_ layer: CALayer) {
        if !isPinned(layer) { super.addSublayer(layer) }
    }

    override func insertSublayer(_ layer: CALayer, at idx: UInt32) {
        if !isPinned(layer) { super.insertSublayer(layer, at: idx) }
    }

    override func insertSublayer(_ layer: CALayer, above sibling: CALayer?) {
        if !isPinned(layer) { super.insertSublayer(layer, above: sibling) }
    }

    override func insertSublayer(_ layer: CALayer, below sibling: CALayer?) {
        if !isPinned(layer) { super.insertSublayer(layer, below: sibling) }
    }

    override func replaceSublayer(_ old: CALayer, with new: CALayer) {
        if isPinned(new) { old.removeFromSuperlayer() }
        else { super.replaceSublayer(old, with: new) }
    }
}

extension CALayer: GlassMountLayer {
    func clearGlassClipping() {
        mask = nil
        cornerRadius = 0
        masksToBounds = false
    }
}

extension LoomGlassSpecPolicy {
    init(_ v: Value, radius: CGFloat, theme: LoomTheme) {
        self.init(v, cornerRadius: radius, darkTheme: theme.isDark,
                  backgroundLightness: Self.lightness(theme.color(.token("background"), default: "background")))
    }

    static func lightness(_ c: CGColor) -> CGFloat {
        guard let rgb = c.converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components, rgb.count >= 3 else { return 1 }
        return LoomGlassSpecPolicy.lightness(rgb)
    }
}

extension LoomMetalGlassHost {
    static func glassSpec(_ v: Value, radius: CGFloat, theme: LoomTheme) -> LoomGlassSpec {
        let spec = LoomGlassSpecPolicy(v, radius: radius, theme: theme)
        return LoomGlassSpec(radius: spec.radius, tint: glassTint(spec, theme: theme), tintAlpha: spec.tintAlpha, appearance: spec.appearance,
                             shadow: spec.shadow, border: spec.border, forceBlur: spec.forceBlur, customTint: spec.customTint)
    }

    static func glassTint(_ spec: LoomGlassSpecPolicy, theme: LoomTheme) -> CGColor? {
        guard let tint = spec.tint else { return nil }
        let color: CGColor
        switch LoomGlassSpecPolicy.glassTint(tint) {
        case let .srgb(r, g, b, a): color = CGColor.loomSRGB(red: r, green: g, blue: b, alpha: a)
        case let .themed(ref, token): color = theme.color(ref, default: token)
        }
        return spec.colorAlpha.flatMap { color.copy(alpha: $0) } ?? color
    }

    func glassOutline(_ l: CALayer, _ data: String) -> CGPath? {
        guard !data.isEmpty, let path = LoomPathData.path(data) else { return nil }
        var fit = LoomEffectGeometry.fit(path.boundingBoxOfPath, in: l.bounds)
        return path.copy(using: &fit)
    }
}

protocol LoomGlassHost: LoomMetalGlassHost {
    var glassFactory: LoomGlassFactory? { get }
    var glassGroupFactory: LoomGlassGroupFactory? { get }
    var glassPool: [LoomGlassKey: [LoomGlass]] { get set }
    var hostedGlassPool: LoomHostedGlassPool<LoomHostedGlassSlot> { get }
    var glassTierPool: LoomGlassTierPool<LoomGlassTier> { get }
    var glassVisible: CGRect? { get }
    var hostedGlassChecked: CGRect? { get set }
    var hostedGlassTravel: CGFloat { get set }
    var hostedGlassScrolls: [ObjectIdentifier: CGPoint] { get set }
    var parkedHostedGlass: NSMapTable<LoomLayer, Element> { get }
    var liveHostedGlass: NSMapTable<LoomLayer, Element> { get }
    var liveGlassGroups: [ObjectIdentifier: LoomHostedGlassGroupSlot] { get set }
    var blendingGlassGroupCount: Int { get set }
    var blendingGlassContexts: NSMapTable<Element, LoomBlendingGlassContext> { get }
    var pluginsMoveGlass: Bool { get }
    var glassMotionPassStart: CFTimeInterval? { get }
    var pendingBlendingGlass: [(layer: LoomLayer, slot: LoomHostedGlassSlot, spec: LoomGlassSpec)] { get set }
    var glassPlacementClock: () -> CFTimeInterval { get }
    var scheduleGlassPlacement: (CFTimeInterval, DispatchWorkItem) -> Void { get }
    func blendingGlassRole(_ e: Element) -> LoomBlendingGlassRole
    func glassExitFade(_ e: Element, root: Element) -> ((Float) -> CAAnimation)?
    func applyBakedGlass(_ l: LoomLayer, _ s: LoomBackdropStyle, _ v: Value)
    func dropBakedGlass(_ l: LoomLayer)
}

extension LoomGlassHost {
    static func glassTransition(_ curve: LoomCurve) -> LoomGlassTransition {
        switch curve.kind {
        case let .timing(name): return LoomGlassTransition(duration: curve.duration, timingFunction: curve.timingFunction(name))
        case let .bezier(a, b, c, d): return LoomGlassTransition(duration: curve.duration, timingFunction: CAMediaTimingFunction(controlPoints: Float(a), Float(b), Float(c), Float(d)))
        case .spring: return LoomGlassTransition(duration: curve.duration, timingFunction: CAMediaTimingFunction(name: .easeOut))
        }
    }

    func applyHostedGlass(_ l: LoomLayer, _ s: LoomBackdropStyle, _ e: Element?, _ v: Value, factory: LoomGlassFactory) {
        guard hostView?.hostLayer is LoomRootLayer else { return }
        let size = l.bounds.size
        let cornerRadius = s.cornerRadius
        if let slot = l.surface?.hostedGlass,
           LoomHostedGlassPoolPolicy.canSkip(blends: slot.group?.owner?.blends == true, sameGeneration: slot.generation == themeGeneration,
                                             sameRadius: slot.cornerRadius == cornerRadius, sameBackdrop: slot.backdrop == v) {
            slot.size = size
            return
        }
        let spec = Self.glassSpec(v, radius: cornerRadius, theme: theme)
        let key = LoomHostedGlassPoolPolicy.poolKey(appearance: spec.appearance, forceBlur: spec.forceBlur)
        let surface = l.surfaceIfNeeded()
        let isNewMember = surface.hostedGlass == nil
        guard let (slot, replaced) = hostedGlassPool.acquire(
            current: surface.hostedGlass, key: key, backdrop: v,
            blends: { $0.group?.owner?.blends == true },
            matchesSpec: { $0.spec == spec }, matchesTint: { $0.spec?.tint == spec.tint },
            retire: { old in
                recycleHostedGlass(old)
                surface.hostedGlass = nil
            },
            make: { factory(spec).map { LoomHostedGlassSlot($0, poolKey: key) } }
        ) else { return }
        if slot !== surface.hostedGlass { surface.hostedGlass = slot }
        slot.backdrop = v
        slot.cornerRadius = cornerRadius
        if isNewMember, let e { observeBlendingGlassChange(e, structureChanged: true) }
        if LoomHostedGlassPoolPolicy.shouldQueue(newMember: isNewMember, motionPass: glassMotionPassStart != nil,
                                                 composing: pluginsMoveGlass, inGroup: e.flatMap(nearestBlendingGlassGroup) != nil) {
            slot.owner = l
            pendingBlendingGlass.append((l, slot, spec))
            return
        }
        placeHostedGlass(slot, on: l, style: s, element: e, spec: spec, replacing: replaced)
    }

    func placeHostedGlass(_ slot: LoomHostedGlassSlot, on l: LoomLayer, style s: LoomBackdropStyle, element e: Element?, spec: LoomGlassSpec, replacing replaced: LoomHostedGlassSlot? = nil) {
        let size = l.bounds.size
        let v = slot.backdrop
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        if let old = replaced, let tier = old.group { replaceBlendingGlass(old, with: slot, in: tier) }
        let tier = slot.group?.owner?.blends == true ? slot.group : e.flatMap { enclosingPooledGlassGroup($0, l, v) }.flatMap { joinGlassGroup(slot, $0, owner: l) }
        if let tier {
            slot.owner = l
            let blends = tier.owner?.blends == true
            if LoomHostedGlassPoolPolicy.needsUpdate(blends: blends, resized: slot.size != size, specChanged: slot.spec != spec,
                                                     generationChanged: slot.generation != themeGeneration) {
                let layout: LoomHostedGlassLayout = LoomHostedGlassPoolPolicy.groupLayout(blends: blends, deferred: .deferred, grouped: .grouped)
                slot.glass.update(spec, size: size, transition: nil, layout: layout)
                slot.spec = spec
                slot.generation = themeGeneration
                slot.refreshPlacement = blends
            }
            slot.size = size
            if !blends { placeGlassMember(slot, in: tier) }
            return
        }
        if let g = slot.group { leaveGlassGroup(slot, from: g) }
        slot.owner = l
        guard let hl = slot.mount(in: self, owner: l) else { return }
        let clip = LoomSurfaceValues.field(v, "clip")?.isTruthy == true
        if hl.masksToBounds != clip { hl.masksToBounds = clip }
        let radius = LoomHostedGlassPoolPolicy.clipRadius(spec.radius, size: size, clip: clip)
        if hl.cornerRadius != radius { hl.cornerRadius = radius }
        if clip, #available(macOS 10.15, *), hl.cornerCurve != .continuous { hl.cornerCurve = .continuous }
        let resized = slot.size != size
        if resized { slot.resizeWrapper(size) }
        if LoomHostedGlassPoolPolicy.needsUpdate(blends: false, resized: resized, specChanged: slot.spec != spec,
                                                 generationChanged: slot.generation != themeGeneration) {
            let morphs = resized && slot.size != .zero && l.animating
            if morphs, !s.pathData.isEmpty, let curve = l.curve {
                let held = LoomHostedGlassPoolPolicy.heldSize(current: slot.heldSize ?? slot.size, target: size)
                slot.glass.update(spec, size: held, transition: nil)
                slot.heldSize = held == size ? nil : held
                if held != size { settleHeldGlass(slot, owner: l, after: curve.delay + curve.duration) }
            } else {
                slot.glass.update(spec, size: size, transition: morphs ? l.curve.map(Self.glassTransition) : nil)
                slot.heldSize = nil
            }
            slot.spec = spec
            slot.size = size
            slot.generation = themeGeneration
        }
        switch LoomHostedGlassPoolPolicy.mask(s.mask, images: theme.images, hasPath: !s.pathData.isEmpty) {
        case let .image(image):
            let mask = hl.mask.flatMap { $0 is LoomGlassOutlineMask ? nil : $0 } ?? CALayer()
            mask.frame = CGRect(origin: .zero, size: size)
            mask.contents = image
            if hl.mask !== mask { hl.mask = mask }
        case .outline:
            shapeGlass(hl, l, s.pathData)
        case .none:
            if hl.mask != nil { hl.mask = nil }
        }
    }

    private func settleHeldGlass(_ slot: LoomHostedGlassSlot, owner l: LoomLayer, after delay: Double) {
        let generation = LoomHostedGlassPoolPolicy.advanceSettlement(&slot.settleGeneration)
        DispatchQueue.main.asyncAfter(deadline: .now() + max(0, delay)) { [weak slot, weak l] in
            guard let slot, let l, slot.settleGeneration == generation, slot.owner === l, slot.heldSize != nil, let spec = slot.spec else { return }
            slot.heldSize = nil
            LoomLayerTransaction.still { slot.glass.update(spec, size: slot.size, transition: nil) }
        }
    }

    func shapeGlass(_ target: CALayer, _ l: LoomLayer, _ data: String, offset: CGFloat = 0) {
        guard let outline = glassOutline(l, data) else {
            if target.mask is LoomGlassOutlineMask { target.mask = nil }
            return
        }
        let shiftValues = LoomHostedGlassPoolPolicy.shift(offset: offset, flipped: target.isGeometryFlipped, height: target.bounds.height)
        var shift = CGAffineTransform(a: 1, b: 0, c: 0, d: shiftValues.scaleY, tx: shiftValues.x, ty: shiftValues.y)
        let path = outline.copy(using: &shift) ?? outline
        let mask = target.mask as? LoomGlassOutlineMask ?? LoomGlassOutlineMask()
        let frame = CGRect(origin: .zero, size: target.bounds.size)
        if mask.frame != frame { mask.frame = frame }
        if let (curve, old) = LoomHostedGlassPoolPolicy.outlineAnimation(
            animating: l.animating, geometryOnly: l.geometryOnly, curve: l.curve,
            previous: (mask.presentation() ?? mask).path, path: path, elementCount: LoomSurfaceValues.elementCount
        ) {
            mask.add(curve.animation(keyPath: "path", from: old), forKey: "path")
        }
        if mask.path != path { mask.path = path }
        if target.mask !== mask { target.mask = mask }
    }

    func recycleHostedGlass(_ slot: LoomHostedGlassSlot) {
        if let g = slot.group {
            if g.owner?.blends == true { g.owner?.membershipDirty = true }
            leaveGlassGroup(slot, from: g)
        }
        slot.owner = nil
        slot.unmount(from: hostView?.hostLayer as? LoomRootLayer)
        slot.size = .zero
        slot.generation = -1
        slot.heldSize = nil
        LoomHostedGlassPoolPolicy.advanceSettlement(&slot.settleGeneration)
        hostedGlassPool.recycle(slot, backdrop: slot.backdrop)
    }

    func applyGlass(_ l: LoomLayer, _ e: Element) { e.withStyle { applyGlass(l, LoomBackdropStyle($0), e) } }

    func applyGlass(_ l: LoomLayer, _ s: LoomBackdropStyle, _ e: Element?) {
        if l.pressTransform != nil, !LoomGlassTouchPlan.isInteractive(s.backdrop) {
            LoomGlassTouch.apply(l, nil, spring: nil)
        }
        let nativeSegments = e?.kind == .segments && !s.glassSize.isEmpty && LoomMetalGlass.usable
        let wrapsSegments = e?.kind == .segments && !nativeSegments && (e?.textLayout as? SegmentsBox)?.key.compactStyle == nil
        let v = nativeSegments ? Value.null : wrapsSegments ? LoomSegmentsGeometry.glass(s.backdrop) : s.backdrop
        let mode = GlassSurfaceMode(glass: LoomSurfaceValues.field(v, "material")?.text == "glass", baked: MetalGlassLook.isBaked(v),
                                    metal: LoomMetalGlass.usable && (glassFactory == nil || MetalGlassLook.isGlass(v)), hosted: glassFactory != nil)
        mode.clearUnused { part in
            switch part {
            case .baked: dropBakedGlass(l)
            case .metal:
                if let m = l.surface?.metalGlass { recycleMetalGlass(m, from: l) }
            case .legacy:
                if let g = l.surface?.glass {
                    recycleGlass(g)
                    l.surface?.glass = nil
                }
            case .hosted:
                if let h = l.surface?.hostedGlass {
                    recycleHostedGlass(h)
                    l.surface?.hostedGlass = nil
                }
            case .tracking:
                parkedHostedGlass.removeObject(forKey: l)
                liveHostedGlass.removeObject(forKey: l)
            }
        }
        switch mode {
        case .none: return
        case .baked: return applyBakedGlass(l, s, v)
        case .metal: return applyMetalGlass(l, s, e, v)
        case .hosted:
            guard let factory = glassFactory, e.map({ !parksHostedGlass(l, $0) }) ?? true else { return }
            parkedHostedGlass.removeObject(forKey: l)
            applyHostedGlass(l, s, e, v, factory: factory)
            if let e, l.surface?.hostedGlass != nil, hostedGlassParkable { liveHostedGlass.setObject(e, forKey: l) }
            return
        case .legacy: break
        }
        let spec = LoomGlassSpecPolicy(v, radius: s.cornerRadius, theme: theme)
        let tint = Self.glassTint(spec, theme: theme) ?? LoomTheme.faded(theme.color(ColorRef(.string("card")), default: "card"), to: spec.tintAlpha)
        let border = spec.dark ? LoomTheme.rgb(0xFFFFFF, 0.10) : LoomTheme.rgb(0x000000, 0.04)
        let rgba = (LoomTheme.srgbComponents(tint) ?? []).map { CGFloat(($0 * 1000).rounded() / 1000) }
        let key = LoomGlassKey(dark: spec.dark, tint: rgba, shaped: !s.pathData.isEmpty)
        let surface = l.surfaceIfNeeded()
        let g = surface.glass ?? glassPool[key]?.popLast() ?? LoomGlass()
        if surface.glass == nil {
            if glassPool[key]?.isEmpty == true { glassPool[key] = nil }
            surface.glass = g
        }
        if g.root.superlayer !== l { l.insertSublayer(g.root, at: 0) }
        g.configure(key: key, tint: tint, border: border)
        g.layout(size: l.bounds.size, radius: spec.radius, curve: l.animating ? l.curve : nil)
        shapeGlass(g.root, l, s.pathData)
        g.outline((g.root.mask as? LoomGlassOutlineMask)?.path, tint: tint)
    }

    var tracksHostedGlass: Bool { parkedHostedGlass.count > 0 || liveHostedGlass.count > 0 }

    private var hostedGlassParkable: Bool { LoomHostedGlassParkingPolicy.hostedGlassParkable(lazy: LoomHostedGlassSlot.lazyHostedGlass, blendingGlassGroupCount: blendingGlassGroupCount) }

    private func parksHostedGlass(_ l: LoomLayer, _ e: Element) -> Bool {
        guard let v = glassVisible, hostedGlassParkable else { return false }
        guard LoomHostedGlassParkingPolicy.parksHostedGlass(frame: e.frame, visible: v, hosted: l.surface?.hostedGlass != nil) else { return false }
        parkHostedGlass(l, e)
        return true
    }

    private func parkHostedGlass(_ l: LoomLayer, _ e: Element) {
        if let slot = l.surface?.hostedGlass {
            recycleHostedGlass(slot)
            l.surface?.hostedGlass = nil
        }
        liveHostedGlass.removeObject(forKey: l)
        parkedHostedGlass.setObject(e, forKey: l)
    }

    func noteHostedGlassScroll(_ e: Element) {
        LoomHostedGlassParkingPolicy.noteHostedGlassScroll(e, scrolls: &hostedGlassScrolls, travel: &hostedGlassTravel)
    }

    func updateHostedGlass(visible: CGRect) {
        guard hostedGlassParkable else { return }
        guard LoomHostedGlassParkingPolicy.shouldUpdate(visible: visible, lastChecked: hostedGlassChecked, travel: hostedGlassTravel) else { return }
        hostedGlassChecked = visible
        hostedGlassTravel = 0
        if liveHostedGlass.count > 0, let live = liveHostedGlass.keyEnumerator().allObjects as? [LoomLayer] {
            for l in live {
                let slot = l.surface?.hostedGlass
                let e = slot == nil ? nil : hostedGlassOwner(of: l, in: liveHostedGlass)
                let step = LoomHostedGlassParkingPolicy.live(e, blends: slot?.group?.owner?.blends == true, visible: visible) { l.convert(l.bounds, to: root) }
                applyHostedGlassStep(step, l, e, in: liveHostedGlass)
            }
        }
        guard parkedHostedGlass.count > 0, let layers = parkedHostedGlass.keyEnumerator().allObjects as? [LoomLayer] else { return }
        for l in layers {
            let e = hostedGlassOwner(of: l, in: parkedHostedGlass)
            let step = LoomHostedGlassParkingPolicy.parked(e, visible: visible) { l.convert(l.bounds, to: root) }
            applyHostedGlassStep(step, l, e, in: parkedHostedGlass)
        }
    }

    private func hostedGlassOwner(of l: LoomLayer, in table: NSMapTable<LoomLayer, Element>) -> Element? {
        table.object(forKey: l).flatMap { $0.renderObject === l ? $0 : nil }
    }

    private func applyHostedGlassStep(_ step: LoomHostedGlassParkingPolicy.Step, _ l: LoomLayer, _ e: Element?, in table: NSMapTable<LoomLayer, Element>) {
        guard step != .keep else { return }
        if step != .park { table.removeObject(forKey: l) }
        guard step != .forget, let e else { return }
        LoomLayerTransaction.begin(animated: false)
        if step == .park { parkHostedGlass(l, e) } else { applyGlass(l, e) }
        LoomLayerTransaction.commit()
    }

    func recycleGlass(_ g: LoomGlass) {
        g.reset()
        guard let key = g.key, LoomHostedGlassParkingPolicy.shouldRecycle(poolCount: glassPool[key]?.count ?? 0) else { return }
        glassPool[key, default: []].append(g)
    }
}

extension LoomView {
    func pressedGlass(over e: Element) -> LoomPressedGlass? {
        GlassInteractionPlan.pressedAncestor(over: e, parent: { $0.parent }) { x in
            guard let entry = pressedGlass[ObjectIdentifier(x)], entry.element === x, entry.layer != nil else { return nil }
            return entry
        }
    }

    func unpressedFrame(_ r: CGRect, by glass: LoomPressedGlass, in content: CALayer?) -> CGRect {
        let p = glass.press
        guard let l = glass.layer, let parent = l.superlayer, p.m11 != 0, p.m22 != 0 else { return r }
        let (c, t) = LoomView.pressGeometry(l, parent, p, in: content ?? self.content)
        return LoomGlassPressGeometry.unpressedFrame(r, center: c, translation: t, scaleX: p.m11, scaleY: p.m22)
    }

    static func pressGeometry(_ l: CALayer, _ parent: CALayer, _ p: CATransform3D, in space: CALayer) -> (center: CGPoint, translation: CGPoint) {
        let c = space.convert(l.position, from: parent)
        let o = space.convert(CGPoint.zero, from: parent)
        let m = space.convert(CGPoint(x: p.m41, y: p.m42), from: parent)
        return (c, GlassInteractionPlan.pressOffset(origin: o, moved: m))
    }

    func followPress(_ layer: CALayer?, fallback: @autoclosure () -> CALayer?, _ glass: LoomPressedGlass?, spring: LoomSpring?) {
        guard let layer else { return }
        var target = CATransform3DIdentity
        if let glass, let l = glass.layer, let parent = l.superlayer, let space = layer.superlayer ?? fallback() {
            let p = glass.press
            let (c, t) = LoomView.pressGeometry(l, parent, p, in: space)
            let translation = LoomGlassPressGeometry.translation(position: layer.position, center: c, offset: t, scaleX: p.m11, scaleY: p.m22)
            target.m11 = p.m11
            target.m22 = p.m22
            target.m41 = translation.x
            target.m42 = translation.y
        }
        if LoomGlassTouchPolicy.shouldSkipFollowPress(hasSpring: spring != nil, transformsEqual: CATransform3DEqualToTransform(layer.transform, target)) { return }
        LoomLayerTransaction.begin(animated: false)
        let from = layer.presentation()?.transform ?? layer.transform
        if spring != nil { layer.removeAnimation(forKey: LoomGlassTouch.key) }
        layer.transform = target
        if LoomGlassTouchPolicy.shouldAnimatePress(hasSpring: spring != nil, transformsEqual: CATransform3DEqualToTransform(from, target)), let spring {
            layer.add(spring.press(from: from, to: target), forKey: LoomGlassTouch.key)
        }
        LoomLayerTransaction.commit()
    }
}

extension LoomHostedGlassSlot: LoomHostedGlassMember {}
