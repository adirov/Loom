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
            if case let .spans(parsed) = s.spans { return parsed }
            return s.spans.isNull ? LoomParsedSpans(plain: s.rawText) : LoomParsedSpans(LoomSpans.parse(s.spans))
        }
        if s.spans.isNull && s.markdown == LoomRichMarkdown.mode { return LoomParsedSpans(LoomRichMarkdown.parse(s.rawText)) }
        let spans = s.spans.isNull ? Value.spans(LoomParsedSpans(plain: s.rawText)) : s.spans
        return LoomParsedSpans(LoomSpans.parse(spans, markdown: s.markdown, boldInk: s.markdownInk, linkWeight: s.markdownLink))
    }
}

package protocol LoomRustMeasurer: TextMeasurer {
    func pageMeasurement(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]?
}

package protocol LoomHostLinkMeasurer: TextMeasurer {
    func hostedLetters(_ element: Element, _ bytes: [Int]) -> [Value]
    func hostedParts(_ element: Element, in area: CGRect, actions: Bool) -> [Value]
}

package extension TextMeasurer {
    func pageMeasurement(_ kind: UInt32, _ request: LoomRustReader) -> [UInt8]? {
        if let host = self as? LoomRustMeasurer { return host.pageMeasurement(kind == 22 ? 0 : kind, request) }
        var request = request
        let area = kind == 20 || kind == 25 || kind == 26 ? request.rect() : nil
        let ranges = kind == 25 ? request.counts() : nil
        let width = kind == 1 || area != nil ? 0 : request.double()
        guard let width, (kind != 0 && kind != 22) || request.integer(8) != nil else { return nil }
        let height = kind == 5 ? request.double() : nil
        if kind == 5, height == nil || request.integer(8) == nil { return nil }
        guard let rows = request.rows(), let leaf = Element.detached(rows, vectors: [], contentOnly: kind != 6) else { return nil }
        let item = leaf.element, limit = width.isFinite ? CGFloat(width) : .greatestFiniteMagnitude
        defer { withExtendedLifetime(leaf.ancestors) {} }
        if let area { item.frame = area }
        switch kind {
        case 0, 22:
            var out = LoomRustPacket.size(measureText(item, maxWidth: limit))
            if kind == 0 { out[5] = 3; out.append(textBrokeLines(item).map { $0 ? 2 : 1 } ?? 0) }
            return out
        case 1: return LoomRustPacket.size(imageSize(item))
        case 5: return mediaSize(item, offered: CGSize(width: width, height: height ?? 0)).map(LoomRustPacket.size)
        case 6: return measureControl(item, maxWidth: limit).map(LoomRustPacket.size)
        case 10:
            if item.kind != .textField { _ = measureText(item, maxWidth: .greatestFiniteMagnitude) }
            let baseline = item.kind == .textField ? fieldBaseline(item, height: limit) : firstBaseline(item)
            return baseline.map { LoomRustPacket.size(CGSize(width: 0, height: $0)) }
        case 25:
            guard area != nil, let ranges, ranges.count.isMultiple(of: 2), let host = self as? LoomHostLinkMeasurer else { return nil }
            return LoomRustPacket(.list(host.hostedLetters(item, ranges))).bytes
        case 20, 26:
            guard let area, let host = self as? LoomHostLinkMeasurer else { return nil }
            let parts = host.hostedParts(item, in: area, actions: kind == 26)
            return parts.isEmpty ? nil : LoomRustPacket(.list(parts)).bytes
        default: return nil
        }
    }
}
