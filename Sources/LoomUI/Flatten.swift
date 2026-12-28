import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

typealias DrawOp = FlatOp<LoomTheme>
typealias FlatPlan = FlatDrawing<LoomTheme>

extension TextBox: FlatText {}

extension LoomTheme: FlatTheme {
    package func image(for e: Element, size: CGSize, scale: CGFloat) -> CGImage? {
        ImageLayer.image(for: e, size: size, theme: self, scale: scale)
    }

    package static func faded(_ color: CGColor, by opacity: CGFloat) -> CGColor {
        color.copy(alpha: color.alpha * opacity) ?? color
    }

    package static func drawnCorners(_ s: ElementStyle) -> LoomCornerRadii? {
        guard let radii = LoomCornerRadii(s.corners, fallback: s.cornerRadius), radii.drawn else { return nil }
        return radii
    }

    package static func text(_ e: Element, refreshedBy system: TextSystem?) -> TextBox? {
        if e.textStamp != e.styleStamp { system?.refreshPaintOnly(e) }
        return e.textLayout as? TextBox
    }

    package static func prepared(_ vector: LoomVector) -> VectorPrepared {
        LoomVectorRender.prepared(vector)
    }
}

final class FlatLayer: LoomLayer {
    override var canHaveNativeDescendants: Bool { false }
    var generation = 0
    var bareTextCell = false
    var nativeBackground = false
    var appliedBackground: CGColor?
    var usesContentsRect = false
    var appliedContentsRect = CGRect(x: 0, y: 0, width: 1, height: 1)

    func resetContentsRect() {
        guard usesContentsRect else { return }
        usesContentsRect = false
        contentsGravity = .bottomLeft
        appliedContentsRect = CGRect(x: 0, y: 0, width: 1, height: 1)
        contentsRect = appliedContentsRect
    }
    private(set) var displayedGeneration: Int?
    weak var renderer: LoomEffectHost?

    override var contents: Any? {
        get { super.contents }
        set {
            dropScene()
            super.contents = newValue
            displayedGeneration = newValue == nil ? nil : generation
            (renderer?.hostView as? LoomView)?.invalidateRenderedText()
        }
    }
    func keepDisplayedContents() {
        displayedGeneration = isPainted ? generation : nil
    }

    #if (DEBUG || LOOM_BENCH) && os(macOS)
    private var scene: GPUIFlatScene? { didSet { if scene !== oldValue { GPUIMirrorChanges.shared.touch(self, .contents) } } }
    override var gpuiDrawing: GPUIDrawing? { scene }
    override var shownContents: AnyObject? { contents as AnyObject? ?? scene }
    var isPainted: Bool { scene != nil || paintedContents != nil }

    private func dropScene() { scene = nil }

    func show(_ ops: [DrawOp], size: CGSize, scale: CGFloat) -> Bool {
        guard GPUIFlatScene.enabled, shader == nil else { return false }
        generation += 1
        if super.contents != nil { super.contents = nil }
        scene = GPUIFlatScene(ops, size: size, scale: scale, space: rasterSpace)
        displayedGeneration = generation
        (renderer?.hostView as? LoomView)?.invalidateRenderedText()
        return true
    }

    func showScene(_ cached: GPUIFlatScene) -> Bool {
        guard GPUIFlatScene.enabled, shader == nil else { return false }
        generation += 1
        if super.contents != nil { super.contents = nil }
        if scene !== cached {
            scene = cached
            (renderer?.hostView as? LoomView)?.invalidateRenderedText()
        }
        displayedGeneration = generation
        return true
    }

    override func render(in context: CGContext) {
        guard let scene, let picture = scene.picture else { return super.render(in: context) }
        LoomLayerTransaction.begin(animated: false)
        super.contents = picture
        super.render(in: context)
        super.contents = nil
        LoomLayerTransaction.commit()
    }
    #else
    var isPainted: Bool { paintedContents != nil }
    private func dropScene() {}
    func show(_ ops: [DrawOp], size: CGSize, scale: CGFloat) -> Bool { false }
    #endif

    private(set) var overlays: [FlatLayer?] = []

    override func commonInit() {
        super.commonInit()
        contentsGravity = .bottomLeft
    }

    func paint(_ plan: FlatPlan, size: CGSize, scale: CGFloat, async: Bool, repaint: Bool = false) {
        if !show(plan.ops, size: size, scale: scale) {
            FlatRasterizer.shared.render(self, ops: plan.ops, size: size, scale: scale, async: async, repaint: repaint)
        }
        if plan.overlays.isEmpty && overlays.isEmpty { return }
        var overlays: [FlatLayer?] = []
        swap(&overlays, &self.overlays)
        defer { swap(&overlays, &self.overlays) }
        for i in plan.overlays.indices {
            guard let (box, local) = plan.overlay(i, scale: scale) else {
                if i < overlays.count, let o = overlays[i] { o.removeFromSuperlayer(); overlays[i] = nil }
                continue
            }
            while overlays.count <= i { overlays.append(nil) }
            let o: FlatLayer
            if let existing = overlays[i] { o = existing } else {
                o = FlatLayer()
                overlays[i] = o
            }
            if o.superlayer !== self { addSublayer(o) }
            o.contentsScale = contentsScale
            o.rasterSpace = rasterSpace
            if o.frame != box { o.frame = box }
            if o.show(local, size: box.size, scale: scale) { continue }
            if let key = FlatImageKey(local, size: box.size, scale: scale, space: rasterSpace) {
                o.generation += 1
                let image = key.image(local, size: box.size, scale: scale)
                if o.contents as CFTypeRef? !== image as CFTypeRef? { o.contents = image }
            } else {
                FlatRasterizer.shared.render(o, ops: local, size: box.size, scale: scale, async: async, repaint: repaint)
            }
        }
        while overlays.count > plan.overlays.count {
            overlays.removeLast()?.removeFromSuperlayer()
        }
    }

    func clearOverlays() {
        guard !overlays.isEmpty else { return }
        var removed: [FlatLayer?] = []
        swap(&removed, &overlays)
        for o in removed { o?.removeFromSuperlayer() }
    }

    func orderOverlays(above lifted: [LoomHostLayer?]) {
        guard !overlays.isEmpty else { return }
        let chain = lifted.enumerated().flatMap { index, layer in
            let mounted = layer?.appKitLayer.flatMap { $0.superlayer === self ? $0 : nil }
            let overlay = index < overlays.count ? overlays[index] : nil
            return [mounted, overlay].compactMap { $0 }
        }
        guard chain.count > 1, let subs = sublayers else { return }
        var last = subs.firstIndex(of: chain[0]) ?? 0
        for i in 1..<chain.count {
            let at = subs.firstIndex(of: chain[i]) ?? -1
            if at > last && at >= 0 {
                last = at
                continue
            }
            insertSublayer(chain[i], above: chain[i - 1])
            return orderOverlays(above: lifted)
        }
    }
}

extension Flattener {
    static func isFlattenable(_ e: Element) -> Bool {
        hasFlatStyles(e, scope: .row, drawsItself: drawsItself)
    }

    static func isDrawnTextBox(_ e: Element) -> Bool {
        let s = e.style
        guard isTextBox(e), s.pressColor == nil, !e.defaultHoverFeedback, let radii = LoomCornerRadii(s.corners, fallback: s.cornerRadius), radii.drawn, radii.uniform != nil else { return false }
        return hasFlatStyles(e, scope: .drawnRoot, drawsItself: drawsItself)
    }

    static func textCellKind(_ e: Element, theme: LoomTheme) -> TextCellKind {
        let kind = textCellKind(e, margin: TextLayer.outset) { (theme.colorOrNil($0)?.alpha ?? 0) > 0 }
        guard kind != .none, !e.defaultHoverFeedback, hasFlatStyles(e, scope: .bareRoot, drawsItself: drawsItself) else { return .none }
        return kind
    }

    private static func drawsItself(_ e: Element) -> Bool {
        guard e.kind == .text else {
            let s = e.style
            return LoomImageNames.isWatched(LoomSymbolStyle.fallback(e, name: s.image) ?? s.image) || LoomImagePlacement.viewportRect(s.contentMode) != nil
        }
        if e.hasExtendedStyle {
            let s = e.style
            if TextSystem.hasSpoilers(s) || TextSystem.hasEmoji(s) { return true }
        }
        guard let box = e.textLayout as? TextBox else { return false }
        return box.rastersOnMain || !box.spoilers.isEmpty || !box.emojis.isEmpty
    }

    static func ops(_ e: Element, theme: LoomTheme, scale: CGFloat, text: TextSystem? = nil) -> [DrawOp] {
        plan(e, theme: theme, scale: scale, text: text).ops
    }

    static func plan(_ e: Element, theme: LoomTheme, scale: CGFloat, interfaceScale: CGFloat = 1, text: TextSystem? = nil, lift: (Element) -> Bool = { _ in false }, skipRootBackground: Bool = false) -> FlatPlan {
        FlatPlan(e, theme: theme, grid: LoomInterfaceScale(factor: interfaceScale, density: scale), shaper: text, isLifted: lift, skipRootBackground: skipRootBackground)
    }

    static func draw(_ ops: [DrawOp], size full: CGSize, scale: CGFloat, space: CGColorSpace) -> CGImage? {
        let size = CGSize(width: DrawOp.usedWidth(ops, size: full), height: full.height)
        guard let (pw, ph) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale), let ctx = LoomRasterSpace.context(width: pw, height: ph, space: space) else { return nil }
        ctx.scaleBy(x: scale, y: scale)
        ctx.translateBy(x: 0, y: size.height)
        ctx.scaleBy(x: 1, y: -1)
        draw(ops, in: ctx, scale: scale)
        return ctx.makeImage()
    }

    private static func draw(_ ops: [DrawOp], in ctx: CGContext, scale: CGFloat) {
        for op in ops {
            switch op {
            case let .translucent(_, alpha, content):
                if alpha <= 0 { continue }
                ctx.saveGState()
                ctx.setAlpha(alpha)
                ctx.beginTransparencyLayer(auxiliaryInfo: nil)
                draw(content, in: ctx, scale: scale)
                ctx.endTransparencyLayer()
                ctx.restoreGState()
            case let .fill(r, c, radius, ellipse):
                ctx.setFillColor(c)
                if ellipse { ctx.fillEllipse(in: r) } else if radius > 0 {
                    let corner = min(radius, min(r.width, r.height) / 2)
                    ctx.addPath(CGPath(roundedRect: r, cornerWidth: corner, cornerHeight: corner, transform: nil))
                    ctx.fillPath()
                } else { ctx.fill(r) }
            case let .drawnFill(r, c, radii):
                ctx.saveGState()
                ctx.addPath(radii.path(r))
                ctx.clip()
                ctx.setFillColor(c)
                ctx.fill(r)
                ctx.restoreGState()
            case let .stroke(r, c, w, radius):
                ctx.setStrokeColor(c)
                ctx.setLineWidth(w)
                let rr = r.insetBy(dx: w / 2, dy: w / 2)
                let corner = min(radius, min(rr.width, rr.height) / 2)
                ctx.addPath(CGPath(roundedRect: rr, cornerWidth: corner, cornerHeight: corner, transform: nil))
                ctx.strokePath()
            case let .text(r, box, c, inset, align):
                ctx.saveGState()
                TextLayer.drawText(box, in: ctx, bounds: r, color: c, inset: inset, align: align, backingScale: scale)
                ctx.restoreGState()
            case let .vector(r, v, prepared, current, tint):
                LoomVectorRender.draw(v, prepared, in: ctx, rect: r, current: current, tint: tint)
            case let .image(r, img, mode, imgScale, alpha, radius):
                ctx.saveGState()
                if alpha != 1 { ctx.setAlpha(alpha) }
                ctx.translateBy(x: r.minX, y: r.maxY)
                ctx.scaleBy(x: 1, y: -1)
                let bounds = CGRect(origin: .zero, size: r.size)
                if radius > 0 {
                    ctx.addPath(CGPath(roundedRect: bounds, cornerWidth: radius, cornerHeight: radius, transform: nil))
                    ctx.clip()
                } else if ImageLayer.clips(mode) {
                    ctx.clip(to: bounds)
                }
                if let insets = LoomImageTransform.slice(mode) ?? LoomImageTransform.nine(mode) {
                    LoomImageTransform.drawSlice(img, in: ctx, bounds: bounds, insets: insets, scale: imgScale)
                } else {
                    ctx.draw(img, in: LoomImageTransform.drawRect(CGSize(width: CGFloat(img.width) / imgScale, height: CGFloat(img.height) / imgScale), in: bounds, mode: mode.isEmpty ? "fit" : mode))
                }
                ctx.restoreGState()
            }
        }
    }
}

struct BareFlatTextKey: Hashable {
    static let cache = LoomImageCache<BareFlatTextKey>(byteLimit: 8 << 20, countLimit: 256)
    #if (DEBUG || LOOM_BENCH) && os(macOS)
    private static var scenes: [BareFlatTextKey: GPUIFlatScene] = [:]

    static func scene(for key: BareFlatTextKey, op: DrawOp, size: CGSize, scale: CGFloat, space: CGColorSpace) -> GPUIFlatScene {
        if let hit = scenes[key] { return hit }
        let made = GPUIFlatScene([op], size: size, scale: scale, space: space)
        if scenes.count >= 256 { scenes.removeAll(keepingCapacity: true) }
        scenes[key] = made
        return made
    }

    static func purgeScenes() {
        scenes.removeAll(keepingCapacity: true)
    }
    #endif

    let boxSerial: UInt64
    let width: CGFloat
    let height: CGFloat
    let rectX: CGFloat
    let rectY: CGFloat
    let rectWidth: CGFloat
    let rectHeight: CGFloat
    let insetTop: CGFloat
    let insetLeading: CGFloat
    let insetBottom: CGFloat
    let insetTrailing: CGFloat
    let align: UInt8
    let scale: CGFloat
    let palette: Int
    let color: CGColor
    let space: CGColorSpace

    init?(box: TextBox, rect: CGRect, size: CGSize, color: CGColor, inset: Insets, align: Align, scale: CGFloat, space: CGColorSpace) {
        if box.key.secret { return nil }
        boxSerial = box.serial
        width = size.width
        height = size.height
        rectX = rect.minX
        rectY = rect.minY
        rectWidth = rect.width
        rectHeight = rect.height
        insetTop = inset.top
        insetLeading = inset.leading
        insetBottom = inset.bottom
        insetTrailing = inset.trailing
        self.align = align.rawValue
        self.scale = scale
        palette = box.themed ? box.paletteIdentity : 0
        self.color = color
        self.space = space
    }

    func image(box: TextBox, rect: CGRect, inset: Insets, align: Align) -> CGImage? {
        if let hit = BareFlatTextKey.cache.get(self) { return hit }
        let ops: [DrawOp] = [.text(rect, box, color, inset, align)]
        let image = Flattener.draw(ops, size: CGSize(width: width, height: height), scale: scale, space: space)
        BareFlatTextKey.cache.set(self, image)
        return image
    }
}

struct FlatImageKey: Hashable {
    static let cache = LoomImageCache<FlatImageKey>(byteLimit: 4 << 20, countLimit: 256)

    private var numbers: [CGFloat] = []
    private var colors: [CGColor] = []
    private var texts: [TextKey] = []
    private var radii: [LoomCornerRadii] = []
    private var images: [CGImage] = []
    private var modes: [String] = []
    private var palettes: [Int] = []
    private var space: CGColorSpace

    init?(_ ops: [DrawOp], size: CGSize, scale: CGFloat, space: CGColorSpace) {
        self.space = space
        numbers = [size.width, size.height, scale]
        for op in ops {
            switch op {
            case let .drawnFill(r, c, rr):
                numbers += [0, r.minX, r.minY, r.width, r.height]
                colors.append(c)
                radii.append(rr)
            case let .text(r, box, c, inset, align):
                if box.key.secret { return nil }
                numbers += [1, r.minX, r.minY, r.width, r.height, box.width, inset.top, inset.leading, inset.bottom, inset.trailing, CGFloat(align.rawValue)]
                colors.append(c)
                texts.append(box.key)
                if box.themed { palettes.append(box.paletteIdentity) }
            case let .image(r, img, mode, imgScale, alpha, radius):
                numbers += [2, r.minX, r.minY, r.width, r.height, imgScale, alpha, radius]
                images.append(img)
                modes.append(mode)
            case let .fill(r, c, radius, ellipse):
                numbers += [ellipse ? 4 : 3, r.minX, r.minY, r.width, r.height, radius]
                colors.append(c)
            default:
                return nil
            }
        }
    }

    func image(_ ops: [DrawOp], size: CGSize, scale: CGFloat) -> CGImage? {
        if let hit = FlatImageKey.cache.get(self) { return hit }
        let image = Flattener.draw(ops, size: size, scale: scale, space: space)
        FlatImageKey.cache.set(self, image)
        return image
    }
}

final class FlatRasterizer {
    static let shared = FlatRasterizer()
    private let queue = DispatchQueue(label: "loom.flat", qos: .userInitiated, attributes: .concurrent)
    private lazy var afterFrame = LoomAfterFrameWork(queue: queue)
    typealias Job = (FlatLayer, Int, [DrawOp], CGSize, CGFloat, CGColorSpace)
    private var pictures = FlatPictureQueue<Job>()

    func beginSync() { pictures.beginFrame() }

    func waitForPending() {
        afterFrame.start()
        queue.sync(flags: .barrier) {}
    }

    func endSync() { endSync(useRasterWorkers: false) }

    func endThemeSync() { endSync(useRasterWorkers: true) }

    @inline(__always) private func endSync(useRasterWorkers: Bool) {
        let taken = pictures.endFrame { job in
            job.2.contains {
                if case .text = $0 { return true }
                return false
            }
        }
        guard let (first, jobs) = taken else { return }
        if let job = first {
            let image = Flattener.draw(job.2, size: job.3, scale: job.4, space: job.5)
            if job.0.generation == job.1 { job.0.contents = image }
            if jobs.isEmpty { return }
        }
        let images: [CGImage?]
        if useRasterWorkers, jobs.count >= 8 {
            images = LoomParallel.mapOnWorkers(jobs.count, queue: queue) { i in
                let job = jobs[i]
                return Flattener.draw(job.2, size: job.3, scale: job.4, space: job.5)
            }
        } else {
            images = LoomParallel.map(jobs.count) { i in
                let job = jobs[i]
                return Flattener.draw(job.2, size: job.3, scale: job.4, space: job.5)
            }
        }
        for (job, image) in zip(jobs, images) where job.0.generation == job.1 { job.0.contents = image }
    }

    func render(_ layer: FlatLayer, ops: [DrawOp], size: CGSize, scale: CGFloat, async: Bool, repaint: Bool = false) {
        layer.generation += 1
        let job: Job = (layer, layer.generation, ops, size, scale, layer.rasterSpace)
        if pictures.add(job, async: async, repaint: repaint) { return }
        layer.contents = Flattener.draw(ops, size: size, scale: scale, space: layer.rasterSpace)
    }

    func flush() {
        let repaints = pictures.takeRepaints()
        if !repaints.isEmpty {
            let images = LoomParallel.map(repaints.count) { i in Flattener.draw(repaints[i].2, size: repaints[i].3, scale: repaints[i].4, space: repaints[i].5) }
            for (job, image) in zip(repaints, images) where job.0.generation == job.1 { job.0.contents = image }
        }
        let jobs = pictures.takeBatch()
        guard !jobs.isEmpty else { return }
        afterFrame.add {
            let images = LoomParallel.map(jobs.count) { i in
                return Flattener.draw(jobs[i].2, size: jobs[i].3, scale: jobs[i].4, space: jobs[i].5)
            }
            DispatchQueue.main.async {
                LoomFrameCommit.deliver(refreshingShaders: true) {
                    for (job, image) in zip(jobs, images) where job.0.generation == job.1 {
                        LoomRetiredContents.retire(job.0.contents)
                        job.0.contents = image
                    }
                }
            }
        }
    }
}
