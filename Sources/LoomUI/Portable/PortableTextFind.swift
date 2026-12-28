#if LOOM_PORTABLE
import Foundation
import LoomCore

public struct LoomShownText {
    public struct Glyph {
        public let range: NSRange
        public let rect: CGRect
        public let line: Int
        public init(range: NSRange, rect: CGRect, line: Int) { (self.range, self.rect, self.line) = (range, rect, line) }
    }
    public let string: String
    public let glyphs: [Glyph]
    public init(string: String, glyphs: [Glyph]) { (self.string, self.glyphs) = (string, glyphs) }
}

public struct LoomTextHighlight {
    public let element: Element
    public let rects: [CGRect]
    public let color: LoomColor
}

struct LoomRenderedTextEntry: FindEntry {
    var searchPath: [Int]? { nil }
    weak var element: Element?
    let text: NSString?, sourceRange: NSRange, glyphs: LoomFindGlyphGroup
}

struct LoomFindHighlightStore {
    var highlight: (([LoomTextHighlight]) -> Void)?
    var scrolls: [LoomViewScrolling.Watched] = []
    var hasScrolled: Bool { scrolls.contains { $0.element?.scrollOffset != $0.offset } }
    private(set) var hasOldHighlights = false
    mutating func clear() { highlight?([]); highlight = nil; hasOldHighlights = false }
    mutating func invalidate() { scrolls = []; hasOldHighlights = highlight != nil }
}

extension LoomRenderedTextState { var hasScrolled: Bool { highlights.hasScrolled } }

private extension Element {
    func scrollChange(at pageOffset: CGFloat?) -> LoomScrollPath.Change? { pageOffset.flatMap { LoomScrollPath(self)?.change(at: $0) } }
    func shownOpacity(at pageOffset: CGFloat?) -> CGFloat { scrollChange(at: pageOffset)?.opacity ?? style.opacity }
    func shownOrigin(at pageOffset: CGFloat?) -> CGPoint {
        sequence(first: self, next: \.parent).lazy.filter { !$0.kind.isTransparent }.reduce(layoutFrameInRoot.origin) {
            let move = $1.scrollChange(at: pageOffset)?.move ?? .zero
            return CGPoint(x: $0.x + $1.style.offsetX + move.x, y: $0.y + $1.style.offsetY + move.y)
        }
    }
}

extension LoomView {
    typealias FindHighlightTarget = Element
    private struct ShownText {
        let root: Element
        let measurer: TextMeasurer
        let concealed: Set<String>
        var pageOffset: CGFloat?
        let revealed: (Element) -> Bool
        func clip(of source: Element, viewport: Bool) -> CGRect? {
            let place = source.shownOrigin(at: pageOffset), reach = CGFloat(1 << 20)
            let layers = sequence(first: source, next: \.parent).lazy.map { element -> FindClipLayer in
                let style = element.style, change = element.scrollChange(at: pageOffset), isRoot = element === root, cuts = style.clip && !element.kind.isTransparent
                return FindClipLayer(isRoot: isRoot, isPlain: !style.hidden && element.shownOpacity(at: pageOffset) > 0 && !style.movesFindText && change?.scale ?? 1 == 1 && !concealed.contains(style.id),
                                     clips: cuts || element.kind.isScroll || isRoot, scrolls: element.kind.isScroll, cornerRadius: cuts ? style.cornerRadius : 0) {
                    FindClipLayer.Placement(bounds: CGRect(origin: element.shownOrigin(at: pageOffset), size: element.frame.size).offsetBy(dx: -place.x, dy: -place.y))
                }
            }
            return FindClip.rect(CGRect(origin: .zero, size: source.frame.size).insetBy(dx: -reach, dy: -reach), through: layers, viewport: viewport)
        }
    }
    private var shownText: ShownText { ShownText(root: runtime.root, measurer: layoutEngine.measurer, concealed: interactionHidden, pageOffset: pageOffset, revealed: surface.revealsText) }
    func collectLiveText(state: LoomRenderedTextState, budget: inout Int) -> LoomRenderedTextSnapshot {
        surface.wakeForReading()
        return collect(shownText, state: state, budget: &budget, hidden: isHiddenOrHasHiddenAncestor)
    }
    private func collect(_ shown: ShownText, state: LoomRenderedTextState, budget: inout Int, hidden: Bool) -> LoomRenderedTextSnapshot {
        Self.collectRenderedText(shown.root, state: state, budget: &budget, hidden: hidden, initial: (), opacity: { $0.shownOpacity(at: shown.pageOffset) }) { element, _ in
            if element.kind.isScroll { state.highlights.scrolls.append(.init(element: element, offset: element.scrollOffset)) }
        } read: { element, _, budget, omissions in
            let style = element.style
            guard style.secretText.isEmpty else { return nil }
            if element.textLayout == nil { _ = shown.measurer.measureText(element, maxWidth: max(0, element.frame.width - style.padding.horizontal)) }
            let placed = surface.placedText(element, revealed: shown.revealed(element), by: shown.measurer)
            let isPlain = style.counter.isEmpty && style.roll == .null && LoomHostText.id(style.spans) == nil
            let (omitted, clip) = FindTextFacts(isLaidOut: placed != nil || !isPlain, isPlain: isPlain).omission { shown.clip(of: element, viewport: false) }
            if let omitted { omissions.insert(omitted) }
            guard let placed, let clip else { return nil }
            let string = NSString(string: placed.string), source = LoomFindGlyphSource(string, without: []), room = budget
            budget = placed.glyphs.count <= room ? room - placed.glyphs.count : -1
            var group = LoomFindGlyphGroup()
            for glyph in placed.glyphs.prefix(room) {
                let ink = LoomFindGlyphSource.Ink(position: .zero, advance: glyph.rect.width, ascent: glyph.rect.height, descent: 0)
                if let glyph = source.glyph(from: glyph.range.location, to: NSMaxRange(glyph.range), ink: ink, origin: CGPoint(x: glyph.rect.minX, y: glyph.rect.maxY), line: glyph.line)?.moved(by: .zero, visibleIn: clip) {
                    group.append(glyph)
                }
            }
            return (string, group, { LoomRenderedTextEntry(element: element, text: string, sourceRange: $0, glyphs: $1) })
        }
    }
    func showSearchRow(_ list: Element, _ index: Int) -> Bool {
        guard let page = runtime.pageSession, let owner = sequence(first: list, next: { $0.parent }).first(where: { $0.kind == .scroll }) else { return false }
        let settings: [Value] = [.double(bounds.width), .double(bounds.height), .double(LoomHostClock.now), .double(layoutEngine.interfaceScale), .double(layoutEngine.scale), .int(layoutEngine.rightToLeft ? 2 : 0), .null, .int(0)]
        let standalone = !runtime.rustOnly && layoutEngine.hostedSession == nil
        if standalone, !page.render(settings, []) { return false }
        guard var reply = page.handle?.observe([.string("findRowTarget"), .int(Int(list.node)), .int(index)]), let at = reply.count(), let y = reply.double() else { return false }
        if standalone, !page.render(settings, [.list([.int(at), .double(y - owner.scrollOffset.y)])]) { return false }
        scroll(owner, toOffset: y, animated: false)
        updateNow()
        return true
    }
    func revealSearchMatch(_ match: LoomRenderedTextMatch) -> Bool {
        var known: [ObjectIdentifier: [Value]] = [:]
        guard let entry = findEntry(match), let element = entry.element, let path = runtime.pagePath(to: element, &known) else { return false }
        let frames: [Value] = entry.rects(of: match).map { .list([.double($0.minX), .double($0.minY), .double($0.width), .double($0.height)]) }
        guard var answer = presentedPage?.observe([.string("findReveal"), .list(path), .null, .double(findRevealScale), .list(frames), .bool(true)]) else { return false }
        var scrolls = sequence(first: element, next: { $0.parent }).filter(\.kind.isScroll).makeIterator()
        while !answer.isAtEnd {
            guard answer.count() != nil, let across = answer.byte(), let target = answer.double(), let owner = scrolls.next(), owner.kind == (across == 0 ? .scroll : .hscroll) else { return false }
            if across == 0 { scroll(owner, toOffset: target, animated: false) } else { scroll(owner, byX: target) }
        }
        updateIfPending()
        return true
    }
    func revealsText(of element: Element) -> Bool { element.kind == .text && surface.revealsText(of: element) }
    func readProjectedRow(_ root: Element, like live: Element?, measurer: TextMeasurer, budget: inout Int) -> (LoomRenderedTextSnapshot, LoomRenderedTextState) {
        var revealed: Set<ObjectIdentifier> = []
        live.map {
            Self.walkMatchingElements(live: $0, projected: root) { live, projected in
                if revealsText(of: live), live.textRuns == projected.textRuns { revealed.insert(ObjectIdentifier(projected)) }
            }
        }
        let state = LoomRenderedTextState()
        return (collect(ShownText(root: root, measurer: measurer, concealed: [], revealed: { revealed.contains(ObjectIdentifier($0)) }), state: state, budget: &budget, hidden: false), state)
    }
    var findRevealScale: CGFloat { layoutEngine.scale }
    func didRevealFindMatch() { updateIfPending() }
    func findHighlightTarget(for entry: LoomRenderedTextEntry) -> Element? { entry.element }
    func findHighlightRects(for entry: LoomRenderedTextEntry, target: Element) -> ((LoomRenderedTextMatch) -> [CGRect])? { { entry.rects(of: $0) } }
    func validateFindEntry(_ entry: LoomRenderedTextEntry, element: Element) -> Bool { shownText.clip(of: element, viewport: false) != nil }
    func invalidateRenderedText() { dropRenderedText() }

    func findViewportTransform(for entry: LoomRenderedTextEntry) -> (clip: CGRect, toView: (CGRect) -> CGRect)? {
        guard let element = entry.element, let clip = shownText.clip(of: element, viewport: true) else { return nil }
        let place = element.shownOrigin(at: pageOffset)
        return (clip, { $0.offsetBy(dx: place.x, dy: place.y) })
    }

    func findScrollConverter(for entry: LoomRenderedTextEntry, in scroll: Element) -> ((CGRect) -> CGRect)? {
        guard let element = entry.element else { return nil }
        return { [weak self] in let offset = self?.pageOffset, place = element.shownOrigin(at: offset), content = scroll.shownOrigin(at: offset); return $0.offsetBy(dx: place.x - content.x + scroll.scrollOffset.x, dy: place.y - content.y + scroll.scrollOffset.y) }
    }

    func installFindHighlights(_ highlights: FindHighlights<Element>, color: LoomColor, selectedColor: LoomColor, in state: LoomRenderedTextState) {
        let shown = highlights.marks.flatMap { element, normal, active in
            [(normal, color), (active, selectedColor)].filter { !$0.0.isEmpty }.map { LoomTextHighlight(element: element, rects: $0, color: $1) }
        }
        guard !shown.isEmpty else { return }
        state.highlights.highlight = { [weak surface] in surface?.highlight($0) }
        surface.highlight(shown)
    }
}
#endif
