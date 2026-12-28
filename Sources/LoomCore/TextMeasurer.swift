import LoomGeometry

public protocol TextMeasurer: AnyObject {
    func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize
    func textBrokeLines(_ element: Element) -> Bool?
    func forgetShapes() -> Bool
    func isOutdated(_ element: Element) -> Bool
    func imageSize(_ element: Element) -> CGSize
    func imagePlaced(_ element: Element)
    func measureControl(_ element: Element, maxWidth: CGFloat) -> CGSize?
    func mediaSize(_ element: Element, offered: CGSize) -> CGSize?
    func firstBaseline(_ element: Element) -> CGFloat?
    func fieldBaseline(_ element: Element, height: CGFloat) -> CGFloat?
}

public extension TextMeasurer {
    func textBrokeLines(_ element: Element) -> Bool? { nil }
    func forgetShapes() -> Bool { false }
    func isOutdated(_ element: Element) -> Bool { true }
    func imagePlaced(_ element: Element) {}
    func measureControl(_ element: Element, maxWidth: CGFloat) -> CGSize? { nil }
    func mediaSize(_ element: Element, offered: CGSize) -> CGSize? { measureControl(element, maxWidth: offered.width) }
    func firstBaseline(_ element: Element) -> CGFloat? { nil }
    func fieldBaseline(_ element: Element, height: CGFloat) -> CGFloat? { nil }
}

public extension Element {
    var textRuns: LoomParsedSpans {
        let s = style
        if s.markdown.isEmpty {
            switch s.spans {
            case .null: return LoomParsedSpans(plain: s.rawText)
            case let .spans(parsed): return parsed
            default: return LoomParsedSpans(LoomSpans.parse(s.spans))
            }
        }
        if s.spans.isNull && s.markdown == LoomRichMarkdown.mode {
            return LoomParsedSpans(LoomRichMarkdown.parse(s.rawText))
        }
        let spans = s.spans.isNull ? Value.spans(LoomParsedSpans(plain: s.rawText)) : s.spans
        return LoomParsedSpans(LoomSpans.parse(spans, markdown: s.markdown, boldInk: s.markdownInk,
                                               linkWeight: s.markdownLink))
    }
}
