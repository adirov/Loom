#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public func performSubviewRemoval(_ view: LoomHost, animated: Bool, duration: Double = 0.2, scale: Bool = false, completed: ((Bool) -> Void)? = nil) {
    guard animated, let host = view.hostView else {
        if animated { completed?(true) }
        return view.removeFromSuperview()
    }
    host.vanish(.named("easeOut", duration), shrinkingTo: scale ? 0.01 : 1) { [weak host] finished in
        completed?(finished)
        host?.removeFromSuperview()
    }
}

#if !(canImport(AppKit) && canImport(CoreText))
extension LoomTypesetter {
    public struct Text {
        private let label: LoomCoreTextBackend.Label

        public init(_ string: String, font: LoomFont? = nil, kern: CGFloat = 0) {
            label = .init(string, font: font ?? .systemFont(ofSize: 12), kern: kern == 0 ? nil : kern)
        }

        public var layoutSize: CGSize { containerSize(width: .greatestFiniteMagnitude) }

        public func containerSize(width: CGFloat) -> CGSize { laid(width).containerSize }

        public func containerLayout(width: CGFloat) -> (size: CGSize, lastLine: NSRange?) {
            let layout = laid(width)
            return (layout.containerSize, label.length > 0 ? layout.line(at: label.length - 1).range : nil)
        }

        private func laid(_ width: CGFloat) -> TextEditorTypesetterLayout { TextEditorTypesetterLayout(label, width: width, padding: 5) }
    }
}

extension NSAttributedString {
    public func doubleClick(at index: Int) -> NSRange {
        guard length > 0 else { return NSRange(location: 0, length: 0) }
        return LoomCoreTextBackend.wordRange(string, at: min(max(index, 0), length - 1))
    }
}
#endif
#endif
