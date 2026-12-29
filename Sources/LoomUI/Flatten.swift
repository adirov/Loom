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

    #if (DEBUG || LOOM_BENCH) && os(macOS)
    private var scene: GPUIFlatScene? { didSet { if scene !== oldValue { GPUIMirrorChanges.shared.touch(self, .contents) } } }
    override var gpuiDrawing: GPUIDrawing? { scene }
    override var shownContents: AnyObject? { contents as AnyObject? ?? scene }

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

    override func render(in context: CGContext) {
        guard let scene, let picture = scene.picture else { return super.render(in: context) }
        LoomLayerTransaction.begin(animated: false)
        super.contents = picture
        super.render(in: context)
        super.contents = nil
        LoomLayerTransaction.commit()
    }
    #else
    private func dropScene() {}
    #endif

    private(set) var overlays: [FlatLayer?] = []

    override func commonInit() {
        super.commonInit()
        contentsGravity = .bottomLeft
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

enum BareFlatTextKey: Hashable {
    static let cache = LoomImageCache<BareFlatTextKey>(byteLimit: 8 << 20, countLimit: 256)
    #if (DEBUG || LOOM_BENCH) && os(macOS)
    private static var scenes: [BareFlatTextKey: GPUIFlatScene] = [:]

    static func purgeScenes() {
        scenes.removeAll(keepingCapacity: true)
    }
    #endif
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

    func waitForPending() {
        afterFrame.start()
        queue.sync(flags: .barrier) {}
    }
}
