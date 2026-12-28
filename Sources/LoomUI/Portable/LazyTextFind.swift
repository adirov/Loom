import CLoomBridge
import Foundation
import LoomCore

protocol LoomPageRows {
    func heldPosition(_ scroll: Element) -> LoomView.LoomScrollPosition?
    func holdPosition(_ position: LoomView.LoomScrollPosition?, _ scroll: Element?, _ update: Bool, _ once: Bool)
    func revealText(_ entry: LoomRenderedTextEntry, _ rects: [CGRect]) -> Bool
    func searchScope(_ list: Element) -> LoomTextFindScope?
    func searchRow(_ list: Element, _ index: Int, _ budget: Int) -> LoomLazyTextFindRow?
    func showRow(_ list: Element, _ index: Int) -> Bool
}
public struct LoomTextFindLocation: Hashable {
    fileprivate let list: ObjectIdentifier, key: Value, path: [Int], range: NSRange, text: String
}

public struct LoomLazyTextMatch: Hashable { fileprivate let search: UUID, index: Int }

public final class LoomLazyTextSearch {
    public typealias Status = LoomLazyTextFindStatus
    public private(set) var matches: [LoomLazyTextMatch] = []
    public var status: Status { buffer.status }
    public var processedRows: Int { buffer.processedRows }
    public var isCurrent: Bool { precondition(Thread.isMainThread); return validate() }
    public var totalRows: Int { buffer.totalRows }
    private let id = UUID()
    private weak var view: LoomView?, list: Element?, runtime: LoomRuntime?
    private let scope: LoomTextFindScope, themeIdentity: Int, visibilityGeneration: UInt64
    private let viewSize: CGSize, query: String, projection: LoomTextFindProjection
    private var buffer: LoomLazyTextFindBuffer, retainsSelection = true
    fileprivate init(view: LoomView, list: Element, query: String, projection: LoomTextFindProjection, scope: LoomTextFindScope) {
        (self.view, self.list, runtime) = (view, list, view.runtime)
        self.scope = scope
        (themeIdentity, visibilityGeneration, viewSize) = (view.theme.identity, view.textVisibilityGeneration, view.bounds.size)
        (self.query, self.projection) = (query, projection)
        self.buffer = LoomLazyTextFindBuffer(totalRows: scope.rowCount, emptyQuery: query.isEmpty)
        if scope.revision == nil { view.activeTextSearches += 1 } else { retainsSelection = false }
    }
    public func location(of match: LoomLazyTextMatch) -> LoomTextFindLocation? {
        precondition(Thread.isMainThread)
        guard LoomLazyTextFindPlan.matchesSearch(searchID: match.search, requestedID: id), let result = buffer.record(at: match.index), let list else { return nil }
        return LoomTextFindLocation(list: ObjectIdentifier(list), key: result.key, path: result.path, range: NSRange(location: result.location, length: result.length), text: result.text)
    }
    public func match(at location: LoomTextFindLocation) -> LoomLazyTextMatch? {
        precondition(Thread.isMainThread)
        guard validate(), let list, ObjectIdentifier(list) == location.list,
              let index = buffer.matchIndex(key: location.key, path: location.path, location: location.range.location, length: location.range.length, text: location.text) else { return nil }
        return matches[index]
    }
    public func cancel() { precondition(Thread.isMainThread); buffer.cancel(); releaseSelection(); matches.removeAll() }
    public func advance(maximumRows: Int = LoomLazyTextFindPlan.defaultBatchRows) {
        precondition(Thread.isMainThread)
        guard status == .searching, validate(), let view, let list, let runtime else { return }
        let first = processedRows, deadline = LoomHostClock.now + LoomLazyTextFindPlan.rowBudgetSeconds
        let end = loomRustControls ? 0 : buffer.batchEnd(maximumRows: maximumRows)
        let batch = LoomRuntime.TextProjectionBatch(runtime)
        let page = view.rowPage, rows = page == nil ? view.findRows(of: list, scope: scope, projection: projection) : nil
        while loomRustControls || processedRows < end {
            if loomRustControls {
                let next = loom_find_walk(processedRows, totalRows, first, maximumRows, buffer.remainingGlyphs, matches.count, LoomHostClock.now, deadline)
                if next == -1 { break }
                if next == -2 { return }
                if next == -3 { _ = buffer.advanceRow(); buffer.markOmittedAndIncomplete(); return }
            } else if LoomLazyTextFindPlan.shouldStopForDeadline(processed: processedRows, first: first, now: LoomHostClock.now, deadline: deadline) { return }
            let index = buffer.advanceRow()
            guard loomRustControls || buffer.canScanNextRow else { buffer.markOmittedAndIncomplete(); return }
            let kept = rows?.row(at: index, glyphs: buffer.remainingGlyphs, projection: projection)
            let projected = page == nil ? kept ?? readRow(index, of: list, in: runtime, for: view, batch: batch) : page?.searchRow(list, index, buffer.remainingGlyphs)
            guard let row = projected else { buffer.markOmitted(); continue }
            if !row.texts.isComplete { buffer.markOmitted() }
            for match in row.texts.matches(query) {
                guard loomRustControls || buffer.records.count < LoomLazyTextFindBuffer.maximumResults else { buffer.markOmitted(); break }
                guard let path = row.paths[match.segmentID.index] else { buffer.markOmitted(); continue }
                let segment = row.texts.segments[match.segmentID.index], text = (segment.text as NSString).substring(with: match.range)
                guard let matchIndex = buffer.append(key: row.key, row: index, path: path, location: segment.sourceRange.location + match.range.location, length: match.range.length, text: text) else { break }
                matches.append(LoomLazyTextMatch(search: id, index: matchIndex))
            }
            buffer.remainingGlyphs = loomRustControls ? loom_find_balance(buffer.remainingGlyphs, row.glyphs) : buffer.remainingGlyphs - row.glyphs
            if !validate() { return }
            if page != nil { continue }
            let spoiler = kept == nil && list.lazyRows?[index].map(view.hasOpenSpoiler) == true
            if loomRustControls ? loom_find_retain(kept != nil, spoiler) : kept == nil && !spoiler { rows?.keep(row, at: index) }
        }
        buffer.finishBatchIfComplete()
    }
    private func readRow(_ index: Int, of list: Element, in runtime: LoomRuntime, for view: LoomView, batch: LoomRuntime.TextProjectionBatch) -> LoomLazyTextFindRow? {
        let environment = LoomFindProjectionEnvironment(functions: runtime.document.functions, projection: projection, live: runtime.environment)
        guard let projected = runtime.projectLazyRow(list, index: index, environment: environment, maximumElements: LoomLazyTextFindPlan.maxProjectedElements, batch: batch), !environment.unsupported,
              LoomLazyTextFindSupport.supports(projected.runtime.root, hasImage: { projection.image?($0) != nil }, isHostText: { LoomHostText.id($0) != nil }) else { return nil }
        var budget = buffer.remainingGlyphs
        guard let (texts, state) = view.readProjectedRow(projected, like: list.lazyRows?[index], width: scope.width, image: projection.image, budget: &budget) else { return nil }
        return LoomLazyTextFindRow(key: projected.row.key, texts: texts, paths: state.entries.map { $0.element.flatMap { LoomTextFindPath.path(of: $0, within: projected.row) } },
                                   words: environment.words, glyphs: buffer.remainingGlyphs - budget)
    }
    @discardableResult
    public func reveal(_ match: LoomLazyTextMatch) -> LoomRenderedTextMatch? {
        precondition(Thread.isMainThread)
        guard validate(), match.search == id, let result = buffer.record(at: match.index), let view, let list, let runtime else { return nil }
        let resultRange = NSRange(location: result.location, length: result.length)
        if let page = view.rowPage {
            guard page.showRow(list, result.row), let rendered = renderedMatch(match, in: view.renderedTextSnapshot()), view.reveal(rendered) else { return nil }
            return renderedMatch(match, in: view.renderedTextSnapshot())
        }
        guard let index = runtime.lazyIndex(of: result.key, in: list, hint: result.row),
              let row = view.buildRow(index, of: list) else { return nil }
        guard validate(), let top = row.layoutChildren.first,
              let target = LoomTextFindPath.scroll(to: top, of: list, frame: \.layoutFrameInRoot) else { return nil }
        view.scroll(target.scroll, toOffset: target.offset, animated: false)
        view.updateNow()
        guard let element = LoomTextFindPath.element(at: result.path, within: row, build: { _ = view.buildRow($1, of: $0) }), let text = view.laidText(of: element),
              LoomShownTextSelection.holds(resultRange, length: text.length), text.substring(with: resultRange) == result.text else { return nil }
        LoomTextFindPath.center(element, frame: \.layoutFrameInRoot) { strip, distance in
            view.scroll(strip, byX: distance)
            view.updateNow()
        }
        let snapshot = view.renderedTextSnapshot()
        guard let rendered = renderedMatch(match, in: snapshot), view.reveal(rendered) else { return nil }
        return renderedMatch(match, in: view.renderedTextSnapshot())
    }
    public func renderedMatch(_ match: LoomLazyTextMatch, in snapshot: LoomRenderedTextSnapshot) -> LoomRenderedTextMatch? {
        precondition(Thread.isMainThread)
        guard validate(), match.search == id, let result = buffer.record(at: match.index), let view, let list,
              view.isCurrent(snapshot), let state = view.renderedTextState else { return nil }
        let resultRange = NSRange(location: result.location, length: result.length)
        var element: Element?
        if view.rowPage == nil {
            guard let row = list.lazyRows?[result.row], row.key == result.key, let target = LoomTextFindPath.element(at: result.path, within: row) else { return nil }
            element = target
        }
        for (index, entry) in state.entries.enumerated() where element != nil ? entry.element === element : entry.searchPath == result.path {
            let offset = loomRustControls ? loom_find_within(entry.sourceRange.location, entry.sourceRange.length, result.location, result.length, entry.text?.length ?? 0)
                : NSIntersectionRange(entry.sourceRange, resultRange) == resultRange ? result.location - entry.sourceRange.location : -1
            guard offset >= 0, entry.text?.substring(with: resultRange) == result.text else { continue }
            return LoomRenderedTextMatch(segmentID: LoomRenderedTextID(generation: snapshot.generation, index: index), range: NSRange(location: offset, length: result.length))
        }
        return nil
    }
    private func releaseSelection() {
        guard retainsSelection else { return }
        retainsSelection = false
        view?.activeTextSearches -= 1
    }
    deinit {
        guard retainsSelection else { return }
        if Thread.isMainThread { view?.activeTextSearches -= 1 }
        else { DispatchQueue.main.async { [weak view] in view?.activeTextSearches -= 1 } }
    }
    private func validate() -> Bool {
        guard status != .cancelled, status != .invalidated else { return false }
        guard let view, let list, let runtime, view.permitsTextSearch(true),
              loomRustControls ? loom_find_valid(view.runtime === runtime, view.theme.identity, themeIdentity, view.textVisibilityGeneration, visibilityGeneration, view.bounds.width, view.bounds.height, viewSize.width, viewSize.height)
                : (view.runtime === runtime && view.theme.identity == themeIdentity && view.textVisibilityGeneration == visibilityGeneration && view.bounds.size == viewSize),
              (view.rowPage.map { $0.searchScope(list) == scope } ?? (scope.revision == nil && scope.holds(for: list, in: runtime))) else {
            buffer.invalidate(); releaseSelection(); matches.removeAll(); return false
        }
        return true
    }
}

extension LoomView {
    var rowPage: LoomPageRows? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page }
        #endif
        return nil
    }
    fileprivate func permitsTextSearch(_ trusted: Bool) -> Bool {
        loomRustControls ? loom_find_access(trusted, hasPendingUpdate, isHiddenOrHasHiddenAncestor, !interactionHidden.isEmpty)
            : trusted && !hasPendingUpdate && !isHiddenOrHasHiddenAncestor && interactionHidden.isEmpty
    }
    public func makeTextSearch(in target: Element? = nil, query: String, projection: LoomTextFindProjection = LoomTextFindProjection()) -> LoomLazyTextSearch? {
        precondition(Thread.isMainThread)
        guard permitsTextSearch(trust == .app), !runtime.hasLazyRowResources, let list = target ?? pageLists.first(where: { $0.layoutParent?.kind == .list }) else { return nil }
        let scope: LoomTextFindScope
        if let page = rowPage { guard let live = page.searchScope(list) else { return nil }; scope = live }
        else { guard LoomTextFindScope.canSearch(list, in: runtime) else { return nil }; scope = LoomTextFindScope(of: list, in: runtime) }
        return LoomLazyTextSearch(view: self, list: list, query: query, projection: projection, scope: scope)
    }
}
