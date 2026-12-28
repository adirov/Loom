import Foundation
import LoomCore
@_exported import LoomCoreAnimationCA

final class LoomRendererHost {
    weak var view: LoomHost?
    weak var mediaView: LoomHost?
}

extension Renderer: LoomHostedMediaHost {
    var hostView: LoomHost? {
        get { nativeHost.view }
        set { nativeHost.view = newValue }
    }

    var mediaVisibilityView: LoomHost? {
        get { nativeHost.mediaView }
        set { nativeHost.mediaView = newValue }
    }

    var mediaOwnerView: LoomHost? { mediaVisibilityView ?? hostView }
}

public extension LoomView {
    @_spi(LoomTools) static var input: LoomInputHost = LoomAppKitInput()

    static var scrollInverted: () -> Bool = { System.isScrollInverted }
    static var isScrollInverted: Bool { scrollInverted() }

    func layer(of element: Element) -> CALayer? { element.appKitLayer }

    internal static func fieldKeyName(_ selector: Selector, event: LoomInputEvent?) -> String? {
        LoomFieldCommand.keyName(NSStringFromSelector(selector)) ?? event.flatMap { $0.keyCode == 53 ? "escape" : shortcutKeyName($0) }
    }

    func announceLayoutChange(focusingFirst: Bool = false) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            guard focusingFirst else { return self.postLayoutChange() }
            guard self.window?.isVisible == true, let first = self.accessibilityChildren()?.first else { return }
            self.postLayoutChange(focusing: first)
        }
    }
}

public protocol LoomFocusProvider: LoomNativeTextInput, LoomFocusTargetProvider {}

extension LoomRasterSpace {
    static func of(_ window: LoomHostWindow?) -> CGColorSpace {
        guard let window else { return sRGB }
        return canonical(window.displayColorSpace)
    }
}

extension LoomShaderState {
    var displaySpace: CGColorSpace { LoomLayerWindow.displaySpace(of: owner) ?? LoomRasterSpace.sRGB }
}

public extension LoomHost {
    func shake(beep: Bool = true) {
        hostLayer?.shakeSideways()
        if beep { LoomModalMorph.beep() }
    }
}
