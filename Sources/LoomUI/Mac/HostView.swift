import AppKit
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA
import LoomNavigation

public protocol WindowTextEditor: AnyObject {
    var isEditable: Bool { get }
}

extension NSTextView: WindowTextEditor {}

extension LoomView: WindowTextEditor {
    public var isEditable: Bool { (documentTextInput as? LoomTextEditor)?.isEditable == true }
}

public extension NSWindow {
    var bounds: NSRect { NSRect(origin: .zero, size: frame.size) }
    var hasEditableTextResponder: Bool { (firstResponder as? WindowTextEditor)?.isEditable == true }
    var hasTextResponder: Bool { firstResponder is NSText || firstResponder is NSTextField || hasEditableTextResponder }
}

private func sanitizeViewFrame(_ frame: NSRect) -> NSRect {
    let x = frame.origin.x.isFinite ? frame.origin.x : 0
    let y = frame.origin.y.isFinite ? frame.origin.y : 0
    let w = frame.size.width.isFinite ? max(0, frame.size.width) : 0
    let h = frame.size.height.isFinite ? max(0, frame.size.height) : 0
    return NSMakeRect(x, y, w, h)
}

open class LoomHostView: NSView, LoomAppearanceView, LoomBackgroundColorView, LoomEventTransparentView {
    open override var wantsUpdateLayer: Bool { true }
    open var userInteractionEnabled = true
    open var isEventLess = false
    public var viewDidChangedEffectiveAppearance: (() -> Void)? = nil

    open override func viewDidChangeEffectiveAppearance() {
        viewDidChangedEffectiveAppearance?()
    }

    open var backgroundColor: CGColor = .clear {
        didSet { if oldValue != backgroundColor { layer?.backgroundColor = backgroundColor } }
    }

    open override var isFlipped: Bool { true }

    open override func accessibilityParent() -> Any? {
        LoomView.accessibilityTreeEnabled() ? super.accessibilityParent() : nil
    }

    open override func isAccessibilityElement() -> Bool { false }

    open override func accessibilityChildren() -> [Any]? {
        if LoomView.accessibilityTreeEnabled(), window?.contentView === self, let views = LoomDocumentModal.accessibilityChildren(of: self) {
            return NSAccessibility.unignoredChildren(from: views)
        }
        return super.accessibilityChildren().map { LoomView.readingOrder($0, nil) }
    }

    public init() {
        super.init(frame: NSZeroRect)
        initialize()
    }

    override required public init(frame frameRect: NSRect) {
        super.init(frame: sanitizeViewFrame(frameRect))
        assert(Thread.isMainThread)
        initialize()
    }

    private func initialize() {
        acceptsTouchEvents = true
        wantsLayer = true
        layer?.masksToBounds = true
        autoresizesSubviews = false
        layer?.disableActions()
        layer?.backgroundColor = backgroundColor
        layer?.isOpaque = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        if #available(macOS 10.15, *) {
            layer?.cornerCurve = .continuous
        }
    }

    open override var wantsDefaultClipping: Bool { false }

    open override func hitTest(_ point: NSPoint) -> NSView? {
        var hit = super.hitTest(point)
        if hit == nil, layer?.masksToBounds == false, layer?.mask == nil, userInteractionEnabled, alphaValue > 0, !isHiddenOrHasHiddenAncestor {
            let local = convert(point, from: superview)
            if !bounds.contains(local) { hit = subviews.reversed().lazy.compactMap { $0.hitTest(local) }.first }
        }
        if isEventLess, hit === self || (hit as? LoomHostView)?.isEventLess == true { return nil }
        return hit
    }

    open func applyAppearance(_ theme: AnyObject) {
        for subview in subviews {
            (subview as? LoomAppearanceView)?.applyAppearance(theme)
        }
    }

    open override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        guard let window = event?.window else { return true }
        return LoomView.windowBridge.acceptsFirstMouse(window)
    }

    open override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(NSMakeSize(max(0, newSize.width), max(0, newSize.height)))
    }

    deinit {
        assert(Thread.isMainThread)
    }

    required public init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    open override func copy() -> Any {
        let copy = LoomHostView(frame: bounds)
        copy.layer?.contents = layer?.contents
        return copy
    }
}

open class FlippableView: LoomHostView {
    public var flip = true
    open override var isFlipped: Bool { flip }
}

public typealias LoomPlatformView = NSView
public typealias LoomPlatformWindow = NSWindow
public typealias LoomPlatformEvent = NSEvent
public typealias LoomPlatformResponder = NSResponder
public typealias LoomPlatformModifiers = NSEvent.ModifierFlags

extension NSView {
    public func adoptLayer(_ wanted: Bool) { wantsLayer = wanted }
    public func clipsContent(_ wanted: Bool) { layer?.masksToBounds = wanted }
    func showOverflow() { layer?.masksToBounds = false }
    var isInMotion: Bool { layer?.animationKeys() != nil }

    func smoothCorners() {
        if #available(macOS 10.15, *) { layer?.cornerCurve = .continuous }
    }

    func clipCorners(to radius: CGFloat) {
        layer?.cornerRadius = radius
        layer?.masksToBounds = radius > 0
    }
}

extension NSWindow {
    var hasOwnSheetOrMenu: Bool { !sheets.isEmpty }
    public var coveredHeight: CGFloat { 0 }
}

enum LoomSwipeInput {
    static var isInverted: Bool { System.isScrollInverted }
}

func loomClassName(_ type: AnyClass) -> String { NSStringFromClass(type) }

enum LoomHostCommit {
    @discardableResult
    static func after(repeats: Bool = false, _ action: @escaping () -> Void) -> CFRunLoopObserver? {
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue, repeats, 2000001) { _, _ in
            autoreleasepool { action() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        return observer
    }
}

public extension LoomView {
    func hideFromAccessibility() {
        hostAccessibilityIsElement = { false }
        hostAccessibilityChildren = { _ in [] }
    }

    static var accessibilityTreeEnabled: () -> Bool = { true }
    static var readingOrder: ([Any], (items: [Any], frame: CGRect)?) -> [Any] = { items, header in (header?.items ?? []) + items }
}

extension LoomView {
    func exposeSubviewsToAccessibility() {
        hostAccessibilityChildren = { [weak self] _ in NSAccessibility.unignoredChildren(from: self?.subviews ?? []) }
    }

    func orderPageAccessibility(of screen: LoomScreenHost) {
        hostAccessibilityChildren = { [weak screen, weak self] _ in
            guard let screen, let content = self else { return nil }
            let bar = screen.navigationBarSurface
            let children = NSAccessibility.unignoredChildren(from: content.subviews.filter { $0 !== bar })
            guard let bar, bar.superview === content else { return children }
            let header = NSAccessibility.unignoredChildren(from: [bar])
            guard !bar.isHidden, let window = bar.window, !header.isEmpty else { return header + children }
            return LoomView.readingOrder(children, (header, window.convertToScreen(bar.convert(bar.bounds, to: nil))))
        }
    }
}
