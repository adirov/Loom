#if LOOM_PORTABLE
import Foundation
import LoomCore

public final class LoomTextKitContainer {
    fileprivate let layout: TextEditorTypesetterLayout

    fileprivate init(_ layout: TextEditorTypesetterLayout) { self.layout = layout }

    public var size: CGSize {
        get { CGSize(width: layout.width, height: .greatestFiniteMagnitude) }
        set { layout.width = min(newValue.width, TextEditorTypesetSettings.unlimited) }
    }

    public var lineFragments: [(frame: CGRect, text: String)] {
        let text = layout.text.string as NSString
        var lines: [(frame: CGRect, text: String)] = [], location = 0
        while location < text.length {
            let line = layout.line(at: location)
            lines.append((line.used, text.substring(with: line.range)))
            location = NSMaxRange(line.range)
        }
        return lines
    }
}

public final class LoomTextKitParagraph {
    public let container: LoomTextKitContainer
    private let paints: Bool

    public init(_ label: LoomCoreTextBackend.Label, width: CGFloat, padding: CGFloat) {
        container = LoomTextKitContainer(TextEditorTypesetterLayout(label, width: width, padding: padding))
        paints = label.paints
    }

    public var size: CGSize { container.layout.containerSize }

    public var boundingRect: CGRect {
        container.layout.frame(of: NSRange(location: 0, length: container.layout.text.length)) ?? .zero
    }

    public func layout(size: CGSize) -> LoomHostTextLayout? {
        container.layout.drawing(in: container.layout.used, scale: 1, size: size)
    }

    public func draw(in context: LoomDrawingContext, at origin: CGPoint) {
        guard container.layout.text.length > 0 else { return }
        (context as? LoomBitmapContext)?.draw(paints ? layout(size: size) : nil, at: origin)
    }
}

extension TextEditorTypesetterLayout {
    convenience init(_ label: LoomCoreTextBackend.Label, width: CGFloat, padding: CGFloat) {
        self.init(width: min(width, TextEditorTypesetSettings.unlimited), padding: padding)
        let text = NSMutableAttributedString(attributedString: label.bridged)
        label.bridged.enumerateAttribute(LoomCoreTextBackend.alignmentKey, in: NSRange(location: 0, length: text.length), options: []) { value, range, _ in
            guard let alignment = (value as? Int).flatMap(LoomLabelAlignment.init) else { return }
            text.addAttribute(.paragraphStyle, value: TextEditorParagraphValue(alignment.paragraph), range: range)
        }
        setText(text)
    }
}

private extension LoomLabelAlignment {
    var paragraph: TextEditorParagraphStyle {
        var style = TextEditorParagraphStyle()
        switch self {
        case .left: style.alignment = .left
        case .right: style.alignment = .right
        case .center: style.alignment = .center
        case .justified: style.isJustified = true
        case .natural: break
        }
        return style
    }
}
#endif
