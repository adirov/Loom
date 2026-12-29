import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomLayoutPlans

public final class LoomTokenizedView: LoomTokenInputHost {
    public struct Style {
        public var background: CGColor
        public var grayBackground: CGColor
        public var textColor: CGColor
        public var grayTextColor: CGColor
        public var underSelectColor: CGColor
        public var accentColor: CGColor
        public var accentSelectColor: CGColor
        public var redColor: CGColor
        public var clearImage: CGImage
        public var placeholder: String
        public var font: LoomFont
        public var inputFont: LoomFont
        public var imageScale: CGFloat

        public init(background: CGColor, grayBackground: CGColor, textColor: CGColor, grayTextColor: CGColor, underSelectColor: CGColor, accentColor: CGColor, accentSelectColor: CGColor, redColor: CGColor, clearImage: CGImage, placeholder: String, font: LoomFont = .systemFont(ofSize: 14), inputFont: LoomFont = .systemFont(ofSize: 13), imageScale: CGFloat = 2) {
            self.background = background
            self.grayBackground = grayBackground
            self.textColor = textColor
            self.grayTextColor = grayTextColor
            self.underSelectColor = underSelectColor
            self.accentColor = accentColor
            self.accentSelectColor = accentSelectColor
            self.redColor = redColor
            self.clearImage = clearImage
            self.placeholder = placeholder
            self.font = font
            self.inputFont = inputFont
            self.imageScale = imageScale
        }
    }

    public var style: Style {
        didSet { applyStyle() }
    }

    public private(set) var tokens: [LoomInputToken] = []
    public private(set) var isFocused = false
    public var onTokens: (([LoomInputToken]) -> Void)?
    public var onText: ((String) -> Void)?
    public var onHeight: ((CGFloat, Bool) -> Void)?
    public var onFocus: ((Bool) -> Void)?
    public var onDeleteAtStart: (() -> Void)?

    public var isEnabled = true {
        didSet {
            guard isEnabled != oldValue else { return }
            updateEditorState()
        }
    }

    public let layer = CALayer()
    var layerFollowsFrame = false
    private(set) var scrolling: LoomTokenScroll
    private var size: CGSize { scrolling.size }
    var scrollY: CGFloat { scrolling.offset }

    public var frame: CGRect {
        didSet {
            if frame.size != oldValue.size { setFrameSize(frame.size) }
            placeLayer()
            placeInput()
        }
    }

    public var bounds: CGRect { scrolling.bounds }

    let container = CALayer()
    let placeholder = CALayer()
    let placeholderText = CALayer()
    private var knob: CALayer?
    private(set) var tokenLayers: [TokenLayer] = []
    private var failed: Set<Int64> = []
    var contentHeight: CGFloat { scrolling.content }
    private var clearSize = CGSize.zero
    struct TitleRaster {
        let image: CGImage?
        let size: CGSize
        let fittingWidth: CGFloat?
    }

    private var titles = LoomTokenTitles<TitleRaster>()
    var selectedIndex: Int? {
        didSet { if selectedIndex != oldValue { paintTokens() } }
    }

    public init(frame: CGRect, style: Style) {
        self.style = style
        self.frame = frame
        scrolling = LoomTokenScroll(size: frame.size)
        super.init()
        layer.actions = LoomTokenizedView.noActions
        layer.anchorPoint = .zero
        layer.masksToBounds = true
        layer.cornerRadius = 10
        layer.bounds = CGRect(origin: .zero, size: size)
        container.loomContinuousCorners = true
        mount(placeholderText, in: placeholder)
        mount(placeholder, in: container)
        mount(container, in: layer, clipped: true)
        configureInput()
        applyStyle()
    }

    private func mount(_ child: CALayer, in parent: CALayer, clipped: Bool = false) {
        child.actions = Self.noActions
        child.anchorPoint = .zero
        child.edgeAntialiasingMask = []
        child.masksToBounds = clipped
        parent.addSublayer(child)
    }

    public func backingPropertiesChanged() { applyStyle() }

    func placeLayer() {
        let origin = layerFollowsFrame ? frame.origin : .zero
        if layer.position != origin { LoomLayerTransaction.still { layer.position = origin } }
    }

    private(set) var inputFrame = CGRect.zero
    var caret = LoomTokenCaret()

    public func localPoint(_ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x - frame.minX, y: point.y - frame.minY + scrollY)
    }

    public var isBare = false {
        didSet { if isBare != oldValue { applyStyle() } }
    }

    var label = "" {
        didSet { if label != oldValue { updateAccessibility() } }
    }

    private func applyStyle() {
        LoomLayerTransaction.begin(animated: false)
        titles.removeAll()
        layer.backgroundColor = isBare ? nil : style.background
        layer.cornerRadius = isBare ? 0 : 10
        container.backgroundColor = isBare ? nil : style.grayBackground
        container.cornerRadius = layer.cornerRadius
        styleInput()
        let image = LoomTokenizedView.lineImage(style.placeholder, font: style.font, color: style.grayTextColor, maxWidth: .greatestFiniteMagnitude, scale: scale)
        placeholderText.contents = image.image
        placeholderText.contentsScale = scale
        placeholderText.frame = LoomTokenizedView.padded(CGRect(origin: .zero, size: image.size))
        placeholder.backgroundColor = container.backgroundColor
        placeholder.bounds = CGRect(origin: .zero, size: image.size)
        let imageScale = max(1, style.imageScale)
        clearSize = CGSize(width: CGFloat(style.clearImage.width) / imageScale, height: CGFloat(style.clearImage.height) / imageScale)
        for t in tokenLayers { renderToken(t) }
        paintTokens()
        LoomLayerTransaction.commit()
        layoutContainer(animated: false)
    }

    private var maxTokenWidth: CGFloat { bounds.width - 10 - LoomTokenFlow.tokenChrome }

    private func renderToken(_ t: TokenLayer) {
        let key = t.token.title
        let scale = self.scale
        let image = titles.raster(of: key, scale: scale) ?? {
            let raster = Self.lineImage(key, font: style.font, color: style.underSelectColor, maxWidth: maxTokenWidth, scale: scale)
            titles.store(raster, of: key, fittingWidth: raster.fittingWidth, scale: scale)
            return raster
        }()
        let placed = LoomTokenFlow.token(title: image.size, clear: clearSize)
        t.bounds = CGRect(origin: .zero, size: placed.size)
        t.cornerRadius = LoomTokenFlow.tokenHeight / 2
        t.title.contents = image.image
        t.title.contentsScale = scale
        t.title.frame = LoomTokenizedView.padded(placed.title)
        t.clear.contents = style.clearImage
        t.clear.contentsScale = scale
        t.clear.frame = placed.clear
    }

    private func tokenColor(_ t: TokenLayer) -> CGColor {
        switch LoomTokenInk(selected: t.isSelected, failed: t.isFailed) {
        case .accent: return style.accentColor
        case .accentSelected: return style.accentSelectColor
        case .failed: return style.redColor
        case .failedSelected: return highlightedRed()
        }
    }

    private func paintTokens() {
        LoomLayerTransaction.begin(animated: false)
        let selected = selectedIndex.flatMap { $0 < tokens.count ? tokens[$0].id : nil }
        for t in tokenLayers {
            t.isSelected = selected == t.token.id
            t.isFailed = failed.contains(t.token.id)
            t.backgroundColor = tokenColor(t)
        }
        LoomLayerTransaction.commit()
    }

    public func addTokens(_ added: [LoomInputToken], animated: Bool) {
        guard !added.isEmpty else { return }
        appendLayers(added)
        didAddTokens(animated: animated)
    }

    private func appendLayers(_ added: [LoomInputToken]) {
        tokens.append(contentsOf: added)
        LoomLayerTransaction.begin(animated: false)
        for token in added {
            let t = TokenLayer(token)
            mount(t.title, in: t, clipped: true)
            mount(t.clear, in: t, clipped: true)
            renderToken(t)
            t.isFailed = failed.contains(token.id)
            t.backgroundColor = tokenColor(t)
            mount(t, in: container, clipped: true)
            tokenLayers.append(t)
        }
        LoomLayerTransaction.commit()
    }

    private func didAddTokens(animated: Bool, scrollLimit: CGFloat? = nil) {
        clearInput()
        layoutContainer(animated: animated)
        scroll(to: scrollLimit ?? contentHeight)
        onTokens?(tokens)
    }

    public func removeTokens(_ ids: [Int64], animated: Bool) {
        guard let removal = LoomTokenRemoval(of: ids, from: tokens, selected: selectedIndex, sharesTitles: titles.count < tokens.count) else { return }
        tokens = removal.tokens
        removal.unusedTitles.forEach { titles.forget($0) }
        let removalMotion = loom_token_transition(true, animated, animated && LoomAccessibilityDisplay.reduceMotion())
        tokenLayers.removeAll { layer in
            guard removal.removed.contains(layer.token.id) else { return false }
            fadeOut(layer, motion: removalMotion)
            return true
        }
        selectedIndex = removal.selected
        layoutContainer(animated: animated)
        onTokens?(tokens)
    }

    public func setTokens(_ list: [LoomInputToken], animated: Bool) {
        let previousScrollLimit = scrolling.limit
        var change = LoomTokenChange(from: tokens, to: list)
        if !change.removed.isEmpty {
            removeTokens(change.removed.map(\.id), animated: animated)
            change = LoomTokenChange(from: tokens, to: list)
        }
        if !change.added.isEmpty { appendLayers(change.added) }
        if change.rearranged {
            let arrangement = LoomTokenArrangement(from: tokens, to: list, selected: selectedIndex)
            tokenLayers = arrangement.order.map { tokenLayers[$0] }
            for index in arrangement.renamed {
                let layer = tokenLayers[index]
                titles.forget(layer.token.title)
                layer.token = list[index]
                renderToken(layer)
            }
            tokens = list
            selectedIndex = arrangement.selected
        }
        if !change.added.isEmpty {
            didAddTokens(animated: animated, scrollLimit: previousScrollLimit)
        } else if change.rearranged {
            layoutContainer(animated: animated)
        }
        if change.rearranged { postLayoutChange() }
    }

    private func fadeOut(_ t: TokenLayer, motion: LoomTokenTransition) {
        guard motion.fades else { return t.removeFromSuperlayer() }
        let from = t.presentation()?.opacity ?? t.opacity
        LoomLayerTransaction.begin(animated: false)
        CATransaction.setCompletionBlock { [weak t] in t?.removeFromSuperlayer() }
        t.opacity = 0
        t.add(LoomTokenMotion.ease.animation(keyPath: "opacity", from: from, to: Float(0)), forKey: "opacity")
        if motion.pops { t.animatePop(appearing: false) }
        LoomLayerTransaction.commit()
    }

    public func markAsFailed(_ ids: [Int64], animated: Bool) {
        failed = Set(ids)
        paintTokens()
        let shaking = tokenLayers.filter { failed.contains($0.token.id) }
        shaking.forEach(shake)
        if !shaking.isEmpty { LoomModalMorph.systemBeep() }
    }

    public func removeAllFailed(animated: Bool) {
        failed = []
        paintTokens()
    }

    public func rect(forToken id: Int64) -> CGRect? {
        tokenLayers.first { $0.token.id == id }?.frame
    }

    public func hostRect(forToken id: Int64) -> CGRect? {
        rect(forToken: id).map(hostRect)
    }

    func hostRect(_ rect: CGRect) -> CGRect {
        scrolling.hostRect(rect, in: frame)
    }

    func visibleRect(_ rect: CGRect) -> CGRect? { scrolling.visibleRect(rect, in: frame) }

    public static func layout(widths: [CGFloat], width: CGFloat) -> (origins: [CGPoint], end: CGPoint, contentHeight: CGFloat) {
        LoomTokenFlow.layout(widths: widths, width: width)
    }

    private var appliedHeight = LoomTokenHeight()

    private func layoutContainer(animated: Bool) {
        LoomLayerTransaction.begin(animated: false)
        var slots = tokenLayers.map { LoomTokenSlot(width: $0.bounds.width, x: 0, y: 0) }
        let laid = loom_token_layout(&slots, tokenLayers.count, bounds.width, animated, LoomAccessibilityDisplay.reduceMotion())
        let fresh = LoomTokenMotion(laid.fresh), kept = LoomTokenMotion(laid.kept)
        for (t, slot) in zip(tokenLayers, slots) {
            let motion = t.fresh ? fresh : kept
            move(t, to: CGPoint(x: slot.x, y: slot.y), motion.move)
            if motion.fadesIn {
                let fadeIn = LoomTokenMotion.ease.animation(keyPath: "opacity", from: Float(0), to: Float(1))
                t.add(fadeIn, forKey: "opacity")
                t.clear.add(fadeIn, forKey: "opacity")
                if motion.pops { t.animatePop(appearing: true) }
            }
            t.fresh = false
        }
        inputFrame = laid.editor.frame.tokenRect
        placeInput()
        move(placeholder, to: CGPoint(x: laid.editor.x, y: laid.editor.y), animated ? .slide : .jump)
        fade(placeholder, to: laid.opacity, animated: animated)
        scrolling.content = CGFloat(laid.height)
        resize(container, to: CGSize(width: bounds.width, height: contentHeight), animated: animated)
        LoomLayerTransaction.commit()
        if let change = appliedHeight.apply(contentHeight, animated: animated) {
            resizeSelf(height: change.height, animated: change.animate)
            if change.notify { onHeight?(change.height, animated) }
        }
        scroll(to: bounds.minY)
        if !toolTipTags.isEmpty || tokenLayers.contains(where: { $0.toolTip != nil }) { updateToolTips() }
    }

    private func fade(_ l: CALayer, to opacity: Float, animated: Bool) {
        guard l.opacity != opacity else { return }
        let from = l.presentation()?.opacity ?? l.opacity
        l.opacity = opacity
        if animated { l.add(LoomTokenMotion.ease.animation(keyPath: "opacity", from: from, to: opacity), forKey: "opacity") }
    }

    private func resize(_ l: CALayer, to size: CGSize, animated: Bool) {
        guard l.bounds.size != size else { return }
        let from = l.presentation()?.bounds ?? l.bounds
        l.bounds = CGRect(origin: .zero, size: size)
        if animated { animateBounds(l, from: from) }
    }

    private var shownBounds: CGRect?

    private func resizeSelf(height: CGFloat, animated: Bool) {
        let from = layer.presentation()?.bounds ?? shownBounds ?? bounds
        if frame.height != height { frame.size.height = height }
        if animated, from.height != layer.bounds.height {
            animateBounds(layer, from: from)
        }
        shownBounds = bounds
    }

    private func setFrameSize(_ newSize: CGSize) {
        let widthChanged = newSize.width != size.width
        scrolling.size = newSize
        LoomLayerTransaction.still { layer.bounds = bounds }
        if widthChanged {
            let previous = titles
            titles.removeAll()
            let width = maxTokenWidth
            let scale = self.scale
            for layer in tokenLayers where !titles.keep(layer.token.title, from: previous, width: width, scale: scale, drawnAt: layer.title.contentsScale) {
                renderToken(layer)
            }
            layoutContainer(animated: false)
        }
    }

    func scroll(to y: CGFloat) {
        guard scrolling.move(to: y) else { return }
        LoomLayerTransaction.still { layer.bounds = bounds }
        placeInput()
        if !toolTipTags.isEmpty { updateToolTips() }
        flashKnob()
    }

    private func flashKnob() {
        guard let frame = scrolling.knob else {
            knob?.removeFromSuperlayer()
            knob = nil
            return
        }
        let knob = self.knob ?? {
            let l = CALayer()
            l.cornerRadius = 3
            l.loomContinuousCorners = true
            l.backgroundColor = CGColor(gray: 0, alpha: 0.5)
            l.opacity = 0
            mount(l, in: layer)
            self.knob = l
            return l
        }()
        LoomLayerTransaction.begin(animated: false)
        knob.frame = frame
        knob.opacity = 0
        let a = CAKeyframeAnimation("opacity", values: [1, 1, 0], times: [0, 0.64, 1], seconds: 0.7)
        knob.add(a, forKey: "opacity")
        LoomLayerTransaction.commit()
    }

    public var scrolls: Bool { scrolling.overflows }

    func showPlaceholder() {
        let hidden = !query.isEmpty
        if placeholder.isHidden != hidden {
            LoomLayerTransaction.still { placeholder.isHidden = hidden }
        }
    }

    func setFocused(_ focused: Bool) {
        guard focused != isFocused else { return }
        isFocused = focused
        onFocus?(focused)
    }

    var press = LoomTokenPress<TokenLayer>()

    private func hit(_ p: CGPoint) -> LoomTokenHit<TokenLayer>? {
        LoomTokenHit(at: p, in: tokenLayers, frame: \.frame, clear: \.clear.frame)
    }

    public func mouseDown(at p: CGPoint) {
        let onPlaceholder = placeholder.opacity > 0 && !placeholder.isHidden && placeholder.frame.contains(p)
        if press.press(hit(p), enabled: isEnabled, placeholder: onPlaceholder) { focus() }
    }

    public func mouseUp(at p: CGPoint) {
        switch press.release(hit(p), enabled: isEnabled) {
        case let .remove(layer): removeTokens([layer.token.id], animated: true)
        case let .select(layer):
            focus()
            selectedIndex = tokens.firstIndex(of: layer.token)
        case nil: break
        }
    }
}
