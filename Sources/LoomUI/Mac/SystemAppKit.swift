import AppKit
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

public extension NSColor {
    static var loomSeparator: NSColor {
        if #available(macOS 10.14, *) { return separatorColor }
        return gridColor
    }

    static var loomIndigo: NSColor {
        if #available(macOS 10.15, *) { return systemIndigo }
        return NSColor(srgbRed: 88 / 255, green: 86 / 255, blue: 214 / 255, alpha: 1)
    }

    static var loomAccent: NSColor {
        if #available(macOS 10.14, *) { return controlAccentColor }
        return selectedControlColor
    }
}

extension NSColor {
    public var loomSRGBHex: String {
        loomSRGBHex(uppercase: true)
    }

    public func loomHex(in colorSpace: NSColorSpace, uppercase: Bool = true) -> String? {
        guard colorSpace.colorSpaceModel == .rgb, let converted = usingColorSpace(colorSpace) else { return nil }
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        converted.getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return loomFormatRGBAHex(red: red, green: green, blue: blue, alpha: alpha, uppercase: uppercase)
    }

    public func loomSRGBHex(uppercase: Bool = true, fallback: String = "#00000000") -> String {
        loomHex(in: .sRGB, uppercase: uppercase) ?? fallback
    }

    public func loomDeviceRGBHex(uppercase: Bool = true, fallback: String = "#00000000") -> String {
        loomHex(in: .deviceRGB, uppercase: uppercase) ?? fallback
    }
}

public extension NSScreen {
    var loomMaximumFramesPerSecond: Int {
        LoomFrameClock.benchRate ?? frameRate
    }
}

public extension WindowColorSpace {
    static func apply(to window: NSWindow) {
        if usesSRGB { window.colorSpace = .sRGB }
    }
}

public extension NSTextField {
    func setCursorToEnd() {
        let end = NSRange(location: stringValue.utf16.count, length: 0)
        textView?.setSelectedRange(end)
    }

    var textView: NSTextView? {
        let textView = window?.fieldEditor(true, for: self) as? NSTextView
        textView?.backgroundColor = .clear
        textView?.drawsBackground = true
        return textView
    }
}

extension LoomHapticKind {
    var feedbackPattern: NSHapticFeedbackManager.FeedbackPattern {
        switch self {
        case .generic: return .generic
        case .alignment: return .alignment
        case .levelChange: return .levelChange
        }
    }
}

extension LoomHapticTiming {
    var performanceTime: NSHapticFeedbackManager.PerformanceTime {
        switch self {
        case .now: return .now
        case .drawCompleted: return .drawCompleted
        }
    }
}

public final class LoomSystemHapticPerformer: LoomHapticPerformer {
    public func perform(_ kind: LoomHapticKind, timing: LoomHapticTiming) {
        NSHapticFeedbackManager.defaultPerformer.perform(kind.feedbackPattern, performanceTime: timing.performanceTime)
    }
}

public extension NSView {
    func snapshotBitmap(in region: CGRect) -> NSBitmapImageRep? {
        guard let rep = bitmapImageRepForCachingDisplay(in: region) else { return nil }
        cacheDisplay(in: region, to: rep)
        return rep
    }

    func snapshotPicture(in region: CGRect) -> CGImage? { snapshotBitmap(in: region)?.cgImage }

    func snapshot(in region: CGRect) -> NSImage? {
        guard let rep = snapshotBitmap(in: region) else { return nil }
        let image = NSImage(size: region.size)
        image.addRepresentation(rep)
        return image
    }

    private func displayLayersForSnapshot() {
        layer?.setNeedsDisplay()
        layer?.displayIfNeeded()
        subviews.forEach { $0.displayLayersForSnapshot() }
    }

    var backingScaleFactor: CGFloat {
        window == nil ? System.backingScale : convertToBacking(CGSize(width: 1, height: 1)).width
    }

    var background: CGColor {
        get {
            if let view = self as? LoomBackgroundColorView {
                return view.backgroundColor
            }
            return layer?.backgroundColor ?? .white
        }
        set {
            if let view = self as? LoomBackgroundColorView {
                view.backgroundColor = newValue
            } else {
                layer?.backgroundColor = newValue
            }
        }
    }
}

extension NSView: GlassMountView {}

public final class AssistantContextAttachmentBox: NSObject {
    weak var provider: (any AssistantContextProviding)?

    init(_ provider: any AssistantContextProviding) {
        self.provider = provider
    }
}

private var assistantContextProviderAssociationKey: UInt8 = 0

public extension NSView {
    var assistantContextProvider: (any AssistantContextProviding)? {
        get {
            (objc_getAssociatedObject(self, &assistantContextProviderAssociationKey) as? AssistantContextAttachmentBox)?.provider
        }
        set {
            objc_setAssociatedObject(
                self,
                &assistantContextProviderAssociationKey,
                newValue.map(AssistantContextAttachmentBox.init),
                .OBJC_ASSOCIATION_RETAIN_NONATOMIC
            )
        }
    }
}

public extension AssistantDropTarget {
    var view: NSView? {
        get { host as? NSView }
        set { host = newValue }
    }

    var window: NSWindow? {
        get { hostWindow as? NSWindow }
        set { hostWindow = newValue }
    }
}

extension NSView: AssistantContextView {
    var contextParent: AssistantContextView? { superview }
    var contextChildren: [AssistantContextView] { subviews }
    var attachedContext: AssistantContextProviding? { assistantContextProvider }
    var controllerContext: AssistantContextProviding? { nextResponder as? AssistantContextProviding }

    var hidesContextText: Bool {
        if self is NSSecureTextField || (self as? NSTextField)?.cell is NSSecureTextFieldCell { return true }
        if let owner = (self as? NSTextView)?.delegate as? NSView, owner !== self, owner.hidesContextText { return true }
        return accessibilitySubrole() == .secureTextField
    }

    var contextText: String? {
        switch self {
        case let label as LoomAttributedText: return label.displayedText
        case let document as LoomView: return AssistantContextPolicy.sharedText(of: document.runtime, trust: document.trust)
        case let field as NSTextField: return field.stringValue
        case let input as NSTextView: return input.string
        default: return nil
        }
    }

    func contextView(atWindowPoint point: CGPoint) -> AssistantContextView? { hitTest((superview ?? self).convert(point, from: nil)) }
    func contextPoint(fromWindow point: CGPoint) -> CGPoint { convert(point, from: nil) }
    func contextBounds(in root: AssistantContextView) -> CGRect { convert(bounds, to: root as? NSView) }
}

extension NSWindow: AssistantContextWindow {
    var contextRoot: AssistantContextView? { contentView }
    var contextOwners: [AnyObject?] { [windowController, contentViewController] }
}

public enum AssistantContextResolver {
    public static var windowProviders: [(NSWindow, NSPoint) -> AssistantDropTarget?] = []

    public static func resolve(in window: NSWindow, atWindowPoint point: NSPoint) -> AssistantDropTarget? {
        if let target = AssistantContextPolicy.target(in: window, at: point) { return target }
        for provider in windowProviders {
            if let target = provider(window, point) { return target }
        }
        return nil
    }
}

public extension LoomScreenReport {
    static func visibleTexts(in root: NSView, skipping: [NSView] = [], limit: Int = 120) -> [String] {
        AssistantContextPolicy.visibleTexts(in: root, skipping: skipping, limit: limit)
    }
}

final class CheckboxLayer: LoomLayer {
    final class Mark: LoomActionlessCALayer, LoomCheckboxMark {
        static var motions = LoomCheckboxMotions<CAAnimation>()
        private static let settlingDuration = LoomBlobLayers.settlingDuration(mass: LoomCheckboxMotionPlan.mass, stiffness: LoomCheckboxMotionPlan.stiffness, damping: LoomCheckboxMotionPlan.damping)

        static func fade(from: Float, to: Float) -> CAAnimation {
            let fade = CABasicAnimation(LoomCheckboxTrack.opacity.rawValue, from: from, to: to, seconds: LoomCheckboxMotionPlan.fadeDuration, curve: .init(name: .easeOut))
            return fade
        }

        static func bounce(from: LoomTransform3D, to: LoomTransform3D) -> CAAnimation {
            let bounce = CASpringAnimation(LoomCheckboxTrack.transform.rawValue, mass: LoomCheckboxMotionPlan.mass, stiffness: LoomCheckboxMotionPlan.stiffness, damping: LoomCheckboxMotionPlan.damping,
                                           from: NSValue(caTransform3D: CATransform3D(from)), to: NSValue(caTransform3D: CATransform3D(to)), seconds: settlingDuration)
            bounce.speed = LoomCheckboxMotionPlan.springSpeed(settlingDuration: settlingDuration)
            return bounce
        }

        var pose: LoomCheckboxPose {
            get { LoomCheckboxPose(opacity: opacity, transform: LoomTransform3D(transform)) }
            set {
                opacity = newValue.opacity
                transform = CATransform3D(newValue.transform)
            }
        }

        var shownPose: LoomCheckboxPose? { presentation()?.pose }
        var isAnimated: Bool { animationKeys() != nil }
        func plays(_ track: LoomCheckboxTrack) -> Bool { animation(forKey: track.rawValue) != nil }
        func play(_ motion: CAAnimation, on track: LoomCheckboxTrack) { add(motion, forKey: track.rawValue) }
        func stop() { removeAllAnimations() }
    }

    let mark = Mark()
    private var control = LoomCheckboxControl()

    override func commonInit() {
        super.commonInit()
        edgeAntialiasingMask = []
        contentsGravity = .center
        mark.contentsGravity = .center
        mark.pose = control.pose
        addSublayer(mark)
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        func image(_ name: String) -> (CGImage?, CGFloat) {
            e.withStyle { ImageLayer.checkboxImage(name, $0, e.effectiveFont, e.effectiveForeground, size: bounds.size, theme: theme, scale: contentsScale) }
        }
        let (base, baseScale) = image(e.style.image)
        if contentsScale != baseScale { contentsScale = baseScale }
        contents = base
        let (check, checkScale) = image(e.style.checkmark)
        if mark.contentsScale != checkScale { mark.contentsScale = checkScale }
        mark.contents = check
        layoutContent()
        let size = LoomCheckboxControl.markSize(pixels: check.map { ($0.width, $0.height) }, scale: checkScale, frame: bounds.size)
        control.configure(e.style.value != 0, markSize: size, scale: checkScale, mark: mark)
    }

    func setSelected(_ on: Bool, animated: Bool) { control.select(on, animated: animated, mark: mark) }

    func reset() {
        contents = nil
        mark.contents = nil
        control.reset(mark: mark)
    }

    override func layoutContent() {
        let frame = CGRect(origin: .zero, size: bounds.size)
        if mark.bounds != frame { mark.bounds = frame }
        let center = CGPoint(x: frame.midX, y: frame.midY)
        if mark.position != center { mark.position = center }
    }
}

extension LoomView {
    @_spi(LoomTools) public func snapshotPNG(scale: CGFloat, drawsNativeControls: Bool = false) -> Data? {
        snapshotImage(scale: scale, drawsNativeControls: drawsNativeControls).flatMap { NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:]) }
    }

    var snapshotControls: [NSView] {
        natives.values.map(\.view) + fields.values.map { $0 as NSView }
    }

    func snapshotControl(_ view: NSView, scale: CGFloat, flippedSpace: Bool) -> (LoomSnapshotCapture, CGImage)? {
        guard !view.isHiddenOrHasHiddenAncestor, view.isDescendant(of: self),
              let capture = LoomSnapshotCapture(bounds: view.bounds, visible: view.visibleRect.intersection(view.bounds),
                                                scale: scale, alpha: view.alphaValue,
                                                hostFlipped: isFlipped, spaceFlipped: flippedSpace, viewFlipped: view.isFlipped,
                                                convert: { view.convert($0, to: self) }),
              let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: capture.width, pixelsHigh: capture.height,
                                         bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                         colorSpaceName: .calibratedRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return nil }
        rep.size = capture.source.size
        view.cacheDisplay(in: capture.source, to: rep)
        return rep.cgImage.map { (capture, $0) }
    }

    @_spi(LoomTools) public func automationKey(_ name: String) -> Bool {
        guard let chord = LoomKeyChord(name) else { return false }
        guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: NSEvent.ModifierFlags(rawValue: chord.modifiers.rawValue), timestamp: 0,
                                          windowNumber: window?.windowNumber ?? 0, context: nil, characters: chord.characters,
                                          charactersIgnoringModifiers: chord.characters, isARepeat: false, keyCode: chord.keyCode) else { return false }
        keyDown(with: event)
        return true
    }
}

public extension LoomView {
    func interactionView(id: String, capturesSnapshot: Bool) -> NSView? {
        interactionProxy(id: id, capturesSnapshot: capturesSnapshot)
    }

    func hostedGlassView(id: String) -> NSView? {
        guard let e = element(id: id), let l = e.renderObject as? LoomLayer else { return nil }
        return l.surface?.hostedGlass?.glass.view
    }
}

typealias LoomPressedGlass = GlassPressEntry<Element, CALayer, CATransform3D, NSView>

enum LoomNativeTextInk {
    static func value(_ color: LoomColor) -> Any { color.native }
}
