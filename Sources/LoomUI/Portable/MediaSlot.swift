import Foundation
import LoomCore

public protocol LoomMediaSlot: AnyObject {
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
    var isMedia: Bool { get }
    var isSelectable: Bool { get }
    var hasHeightLimit: Bool { get }
    var animatesOpacity: Bool { get }
    func ancestorValue<Result>(_ resolve: (String) -> Result?) -> Result?
}

extension Element: LoomMediaSlot {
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
