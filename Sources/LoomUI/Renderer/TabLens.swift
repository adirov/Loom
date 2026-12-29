import CLoomHost
import Foundation
import LoomCore
import LoomGeometry

struct TabLens {
    struct Look {
        let frame: CGRect
        let size: CGSize
        let optics: Double
        let lift: Double
        let moves: Bool

        var isRaised: Bool { optics > 0.001 }
        var glass: GlassTabLens { glass(frame) }
        var radii: Radii { .smooth(min(frame.width, frame.height) / 2, frame.size) }

        func glass(_ rect: CGRect) -> GlassTabLens { GlassTabLens(rect: rect, size: size, optics: optics, progress: lift) }
    }

    private var springs: LoomGlassLensSprings
    private var goal: (frame: CGRect, progress: Double)?

    init(followsTabs: Bool) { springs = LoomGlassLensSprings(followsTabs: followsTabs) }

    mutating func aim(_ frame: CGRect, progress: Double, animated: Bool, at time: Double) {
        if let goal, goal == (frame, progress) { return }
        goal = (frame, progress)
        if !springs.isPlaced { springs.place(frame, progress: 0) }
        guard animated else { return springs.place(frame, progress: progress) }
        springs.move(to: frame, progress: progress, receipt: time)
    }

    mutating func look(at time: Double) -> Look {
        let p = springs.presentation(at: time)
        return Look(frame: p.frame, size: p.size, optics: p.optics, lift: p.lift, moves: p.moves)
    }
}

final class TabGlass {
    let look: TabLens.Look
    let rect: CGRect
    let bar: CGRect
    let zoom: Double
    let frame: GlassProgramTabs
    private(set) lazy var plan = frame.plan(bar: bar, gamma: GlassRenderer.gamma)

    init(_ look: TabLens.Look, rect: CGRect, bar: CGRect, zoom: Double, dark: Bool) {
        (self.look, self.rect, self.bar, self.zoom) = (look, rect, bar, zoom)
        frame = GlassProgramTabs(tabs: look.glass(rect), dark: dark, canvas: GlassRenderer.canvas(zoom), scale: GlassHost.scale * zoom)
    }
}

extension GlassRenderer {
    enum TabLayer: Int {
        case highlight = -1, backdrop = -2, glass = -3, edge = -4, pickedBackdrop = -5, picked = -6, neutral = -7, selected = -8, iconBend = -9, iconBendAgain = -10, bend = -11, bendAgain = -12
    }

    func tabs(_ element: Element, _ layer: TabLayer, _ lens: TabGlass, opacity: Double) -> Bool {
        let look = lens.look, frame = lens.frame
        var numbers = [lens.zoom, Double(look.size.width), Double(look.size.height), look.optics, look.lift, opacity, frame.dark ? 1 : 0]
        for part in [lens.rect, lens.bar] { numbers += [Double(part.minX), Double(part.minY), Double(part.width), Double(part.height)] }
        return draw(GlassCacheID(element: ObjectIdentifier(element), part: layer.rawValue), GlassKey(numbers: numbers, text: [])) {
            guard let plan = lens.plan else { return lens.rect.intersects(Self.visible(lens.zoom)) ? nil : [] }
            return Self.program(plan) {
                switch layer {
                case .highlight: $0.tabHighlight(frame, opacity: opacity, gamma: Self.gamma)
                case .backdrop, .pickedBackdrop: $0.tabBackdrop(frame, plan: plan)
                case .glass: $0.tabGlass(frame, plan: plan)
                case .iconBend, .bend: $0.tabContent(frame, bend: 0, plan: plan)
                case .iconBendAgain, .bendAgain: $0.tabContent(frame, bend: 1, plan: plan)
                case .edge: $0.tabEdge(frame, plan: plan)
                case .picked: $0.tabGlass(frame, plan: plan) && $0.tabEdge(frame, plan: plan)
                case .neutral, .selected: false
                }
            }
        }
    }

    func tabInk(_ element: Element, _ layer: TabLayer, _ matrix: [Double], over area: CGRect, press: GlassProgramPress?, zoom: Double) -> Bool {
        var numbers = matrix + [zoom, Double(area.minX), Double(area.minY), Double(area.width), Double(area.height)]
        if let press { numbers += press.state.pictureNumbers + [press.radius, Double(press.frame.minX), Double(press.frame.minY), Double(press.frame.width), Double(press.frame.height)] }
        return draw(GlassCacheID(element: ObjectIdentifier(element), part: layer.rawValue), GlassKey(numbers: numbers, text: [])) {
            let canvas = GlassHost.canvas(at: zoom), scale = GlassHost.scale * zoom
            let pixels = [canvas.width, canvas.height].map { Int((Double($0) * scale).rounded()) }
            return GlassProgramDrawing.encode(frame: .window(pixels)) { $0.tabInk(matrix, over: area, press: press, canvas: canvas, scale: scale, gamma: Self.gamma) }
        }
    }
}

extension Painter {
    func stretch(_ bar: Element, _ stretch: LoomGlassStretch, _ spring: LoomGlassPressSpringParameters?) {
        setExternalGlassPress(bar, to: stretch.transform, timing: spring?.curve)
    }

    func glow(_ bar: Element, at point: CGPoint?) {
        let id = ObjectIdentifier(bar), held = swells[id].flatMap { $0.element === bar ? $0 : nil }
        guard let point else {
            if let held { held.press.endPress(at: held.press.pointer, time: GlassClock.now()) }
            return
        }
        if let held, held.press.pressed { return held.press.drag(to: point, time: GlassClock.now()) }
        guard GlassLook.isGlass(bar.style.backdrop) else { return }
        swells[id] = PressGlass(bar, at: point, press: LoomGlassTouchPlan.barGlow(height: Double(bar.layerFrame.height)))
    }

    func drawPill(_ frame: CGRect, _ radii: Radii, opacity: Double, _ c: Canvas) {
        c.fill(frame, radii, palette.ink(.token("text"), "text").opaque(Double(TabGroupPill.pillAlpha(dark: palette.isDark)) * opacity))
    }

    func placement(of e: Element, in row: Element) -> Affine {
        var place = Affine(), child = e
        while child !== row, let x = child.parent {
            place = place.pinned(child, in: x).inside(x, bodies)
            if x !== row, !x.kind.isTransparent {
                let shown = animated(x), frame = shown?.frame ?? x.layerFrame, own = pose(x, shown?.turn, frame), offset = transitions.pose(x)?.offset ?? .zero
                place = place.then(tabs?.pose(of: x, at: time).map { own.then($0.pose.affine(x, frame)) } ?? own).then(.translation(Double(offset.x), Double(offset.y)))
            }
            child = x
        }
        return place
    }

    func drawTabs(_ tabs: TabGroup, _ row: Element, _ c: Canvas, _ visible: Area) {
        guard !tabs.isEmpty, let group = tabs.group, let look = tabs.look(at: time) else { return drawCopies(row, c, visible) }
        let bar = row === group ? nil : glassLook(group), marker = tabs.marker(at: time)
        if look.moves || marker.moves { again(Self.glassFrame) }
        let scene = TabScene(painter: self, tabs: tabs, row: row, canvas: c, visible: visible, look: look, shown: marker.pill, bar: bar, dark: bar?.dark ?? palette.isDark)
        if row === group { scene.drawWhole() } else if look.isRaised { scene.drawRaised() } else { scene.drawResting() }
        guard let tab = tabs.pickup, let picked = tabs.pickedLook(at: time) else { return }
        scene.draw(tab, below: picked)
    }
}

private struct TabScene {
    let painter: Painter
    let tabs: TabGroup
    let row: Element
    let canvas: Canvas
    let visible: Area
    let look: TabLens.Look
    let shown: Double
    let bar: GlassLook?
    let dark: Bool

    private var hasGlass: Bool { bar != nil }
    private var zoom: Double? { canvas.place.zoom ?? (canvas.place.isStraight ? canvas.place.magnitude : nil) }
    private var place: Affine { zoom.map(canvas.place.unzoomed) ?? Affine() }
    private var bounds: CGRect { CGRect(origin: .zero, size: row.frame.size).insetBy(dx: -16, dy: -16) }
    private var area: Area { canvas.t.area(bounds).shared(visible) }
    private var inks: (neutral: String, selected: String)? { tabs.showsLens && (hasGlass || look.isRaised) ? tabs.inks : nil }

    private var stencil: Canvas {
        var stencil = canvas
        (stencil.alpha, stencil.clips, stencil.blend) = (1, [], nil)
        return stencil
    }

    func drawWhole() {
        let isDrawn = shown == 1 && canvas.alpha > 0.999 && zoom.map { painter.glass.lens(row, rect: place.bounds(look.frame), zoom: $0, progress: look.optics, dark: dark) } == true
        if !isDrawn { drawPill() }
        painter.drawCopies(row, canvas, visible)
    }

    func drawResting() {
        if !hasGlass || !glass(.highlight, lens(look)) { drawPill() }
        ink(.neutral) { around { drawIcons(canvas) } }
        ink(.selected) { inside(drawIcons) }
        drawItems(canvas)
    }

    func drawRaised() {
        let lens = lens(look), bends = glass(.backdrop, lens)
        ink(.neutral) { around { drawIcons(canvas) } }
        let isCut = !area.isEmpty && canvas.grouped(area, clears: false) {
            drawItems(canvas)
            loom_group_next()
            return around { stencil.fill(bounds, Radii(0), Ink(0, 0, 0)) } && canvas.finish(.mask)
        }
        if !isCut { drawItems(canvas) }
        guard bends, glass(.glass, lens) else {
            drawPill()
            ink(.selected) { inside(drawIcons) }
            _ = inside(drawItems)
            return
        }
        tabs.magnification = CGFloat(look.glass.magnification)
        ink(.selected) { inside(drawIcons) && glass(.iconBend, lens) && glass(.iconBendAgain, lens) }
        let isBent = canvas.grouped(canvas.t.area(look.frame), clears: true) {
            let bends = inside(drawItems) && glass(.bend, lens)
            drawShade(look)
            if bends { _ = glass(.bendAgain, lens) }
            return canvas.finish(.over)
        }
        if !isBent { _ = inside(drawItems) }
        tabs.magnification = 1
        _ = glass(.edge, lens)
    }

    func draw(_ tab: Element, below look: TabLens.Look) {
        let lens = lens(look), bends = glass(.pickedBackdrop, lens)
        if bends { drawShade(look) } else { painter.drawPill(look.frame, look.radii, opacity: 1, canvas) }
        var c = canvas
        c.t = painter.placement(of: tab, in: row).then(canvas.t)
        painter.draw(tab, painter.look(tab), c, visible, raised: true)
        if bends { _ = glass(.picked, lens) }
    }

    private func lens(_ look: TabLens.Look) -> TabGlass? {
        guard canvas.alpha > 0.999, let zoom else { return nil }
        return TabGlass(look, rect: place.bounds(look.frame), bar: place.bounds(tabs.bar), zoom: zoom, dark: dark)
    }

    private func glass(_ layer: GlassRenderer.TabLayer, _ lens: TabGlass?) -> Bool {
        lens.map { painter.glass.tabs(row, layer, $0, opacity: shown) } == true
    }

    private func ink(_ layer: GlassRenderer.TabLayer, _ shape: () -> Bool) {
        guard let inks, !area.isEmpty else { return }
        let isSelected = layer == .selected, name = isSelected ? inks.selected : inks.neutral
        let tint = painter.palette.ink(.token(name), name), color = [tint.r, tint.g, tint.b]
        let matrix = GlassTabInk.blend(isSelected ? GlassTabInk.selected(color, dark: dark) : GlassTabInk.neutral(dark: dark), from: color, by: hasGlass ? 1 : look.glass.iconOpacity)
        _ = canvas.grouped(area, clears: false) {
            if zoom.map({ painter.glass.tabInk(row, layer, matrix, over: place.bounds(bounds), press: isSelected ? nil : press, zoom: $0) }) != true { stencil.fill(bounds, Radii(0), tint) }
            loom_group_next()
            return shape() && canvas.finish(.mask)
        }
    }

    private var press: GlassProgramPress? {
        guard look.isRaised, let bar, let state = tabs.group.flatMap(painter.pressState) else { return nil }
        let frame = place.bounds(tabs.bar)
        return GlassProgramPress(state: state, frame: frame, radius: Double(min(bar.radius * CGFloat(place.magnitude), min(frame.width, frame.height) / 2)), dark: dark)
    }

    private func around(_ shape: () -> Void) -> Bool {
        shape()
        loom_group_next()
        stencil.fill(look.frame, look.radii, Ink(0, 0, 0))
        return canvas.finish(.erase)
    }

    private func inside(_ shape: (Canvas) -> Void) -> Bool {
        canvas.clipping(look.frame, look.radii, mixes: true, shape)
        return true
    }

    private func drawIcons(_ c: Canvas) {
        for icon in tabs.icons {
            let look = painter.look(icon)
            var c = c
            c.t = painter.placement(of: icon, in: row).then(c.t)
            if !look.skipped { painter.draw(icon, look, c, visible) }
        }
    }

    private func drawItems(_ c: Canvas) {
        tabs.keepsIcons = inks != nil
        painter.drawCopies(row, c, visible)
        tabs.keepsIcons = false
    }

    private func drawPill() { painter.drawPill(look.frame, look.radii, opacity: shown, canvas) }

    private func drawShade(_ look: TabLens.Look) {
        let r = canvas.t.bounds(look.frame), side = Float(min(r.width, r.height)) / 2, k = canvas.t.magnitude, shadow = look.glass.innerShadow
        loom_shadow(Float(r.minX), Float(r.minY), Float(r.width), Float(r.height), side, side, side, side, 0, Float(shadow.drop * k), Float(shadow.blur * k), 0, true, Ink(0, 0, 0, shadow.opacity * canvas.alpha).packed)
    }
}

extension Radii {
    static func smooth(_ radius: CGFloat, _ size: CGSize) -> Radii {
        var radii = Radii(Double(radius)).clamped(size)
        radii.isSmooth = true
        return radii
    }
}
