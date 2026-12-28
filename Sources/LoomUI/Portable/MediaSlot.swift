import Foundation
import LoomCore

public protocol LoomMediaSlot: AnyObject {
    func release(from view: LoomView)
    var frame: CGRect { get }
    func rect(in view: LoomView) -> CGRect
    var image: String { get }
    var value: Double { get }
    var tint: ColorRef? { get }
    var foreground: ColorRef? { get }
    var opacity: CGFloat { get }
    var corners: Value { get }
    var cornerRadius: CGFloat { get }
    var accessibilityLabel: String { get }
    var embedState: Value { get }
    var playback: Value { get }
    var background: ColorRef? { get }
    var slotId: String { get }
    func bottom(in scroll: any LoomScrollMetrics) -> CGFloat?
    var containerId: String? { get }
    var mountedSize: CGSize? { get }
    var scrollViewport: (y: CGFloat, height: CGFloat)? { get }
    func hostedLayer(using factory: LoomHostedLayerFactory) -> LoomHostedLayer?
    var isMedia: Bool { get }
    var isSelectable: Bool { get }
    var hasHeightLimit: Bool { get }
    var animatesOpacity: Bool { get }
    func ancestorValue<Result>(_ resolve: (String) -> Result?) -> Result?
}

extension Element: LoomMediaSlot {
    public func release(from view: LoomView) { _ = view.releaseNative(for: self) }
    public func rect(in view: LoomView) -> CGRect { view.rect(of: self) }
    public var image: String { style.image }
    public var value: Double { style.value }
    public var tint: ColorRef? { style.tint }
    public var foreground: ColorRef? { style.foreground }
    public var opacity: CGFloat { style.opacity }
    public var corners: Value { style.corners }
    public var cornerRadius: CGFloat { style.cornerRadius }
    public var accessibilityLabel: String { style.accessibilityLabel }
    public var embedState: Value { style.embedState }
    public var playback: Value { style.playback }
    public var background: ColorRef? { style.background }
    public var slotId: String { style.id }
    public func bottom(in scroll: any LoomScrollMetrics) -> CGFloat? {
        var y = frame.maxY, node = layoutParent
        while let current = node, current !== scroll {
            y += current.frame.minY
            node = current.layoutParent
        }
        return node === scroll ? y : nil
    }
    public var containerId: String? { layoutParent?.style.id }
    public var mountedSize: CGSize? { appKitLayer?.bounds.size }
    public func hostedLayer(using factory: LoomHostedLayerFactory) -> LoomHostedLayer? { factory(self) }
    public var scrollViewport: (y: CGFloat, height: CGFloat)? {
        var y: CGFloat = 0, node: Element? = self
        while let current = node {
            if current.kind.isScroll { return (y - current.scrollOffset.y, current.frame.height) }
            y += current.frame.minY
            node = current.layoutParent
        }
        return nil
    }
    public var isMedia: Bool { kind == .media }
    public var isSelectable: Bool { style.selectable }
    public var hasHeightLimit: Bool { style.maxHeight != nil }
    public var animatesOpacity: Bool { (style.keyframes?.values["opacity"]?.count ?? 0) > 1 }
    public func ancestorValue<Result>(_ resolve: (String) -> Result?) -> Result? {
        var next = parent
        while let current = next {
            if let result = resolve(current.style.id) { return result }
            next = current.parent
        }
        return nil
    }
}

public protocol LoomSlotLayer: LoomLayerProvider {
    func updateSlot(_ slot: any LoomMediaSlot, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme)
}

public extension LoomSlotLayer {
    func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {
        updateSlot(element, size: size, scale: scale, space: space, theme: theme)
    }
}

public protocol LoomSlotControl: LoomHostProvider {
    func updateSlot(_ slot: any LoomMediaSlot, theme: LoomTheme, animated: Bool)
}

public extension LoomSlotControl {
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        updateSlot(element, theme: theme, animated: animated)
    }
}

open class LoomSlotArtwork: LoomHostedArtwork {
    public final override func arrange(_ element: Element, size: CGSize, scale: CGFloat, theme: LoomTheme) {
        arrangeSlot(element, size: size, scale: scale, theme: theme)
    }
    open func arrangeSlot(_ slot: any LoomMediaSlot, size: CGSize, scale: CGFloat, theme: LoomTheme) {}
}

open class LoomSlotView: LoomHostedControl {
    public final override func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        updateSlot(element, theme: theme, animated: animated)
    }
    open func updateSlot(_ slot: any LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

public protocol LoomFixedLayer: LoomLayerProvider {}
public extension LoomFixedLayer {
    func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {}
}

public protocol LoomFixedControl: LoomHostProvider {}
public extension LoomFixedControl {
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

public protocol LoomMountedControl: LoomNativeSlot, LoomHostProvider {
    func resizeSlot(to size: CGSize)
}

public extension LoomMountedControl {
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        applySlot(element)
        resizeSlot(to: element.frame.size)
    }
}

public protocol LoomInputAttributes {
    var minValue: Double { get }
    var maxValue: Double { get }
    var value: Double { get }
    var tint: ColorRef? { get }
    var accessibilityLabel: String { get }
    var accessibilityValue: Value { get }
    var id: String { get }
    var text: String { get }
    var prefix: String { get }
    var suffix: String { get }
    var placeholder: String { get }
    var placeholderLines: Int { get }
    var lineLimit: Int { get }
    var limit: Int { get }
    var allow: String { get }
    var secure: Bool { get }
    var secretField: String { get }
    var disabled: Bool { get }
    var rich: Value { get }
    var font: FontSpec { get }
    var fontSet: Bool { get }
    var textAlign: Align { get }
    var background: ColorRef? { get }
    var foreground: ColorRef? { get }
    var caretColor: ColorRef? { get }
    var opacity: CGFloat { get }
    var minHeight: CGFloat? { get }
    var maxHeight: CGFloat? { get }
}
extension ElementStyle: LoomInputAttributes {}

public protocol LoomInputSlot: AnyObject {
    var input: any LoomInputAttributes { get }
    var effectiveFont: FontSpec { get }
    var isTextField: Bool { get }
    var effectiveForeground: ColorRef? { get }
}
extension Element: LoomInputSlot {
    public var input: any LoomInputAttributes { style }
    public var isTextField: Bool { kind == .textField }
}

public protocol LoomInputProvider: LoomHostProvider, LoomInputReceiver {}
public protocol LoomInputReceiver: LoomNativeControl {
    func updateInput(_ slot: any LoomInputSlot, theme: LoomTheme, animated: Bool)
}
public extension LoomInputReceiver {
    func update(_ element: Element, theme: LoomTheme, animated: Bool) { updateInput(element, theme: theme, animated: animated) }
}
