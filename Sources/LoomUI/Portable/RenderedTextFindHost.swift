import CLoomBridge
import Foundation
import LoomCore

final class LoomRenderedTextState {
    var registry = FindRegistry<LoomRenderedTextEntry>(), highlights = LoomFindHighlightStore()
    var generation: UUID { registry.generation }
    var entries: [LoomRenderedTextEntry] { registry.entries }
    var hasOldHighlights: Bool { highlights.hasOldHighlights }
    func clearHighlights() { highlights.clear() }
    func invalidate() { registry.invalidate(); highlights.invalidate() }
}

extension LoomView {
    public func renderedTextSnapshot(maximumGlyphs: Int = 262_144) -> LoomRenderedTextSnapshot {
        precondition(Thread.isMainThread)
        let state = renderedTextState ?? LoomRenderedTextState()
        renderedTextState = state
        state.invalidate()
        state.clearHighlights()
        var budget = loomRustControls ? loom_find_budget(maximumGlyphs) : min(max(0, maximumGlyphs), 1_048_576)
        guard !hasPendingUpdate else { return LoomRenderedTextSnapshot(generation: state.generation, segments: [], omissions: [.pendingUpdate]) }
        return collectLiveText(state: state, budget: &budget)
    }

    public func isCurrent(_ snapshot: LoomRenderedTextSnapshot) -> Bool {
        precondition(Thread.isMainThread)
        return loomRustControls ? loom_find_current(hasPendingUpdate, renderedTextState?.generation == snapshot.generation) : !hasPendingUpdate && renderedTextState?.generation == snapshot.generation
    }

    public func clearFindHighlights() {
        precondition(Thread.isMainThread)
        renderedTextState?.clearHighlights()
    }

    public func renderedRowsDidChange() { invalidateRenderedText() }

    public func spoilersDidChange() {
        textVisibilityGeneration &+= 1
        invalidateRenderedText()
    }

    public func rects(for match: LoomRenderedTextMatch) -> [CGRect] {
        precondition(Thread.isMainThread)
        guard let entry = findEntry(match), let viewport = findViewportTransform(for: entry) else { return [] }
        return entry.rects(of: match, in: viewport.clip).compactMap { viewport.toView($0).cut(to: bounds) }
    }

    @discardableResult
    public func reveal(_ match: LoomRenderedTextMatch) -> Bool {
        precondition(Thread.isMainThread)
        guard let entry = findEntry(match) else { return false }
        let shown = reveal(entry.rects(of: match), of: entry.element, scale: findRevealScale) { findScrollConverter(for: entry, in: $0) }
        didRevealFindMatch()
        return shown
    }

    @discardableResult
    public func setFindHighlights(_ matches: [LoomRenderedTextMatch], selected: LoomRenderedTextMatch? = nil, color: LoomColor, selectedColor: LoomColor) -> Bool {
        precondition(Thread.isMainThread)
        guard let state = renderedTextState else { return matches.isEmpty && selected == nil }
        state.clearHighlights()
        guard state.registry.accepts(matches, selected: selected) else { return false }
        var highlights = FindHighlights<FindHighlightTarget>()
        for run in FindHighlights<FindHighlightTarget>.runs(matches) {
            guard let first = run.first, let entry = findEntry(first), let target = findHighlightTarget(for: entry) else { return false }
            guard let rectsForMatch = findHighlightRects(for: entry, target: target) else { continue }
            for match in run {
                let rects = rectsForMatch(match)
                if !rects.isEmpty { highlights.add(rects, to: target, selected: match == selected) }
            }
        }
        installFindHighlights(highlights, color: color, selectedColor: selectedColor, in: state)
        return true
    }

    func findEntry(_ match: LoomRenderedTextMatch) -> LoomRenderedTextEntry? {
        guard !hasPendingUpdate, !isHiddenOrHasHiddenAncestor, let entry = renderedTextState?.registry.entry(for: match),
              let element = entry.element, validateFindEntry(entry, element: element) else { return nil }
        return entry
    }

    func projectionTheme(images: ((String) -> LoomPixelImage?)?) -> LoomTheme {
        var projection = theme
        (projection.images, projection.prefetchImages, projection.wallpaperProvider, projection.hostTextContentFilter) = (images, nil, nil, nil)
        return projection
    }

    static func collectRenderedText<Context>(
        _ root: Element, state: LoomRenderedTextState, budget: inout Int, hidden: Bool, initial: Context, opacity: (Element) -> CGFloat = { $0.style.opacity }, step: (Element, Context) -> Context,
        read: (Element, Context, inout Int, inout Set<LoomRenderedTextSnapshot.Omission>) -> (string: NSString, glyphs: LoomFindGlyphGroup, makeEntry: (NSRange, LoomFindGlyphGroup) -> LoomRenderedTextEntry)?
    ) -> LoomRenderedTextSnapshot {
        var segments: [LoomRenderedTextSegment] = [], omissions: Set<LoomRenderedTextSnapshot.Omission> = []
        func visit(_ element: Element, _ context: Context) {
            let policy = loomRustControls ? loom_find_visit(budget, element.style.hidden, opacity(element), element.isLazy, element.children.count, element.rowCount, element.kind == .text) : nil
            guard policy?.visit ?? (budget >= 0 && !element.style.hidden && opacity(element) > 0) else { return }
            if policy?.missing ?? (element.isLazy && element.children.count < element.rowCount) { omissions.insert(.unrealizedContent) }
            let next = step(element, context)
            if policy?.read ?? (element.kind == .text), let found = read(element, next, &budget, &omissions) {
                segments += state.registry.add(found.glyphs, of: found.string, entry: found.makeEntry)
            }
            for child in element.children where element.hostsChosenAlternative(child) { visit(child, next) }
        }
        if !hidden { visit(root, initial) }
        if budget < 0 { omissions.insert(.limitExceeded) }
        return LoomRenderedTextSnapshot(generation: state.generation, segments: segments, omissions: omissions)
    }

    static func walkMatchingElements(live: Element, projected: Element, _ body: (Element, Element) -> Void) {
        body(live, projected)
        guard live.children.count == projected.children.count else { return }
        for (source, target) in zip(live.children, projected.children) where source.node == target.node {
            walkMatchingElements(live: source, projected: target, body)
        }
    }

    func dropRenderedText() {
        guard let state = renderedTextState else { return }
        state.invalidate()
        guard onRenderedTextInvalidated != nil else { return state.clearHighlights() }
        guard state.registry.startNotifying(true) else { return }
        DispatchQueue.main.async { [weak self, weak state] in
            guard let self, let state, self.renderedTextState === state else { return }
            state.registry.notified()
            self.onRenderedTextInvalidated?()
            if state.hasOldHighlights { state.clearHighlights() }
        }
    }

    func reveal(_ rects: [CGRect], of element: Element?, scale: CGFloat, into content: (Element) -> ((CGRect) -> CGRect)?) -> Bool {
        guard var reveal = FindReveal(rects) else { return false }
        let scrolls = element?.parent.map { sequence(first: $0, next: \.parent).filter(\.kind.isScroll) } ?? []
        for scroll in scrolls {
            guard let convert = content(scroll) else { return false }
            if scroll.kind == .scroll {
                let geometry = LoomRevealGeometry(viewport: scroll.frame.height, insetTop: scroll.contentInsetTop, insetBottom: scroll.contentInsetBottom, contentHeight: scroll.contentSize.height, scale: scale)
                if let y = reveal.offset(in: geometry, convert: convert) { self.scroll(scroll, toOffset: y, animated: false) }
            } else {
                self.scroll(scroll, byX: reveal.distance(from: scroll.scrollOffset.x, viewport: scroll.frame.width, content: scroll.contentSize.width, convert: convert))
            }
        }
        return true
    }
}
