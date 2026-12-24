#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public final class LoomAttributedText: LoomHostView {
    private let registry: LoomHostText
    private let loom: LoomView
    private let alignment: TextSystem.AttributedTextAlignment
    private var source: (text: LoomCoreTextBackend.Label, width: CGFloat, lineLimit: Int)?
    private var linkValues: [Any] = []
    public var displayedText: String? { source?.text.string }
    public var onLink: ((Any) -> Void)? { didSet { showRole() } }

    required public convenience init(frame: CGRect) { self.init(frame: frame, alignment: .natural, usesNativeFontSmoothing: false) }

    public init(frame: CGRect, alignment: TextSystem.AttributedTextAlignment, usesNativeFontSmoothing: Bool) {
        self.alignment = alignment
        registry = LoomHostText(limit: 1, keepsTextForRegistration: true)
        loom = LoomView(document: LoomAttributedTextDocument.document, frame: .zero, trust: .app, rendersInitially: false, hostTextRegistry: registry)
        super.init(frame: frame)
        masksToBounds = false
        loom.acceptsFocus = false
        loom.backgroundToken = "clear"
        addSubview(loom)
        loom.onEmit = { [weak self] name, arguments in
            guard let self, let index = LoomAttributedTextDocument.link(event: name, arguments: arguments, count: linkValues.count) else { return }
            onLink?(linkValues[index])
        }
    }

    public func update(_ text: LoomCoreTextBackend.Label, width: CGFloat, lineLimit: Int) {
        if let source, source.text == text, source.width == width, source.lineLimit == lineLimit { return }
        source = (text, width, lineLimit)
        let linked = text.extractingLinks()
        linkValues = linked.values
        let layout = linked.label.layout(width: max(width, .leastNonzeroMagnitude), lineLimit: lineLimit, alignment: alignment)
        let content: Value
        if let layout {
            content = LoomHostText.spans(id: "text", generation: registry.register("text", layout.withLinks(linked.links, paletteIdentity: loom.theme.identity)), text: text.string)
        } else {
            registry.unregister("text")
            content = .list([])
        }
        frame.size = layout?.size ?? .zero
        loom.frame = layout == nil ? .zero : LoomAttributedTextDocument.frame(in: bounds)
        loom.runtime.set(LoomAttributedTextDocument.Slot.content, content)
        showRole()
        loom.updateNow()
    }

    public func resize(_ width: CGFloat) { source.map { update($0.text, width: width, lineLimit: $0.lineLimit) } }

    private func showRole() {
        loom.runtime.set(LoomAttributedTextDocument.Slot.role, LoomAttributedTextDocument.role(hasLinks: LoomAttributedTextDocument.hasLinks(isHandled: onLink != nil, count: linkValues.count)))
    }
}
#endif
