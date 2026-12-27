import LoomCore
import LoomCoreAnimationCA

struct LoomRenderedTextEntry: FindEntry {
    weak var element: Element?, layer: CALayer?, box: TextBox?
    let sourceRange: NSRange, glyphs: LoomFindGlyphGroup, flatGeneration: Int?, revealed: Bool
    var rust = false
    var text: NSString? { box?.string }
}

struct LoomFindHighlightStore {
    var overlays: [CAShapeLayer] = []
    let hasOldHighlights = false
    mutating func clear() { overlays.forEach { $0.removeFromSuperlayer() }; overlays.removeAll() }
    mutating func invalidate() { clear() }
}

extension LoomRenderedTextState { var overlays: [CAShapeLayer] { highlights.overlays } }

extension LoomView {
    typealias FindHighlightTarget = CALayer

    func collectLiveText(state: LoomRenderedTextState, budget: inout Int) -> LoomRenderedTextSnapshot {
        let laid = rustPage?.findLayers()
        if laid == nil { wakeSwiftLayout() }
        return Self.collectRenderedText(runtime.root, rootLayer: layer, state: state, budget: &budget, hidden: isHiddenOrHasHiddenAncestor, theme: theme, letters: laid ?? (loomRustControls ? rustPage?.displayedText() : nil))
    }

    static func collectRenderedText(_ root: Element, rootLayer: CALayer?, state: LoomRenderedTextState, budget: inout Int, hidden: Bool, theme: LoomTheme, letters: [ObjectIdentifier: CALayer]? = nil) -> LoomRenderedTextSnapshot {
        collectRenderedText(root, state: state, budget: &budget, hidden: hidden, initial: (flat: Optional<FlatLayer>.none, offset: CGPoint.zero)) { element, context in
            if letters != nil { return context }
            let ownFlat = element.renderObject as? FlatLayer, flat = ownFlat ?? context.flat
            let offset = flat == nil || ownFlat != nil ? CGPoint.zero : (element.kind.isTransparent ? context.offset : CGPoint(x: context.offset.x + element.frame.minX, y: context.offset.y + element.frame.minY))
            return (flat, offset)
        } read: { element, context, budget, omissions in
            let box = element.textLayout as? TextBox
            guard box != nil || element.textLayout == nil else { return nil }
            let shown = letters?[ObjectIdentifier(element)]
            let textLayer = letters == nil ? element.renderObject as? TextLayer : nil, layer: CALayer? = shown ?? textLayer ?? context.flat
            let painted = context.flat?.displayedGeneration == context.flat?.generation && context.flat?.paintedContents != nil
            let facts = FindTextFacts(isLaidOut: box != nil, isSecret: box?.key.secret ?? !element.style.secretText.isEmpty, isEmpty: box?.string.length == 0,
                                      isDisplayed: shown != nil || textLayer.map { $0.displayedBox === box } == true || painted,
                                      isPlain: box?.key.host == nil && textLayer?.roll == nil && textLayer?.letters == nil && textLayer?.morph == nil && textLayer?.shader == nil)
            let (omitted, clip) = facts.omission { layer.flatMap { findClip(in: $0, root: rootLayer, viewport: false) } }
            if let omitted { omissions.insert(omitted) }
            guard let box, let clip else { return nil }
            let revealed = textLayer?.revealed == true
            let origin = TextLayer.origin(box, bounds: shown?.bounds ?? textLayer?.bounds ?? CGRect(origin: .zero, size: element.frame.size),
                                          inset: shown == nil ? element.style.padding : Insets(), align: element.style.textAlign)
            let shift = textLayer == nil ? CGPoint(x: origin.x + context.offset.x, y: origin.y + context.offset.y) : origin
            var group = LoomFindGlyphGroup()
            box.forEachFindGlyph(revealed: revealed, color: textLayer?.color ?? theme.color(element.effectiveForeground, default: "text"), budget: &budget) { glyph in
                if let glyph = glyph.moved(by: shift, visibleIn: clip) { group.append(glyph) }
            }
            return (box.string, group, { LoomRenderedTextEntry(element: element, layer: layer, box: box, sourceRange: $0, glyphs: $1, flatGeneration: textLayer == nil ? context.flat?.generation : nil, revealed: revealed, rust: shown != nil) })
        }
    }

    func laidText(of element: Element) -> NSString? { (element.textLayout as? TextBox)?.string }

    func buildRow(_ index: Int, of list: Element) -> Element? {
        guard let row = runtime.realize(list, row: index) else { return nil }
        updateNow()
        return row
    }

    func revealsText(of element: Element) -> Bool { rustPage?.isLive != true && (element.renderObject as? TextLayer)?.revealed == true }

    func readProjectedRow(_ projected: (runtime: LoomRuntime, row: Element), like live: Element?, width: CGFloat, image: ((String) -> LoomPixelImage?)?,
                          budget: inout Int) -> (LoomRenderedTextSnapshot, LoomRenderedTextState)? {
        let root = projected.runtime.root!, projection = projectionTheme(images: image), textSystem = TextSystem(theme: projection)
        (textSystem.sharedBoxes, textSystem.scale) = (nil, self.renderer.scale)
        guard let size = LoomLazyTextFindSupport.place(root, width: width, with: LayoutEngine(measurer: textSystem)) else { return nil }
        let renderer = Renderer(theme: projection, offscreen: size)
        (renderer.scale, renderer.textSystem, renderer.flattenRows, renderer.flattenDrawnBoxes, renderer.createMargin, renderer.keepMargin) = (self.renderer.scale, textSystem, false, false, 32_768, 32_768)
        renderer.render(root, removed: [], animation: 0)
        live.map {
            Self.walkMatchingElements(live: $0, projected: projected.row) { source, target in
                if let from = source.renderObject as? TextLayer, let to = target.renderObject as? TextLayer, from.revealed, from.keepsReveal(to.box) { to.revealForTextProjection() }
            }
        }
        defer { renderer.detach(root) }
        let state = LoomRenderedTextState()
        return (Self.collectRenderedText(root, rootLayer: renderer.root, state: state, budget: &budget, hidden: false, theme: theme), state)
    }

    var findRevealScale: CGFloat { renderer.scale }
    func didRevealFindMatch() {}
    func findHighlightTarget(for entry: LoomRenderedTextEntry) -> CALayer? { layer == nil ? nil : entry.layer }
    func invalidateRenderedText() { accessibilityGroupContext = nil; dropRenderedText() }

    func findViewportTransform(for entry: LoomRenderedTextEntry) -> (clip: CGRect, toView: (CGRect) -> CGRect)? {
        guard let layer = entry.layer, let root = self.layer, let clip = findClip(in: layer, viewport: true) else { return nil }
        let presented = layer.presentation() ?? layer, destination = root.presentation() ?? root
        return (clip, { presented.convert($0, to: destination) })
    }

    func findScrollConverter(for entry: LoomRenderedTextEntry, in scroll: Element) -> ((CGRect) -> CGRect)? {
        guard let layer = entry.layer else { return nil }
        if entry.rust, let root = self.layer {
            let frame = rect(of: scroll), position = scroll.scrollPosition
            let dx = (scroll.kind == .hscroll ? position : 0) - frame.minX, dy = (scroll.kind == .scroll ? position : 0) - frame.minY
            return { layer.convert($0, to: root).offsetBy(dx: dx, dy: dy) }
        }
        guard let content = (scroll.renderObject as? ScrollLayer)?.content else { return nil }
        return { layer.convert($0, to: content) }
    }

    func findHighlightRects(for entry: LoomRenderedTextEntry, target: CALayer) -> ((LoomRenderedTextMatch) -> [CGRect])? {
        guard let root = self.layer, let clip = findClip(in: target, viewport: true) else { return nil }
        let presented = target.presentation() ?? target, destination = root.presentation() ?? root
        return { [bounds] match in
            let rects = entry.rects(of: match, in: clip)
            return rects.contains(where: { presented.convert($0, to: destination).cut(to: bounds) != nil }) ? rects : []
        }
    }

    func installFindHighlights(_ highlights: FindHighlights<CALayer>, color: CGColor, selectedColor: CGColor, in state: LoomRenderedTextState) {
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        for (layer, normal, active) in highlights.marks {
            for (rects, fill) in [(normal, color), (active, selectedColor)] where !rects.isEmpty {
                let path = CGMutablePath()
                path.addRects(rects)
                let overlay = CAShapeLayer()
                (overlay.actions, overlay.path, overlay.fillColor) = (["path": NSNull(), "fillColor": NSNull(), "position": NSNull(), "bounds": NSNull()], path, fill)
                layer.addSublayer(overlay)
                state.highlights.overlays.append(overlay)
            }
        }
    }

    func validateFindEntry(_ entry: LoomRenderedTextEntry, element: Element) -> Bool {
        guard let layer = entry.layer, let box = entry.box, element.textLayout as? TextBox === box else { return false }
        if entry.rust { return rustPage?.isLive == true && findClip(in: layer, viewport: false) != nil }
        if let text = layer as? TextLayer {
            guard text.owner === element, text.displayedBox === box, text.revealed == entry.revealed else { return false }
        } else if let flat = layer as? FlatLayer {
            guard flat.generation == entry.flatGeneration, flat.displayedGeneration == flat.generation else { return false }
        } else { return false }
        return findClip(in: layer, viewport: false) != nil
    }

    private func findClip(in source: CALayer, viewport: Bool) -> CGRect? { Self.findClip(in: source, root: layer, viewport: viewport) }

    private static func findClip(in source: CALayer, root: CALayer?, viewport: Bool) -> CGRect? {
        guard let root else { return nil }
        let bounds = (source as? TextLayer).map { $0.bounds.insetBy(dx: -$0.rasterOutset.width, dy: -$0.rasterOutset.height) } ?? source.bounds
        let layers = sequence(first: source, next: \.superlayer).lazy.map { ancestor -> FindClipLayer in
            let isPlain = !ancestor.isHidden && ancestor.opacity > 0 && ancestor.mask == nil
                && (ancestor as? LoomLayer)?.shader == nil && (ancestor as? LoomLayer)?.hasFilters != true
                && CATransform3DIsAffine(ancestor.transform) && CATransform3DIsIdentity(ancestor.sublayerTransform)
            return FindClipLayer(isRoot: ancestor === root, isPlain: isPlain, clips: ancestor.masksToBounds, scrolls: ancestor is ScrollLayer, cornerRadius: ancestor.cornerRadius) {
                let from = viewport ? (ancestor.presentation() ?? ancestor) : ancestor, to = viewport ? (source.presentation() ?? source) : source
                return FindClipLayer.Placement(zero: from.convert(CGPoint.zero, to: to), x: from.convert(CGPoint(x: 1, y: 0), to: to),
                                               y: from.convert(CGPoint(x: 0, y: 1), to: to), bounds: from.convert(ancestor.bounds, to: to))
            }
        }
        return FindClip.rect(bounds, through: layers, viewport: viewport)
    }
}
