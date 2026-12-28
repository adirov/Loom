import CLoomHost
import Foundation
import LoomCore

extension Painter {
    func beginGlass() {
        glass.begin()
        grouped = []
        flatPanels = 0
        swells = swells.filter { $0.value.element != nil }
        segmented = segmented.filter { $0.value.element != nil }
        segmentStrips = segmentStrips.filter { $0.value.element != nil }
    }

    func glassFill(_ e: Element, _ look: GlassLook, _ c: Canvas, _ resting: Affine, _ bounds: CGRect, _ radii: Radii, _ shown: Moving?, _ ink: Ink?, gradient: Gradient?) -> (() -> Void)? {
        c.fill(bounds, radii, ink, gradient: gradient)
        return single(e, look, c, resting, bounds, corner: shown?.radii.tl) {
            guard e.style.backdrop == .null else { return surface(e.style.backdrop, c, bounds, radii) }
            c.fill(bounds, Radii(Double(bounds.height) / 2), palette.ink(.token("surface"), "surface"))
        }
    }

    func flatOutline(_ e: Element, _ c: Canvas, _ bounds: CGRect, frame: PathFrame?) {
        let backdrop = e.style.desktopBackdrop
        guard GlassPanel.covers(backdrop),
              let (vector, node, inner) = outline(e, c, bounds, frame: frame) else { return }
        let flat = GlassLook.isBaked(backdrop) && !GlassSetting.reducesTransparency ? nil : panel(backdrop)
        loom_path_begin()
        inner.trace(vector, node)
        loom_path_fill((flat?.fill ?? BakedGlass(backdrop, palette, size: bounds.size).inside).faded(c.alpha).packed, e.style.fillRule == "evenOdd")
        guard let line = flat?.line else { return }
        loom_path_begin()
        inner.trace(vector, node)
        loom_path_stroke(line.faded(c.alpha).packed, Float(0.5 * c.t.magnitude), 0, 0)
    }

    static func follows(_ t: Affine, _ factor: Double) -> Bool {
        abs(t.a - factor) < 1e-6 && abs(t.d - factor) < 1e-6 && abs(t.b) < 1e-6 && abs(t.c) < 1e-6
    }

    func glassLook(_ e: Element) -> GlassLook? {
        GlassLook.of(e, palette, keyWindow: glass.keyWindow(), pressed: swells[ObjectIdentifier(e)]?.press.pressed == true)
    }

    func pressState(_ e: Element) -> MetalGlassPress.State? {
        let id = ObjectIdentifier(e)
        guard glass.enabled, let held = swells[id], held.element === e else { return nil }
        let (state, moving) = held.state(at: GlassClock.now())
        if moving { again(Painter.glassFrame) }
        if !state.active && !held.press.pressed {
            swells[id] = nil
            return nil
        }
        return state
    }

    static let glassFrame = 1.0 / 120

    func answersWithGlass(_ e: Element) -> Bool { !reducesMotion && LoomGlassTouchPlan.target(e) != nil }

    func member(_ e: Element, _ look: GlassLook, _ base: Affine, _ bounds: CGRect, factor: Double, corner: Double?,
                frame: PathFrame? = nil, inheritedPress: Affine? = nil) -> GlassMember? {
        guard Self.follows(base, factor) else { return nil }
        var look = look
        let fields = e.style.backdrop.fields
        if let corner, corner > 0, fields?["radius"] == nil, fields?["cornerRadius"] == nil { look.radius = min(corner, Double(min(bounds.width, bounds.height)) / 2) }
        let external = externalGlassPose(e, size: bounds.size)
        look.radius *= factor * (external?.magnitude ?? 1) * (inheritedPress?.magnitude ?? 1)
        let press = swells[ObjectIdentifier(e)].flatMap { _ in pressState(e) }
        var shown = external.map { $0.then(base) } ?? base
        if let inheritedPress { shown = shown.then(inheritedPress) }
        let rect = shown.bounds(bounds)
        var made = GlassMember(element: e, rect: rect, look: look, press: press)
        if external != nil || inheritedPress != nil, e !== tabs?.group {
            let x = (external?.a ?? 1) * (inheritedPress?.a ?? 1), y = (external?.d ?? 1) * (inheritedPress?.d ?? 1), size = (x * y).squareRoot()
            made.stretch = abs(x - y) < 1e-6 ? nil : CGSize(width: x / size, height: y / size)
            made.origin = (inheritedPress.map { base.then($0) } ?? base).bounds(bounds).origin
            made.growth = Double(min(rect.width, rect.height)) / (Double(min(bounds.width, bounds.height)) * factor)
        }
        let data = e.style.pathData
        if !data.isEmpty {
            guard let shape = images.path(data), let path = GlassPath(shape.content, shape.node, into: rect, frame: frame) else { return nil }
            made.path = path
        }
        return made
    }

    func single(_ e: Element, _ look: GlassLook, _ c: Canvas, _ resting: Affine, _ bounds: CGRect, corner: Double?, frame: PathFrame? = nil, fallback: () -> Void) -> (() -> Void)? {
        guard !grouped.contains(ObjectIdentifier(e)) else { return nil }
        guard let zoom = resting.zoom, let made = member(e, look, resting.unzoomed(zoom), bounds, factor: 1, corner: corner, frame: frame) else {
            fallback()
            return nil
        }
        var finish: (() -> Void)?
        func paint() -> Bool {
            guard glass.glass([made], id: ObjectIdentifier(e), spacing: nil, zoom: zoom, opacity: c.alpha) else { return false }
            if look.contentLensing, e.hasChildren { finish = glass.captureContent([made], id: ObjectIdentifier(e), spacing: nil, zoom: zoom, opacity: c.alpha) }
            return true
        }
        var drawn = false
        if look.clip, made.path == nil {
            c.clipping(bounds, Radii()) { _ in drawn = paint() }
        } else {
            drawn = paint()
        }
        if !drawn { fallback() }
        return finish
    }

    private func mergesOutlines(_ e: Element) -> Bool {
        e.children.contains { !$0.style.hidden && (glassLook($0).map { $0.outlineBlur != nil } ?? mergesOutlines($0)) }
    }

    func group(_ container: Element, _ c: Canvas) -> (() -> Void)? {
        guard let zoom = c.place.zoom else { return nil }
        let place = c.place.unzoomed(zoom), apart = container.style.glassGroup == 0 && !mergesOutlines(container)
        var members: [GlassMember] = []
        var lensed = false
        var tiers = LoomGlassTiers<GlassMember>()
        func cover(_ e: Element, _ t: Affine) {
            guard apart, !e.style.hidden, !isUnseen(e) else { return }
            guard !e.kind.isTransparent else { return e.children.forEach { cover($0, t) } }
            let shown = animations.covers(e) ? self.shown(e).look : nil, frame = shown?.frame ?? e.layerFrame
            let resting = shifted(e, pose(e, shown?.turn, frame), in: e.layerFrame).then(t)
            tiers.cover(resting.bounds(CGRect(origin: .zero, size: frame.size)))
            guard !e.style.clip && !e.kind.isScroll else { return }
            let inside = viewed(e, resting)
            e.children.forEach { cover($0, inside) }
        }
        func join(_ made: GlassMember, _ role: LoomBlendingGlassRole) -> Bool {
            guard apart else {
                members.append(made)
                return true
            }
            return !role.isInteractive && tiers.add(made, frame: made.rect, capacity: MetalGlassUniforms.maxElements) { $0.sharesPass(with: made) }
        }
        func collect(_ e: Element, _ t: Affine, _ factor: Double, inheritedPress: Affine? = nil) {
            let t = viewed(e, t)
            for child in ordered(e) {
                let s = child.style
                if s.hidden { continue }
                var t = t
                if let reorder, reorder.drag.isActive {
                    if child === reorder.row { continue }
                    if child.parent === reorder.loop {
                        let shift = reorder.slide(of: child, at: time)
                        t = t.moved(Double(shift.x), Double(shift.y))
                    }
                }
                if child.kind.isTransparent {
                    collect(child, t, factor, inheritedPress: inheritedPress)
                    continue
                }
                if LoomGlassMembership.isPlainLeaf(child) {
                    cover(child, t)
                    continue
                }
                let role = LoomBlendingGlassRole(child, in: document, mergesPaths: true, isRaised: false)
                if !role.isBlocked { arrive(child, in: t) }
                let shown = role.isBlocked ? nil : animated(child)
                let opaque = shown?.opacity ?? Double(s.opacity) > 0.999
                if role.isBlocked || !opaque || transitions.pose(child) != nil || s.hidesBackface && (shown?.turn ?? Turn(child)).facesAway || cubes.rest(child) != nil {
                    cover(child, t)
                    continue
                }
                let frame = shown?.frame ?? child.layerFrame, bounds = CGRect(origin: .zero, size: frame.size)
                var resting = shifted(child, pose(child, shown?.turn, frame), in: child.layerFrame).then(t), factor = factor
                if let press = presses.current(child, at: time) {
                    let x = Double(frame.width * s.transformAnchor.x), y = Double(frame.height * s.transformAnchor.y)
                    resting = Affine.translation(-x, -y).then(.scale(press.scale, press.scale)).then(.translation(x, y)).then(resting)
                    factor *= press.scale
                }
                var joined = false
                if role.canJoin, let look = glassLook(child), glassSegments(child) == nil,
                   var made = member(child, look, resting, bounds, factor: factor, corner: shown?.radii.tl,
                                     frame: shown?.pathFrame, inheritedPress: inheritedPress) {
                    if apart { made.look.contentLensing = false }
                    joined = join(made, role)
                    lensed = lensed || joined && made.look.contentLensing
                }
                if role.isBoundary || role.blocksChildren(joined: joined) {
                    cover(child, t)
                    continue
                }
                var shownPress = inheritedPress
                if let press = externalGlassPose(child, size: bounds.size), let inverse = resting.inverse {
                    shownPress = inverse.then(press).then(resting).then(inheritedPress ?? Affine())
                }
                collect(child, resting, factor, inheritedPress: shownPress)
            }
            for pin in pins(in: e) {
                for view in pin.views { collect(view, t.moved(0, Double(pin.dy + animations.scrolled.slide.y)), factor, inheritedPress: inheritedPress) }
            }
        }
        if container.kind.isScroll {
            let outer = animations.scrolled
            if animations.enter(container) { again(1.0 / 60) }
            let slide = animations.scrolled.slide
            collect(container, Affine.translation(-Double(container.scrollOffset.x + slide.x), -Double(container.scrollOffset.y + slide.y)).then(place), 1)
            animations.scrolled = outer
        } else {
            collect(container, place, 1)
        }
        let passes = apart ? tiers.tiers : [Array(members.prefix(MetalGlassUniforms.maxElements))]
        for (tier, drawn) in passes.enumerated() where !drawn.isEmpty {
            guard glass.glass(drawn, id: ObjectIdentifier(container), tier: tier, spacing: Double(container.style.glassGroup), zoom: zoom, opacity: c.alpha) else { return nil }
            grouped.formUnion(drawn.map { ObjectIdentifier($0.element) })
        }
        guard lensed, let drawn = passes.first else { return nil }
        return glass.captureContent(drawn, id: ObjectIdentifier(container), spacing: Double(container.style.glassGroup), zoom: zoom, opacity: c.alpha)
    }

    func glassSegments(_ e: Element) -> MetalGlassSegmentSize? {
        guard glass.enabled, e.kind == .segments, !e.style.glassSize.isEmpty, !e.style.disabled, e.style.opacity >= 1 else { return nil }
        return MetalGlassSegmentSize(name: e.style.glassSize)
    }

    func glassControl(_ e: Element) -> SegmentedGlass? {
        guard let held = segmented[ObjectIdentifier(e)], held.element === e else { return nil }
        return held
    }

    func drawGlassSegments(_ e: Element, _ c: Canvas) -> Bool {
        let id = ObjectIdentifier(e)
        guard let size = glassSegments(e), let zoom = c.place.zoom, c.alpha > 0.999 else {
            segmented[id] = nil
            return false
        }
        let titles = LoomSegmentOption.read(e.style.steps).map(\.title)
        guard !titles.isEmpty else {
            segmented[id] = nil
            return false
        }
        let scale = GlassHost.scale
        let layout = { MetalGlassSegmentedLayout(labels: titles, advances: titles.map { self.glassLabels.advance($0, scale: scale) }, size: size) }
        let selected = LoomSegmentSelection.nearestIndex(of: e.style.value, count: titles.count)
        let control = glassControl(e) ?? SegmentedGlass(e, layout: layout(), selected: selected)
        control.configure(labels: titles, size: size, selected: selected, layout: layout)
        control.origin = control.origin(in: CGRect(origin: .zero, size: e.layerFrame.size))
        let dark = GlassLook.appearance(e.style.backdrop, palette), corner = c.t.unzoomed(zoom).apply(control.origin)
        let frame = control.frame(at: GlassClock.now(), dark: dark, key: glass.keyWindow(), origin: corner)
        guard glass.segmented(e, frame, zoom: zoom, labels: glassLabels) else {
            segmented[id] = nil
            return false
        }
        segmented[id] = control
        if frame.state.animating { again(Painter.glassFrame) }
        return true
    }

    public func segmentFrames(of e: Element) -> [CGRect] {
        if let control = glassControl(e) { return control.pillFrames() }
        return segmentsLayout(e).slots
    }

    func drawsLens(_ lens: (glass: TabLens.Look, thumb: Double, moves: Bool), of e: Element, _ c: Canvas, at frame: CGRect) -> Bool {
        if lens.moves { again(Painter.glassFrame) }
        var c = c, frame = frame
        if e.style.flipsForRightToLeft, c.place.isMirrored {
            c.t = Affine.scale(-1, 1).then(.translation(Double(e.layerFrame.width), 0)).then(c.t)
            frame.origin.x = e.layerFrame.width - frame.maxX
        }
        guard let zoom = c.place.zoom, c.alpha > 0.999, frame.width >= 2, frame.height >= 2 else { return false }
        return glass.lens(e, rect: c.place.unzoomed(zoom).bounds(frame), zoom: zoom, progress: lens.glass.lift, dark: false)
    }
}
