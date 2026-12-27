import CLoomBridge
import Foundation
import LoomCore

public struct LoomTextFindLocation: Hashable {
    fileprivate let list: ObjectIdentifier, key: Value, path: [Int], range: NSRange, text: String
}

public struct LoomLazyTextMatch: Hashable { fileprivate let search: UUID, index: Int }

public final class LoomLazyTextSearch {
    public typealias Status = LoomLazyTextFindStatus

    public var status: Status { buffer.status }
    public private(set) var matches: [LoomLazyTextMatch] = []
    public var processedRows: Int { buffer.processedRows }
    public var isCurrent: Bool {
        precondition(Thread.isMainThread)
        return validate()
    }
    public var totalRows: Int { buffer.totalRows }

    private let id = UUID()
    private weak var view: LoomView?, list: Element?, runtime: LoomRuntime?
    private let scope: LoomTextFindScope, themeIdentity: Int, visibilityGeneration: UInt64
    private let viewSize: CGSize, query: String, projection: LoomTextFindProjection
    private var buffer: LoomLazyTextFindBuffer, retainsSelection = true

    fileprivate init(view: LoomView, list: Element, query: String, projection: LoomTextFindProjection) {
        (self.view, self.list, runtime) = (view, list, view.runtime)
        scope = LoomTextFindScope(of: list, in: view.runtime)
        (themeIdentity, visibilityGeneration) = (view.theme.identity, view.textVisibilityGeneration)
        (viewSize, self.query, self.projection) = (view.bounds.size, query, projection)
        self.buffer = LoomLazyTextFindBuffer(totalRows: list.rowCount, emptyQuery: query.isEmpty)
        view.activeTextSearches += 1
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

    public func cancel() {
        precondition(Thread.isMainThread)
        buffer.cancel()
        releaseSelection()
        matches.removeAll()
    }

    public func advance(maximumRows: Int = LoomLazyTextFindPlan.defaultBatchRows) {
        precondition(Thread.isMainThread)
        guard status == .searching, validate(), let view, let list, let runtime else { return }
        let end = buffer.batchEnd(maximumRows: maximumRows)
        let first = processedRows
        let deadline = LoomHostClock.now + LoomLazyTextFindPlan.rowBudgetSeconds
        let batch = LoomRuntime.TextProjectionBatch(runtime)
        let rows = view.findRows(of: list, scope: scope, projection: projection)
        while processedRows < end {
            if LoomLazyTextFindPlan.shouldStopForDeadline(processed: processedRows, first: first, now: LoomHostClock.now, deadline: deadline) { return }
            let index = buffer.advanceRow()
            guard buffer.canScanNextRow else { buffer.markOmittedAndIncomplete(); return }
            let kept = rows?.row(at: index, glyphs: buffer.remainingGlyphs, projection: projection)
            guard let row = kept ?? readRow(index, of: list, in: runtime, for: view, batch: batch) else { buffer.markOmitted(); continue }
            if !row.texts.isComplete { buffer.markOmitted() }
            for match in row.texts.matches(query) {
                guard buffer.records.count < LoomLazyTextFindBuffer.maximumResults else { buffer.markOmitted(); break }
                guard let path = row.paths[match.segmentID.index] else { buffer.markOmitted(); continue }
                let segment = row.texts.segments[match.segmentID.index], text = (segment.text as NSString).substring(with: match.range)
                guard let matchIndex = buffer.append(key: row.key, row: index, path: path, location: segment.sourceRange.location + match.range.location, length: match.range.length, text: text) else { break }
                matches.append(LoomLazyTextMatch(search: id, index: matchIndex))
            }
            buffer.remainingGlyphs -= row.glyphs
            if !validate() { return }
            if kept == nil, list.lazyRows?[index].map(view.hasOpenSpoiler) != true { rows?.keep(row, at: index) }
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
        guard let index = runtime.lazyIndex(of: result.key, in: list, hint: result.row),
              let row = view.buildRow(index, of: list) else { return nil }
        guard validate(), let top = row.layoutChildren.first,
              let target = LoomTextFindPath.scroll(to: top, of: list, frame: \.layoutFrameInRoot) else { return nil }
        view.scroll(target.scroll, toOffset: target.offset, animated: false)
        view.updateNow()
        guard let element = LoomTextFindPath.element(at: result.path, within: row, build: { _ = view.buildRow($1, of: $0) }), let text = view.laidText(of: element),
              resultRange.upperBound <= text.length, text.substring(with: resultRange) == result.text else { return nil }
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
        guard let row = list.lazyRows?[result.row], row.key == result.key,
              let element = LoomTextFindPath.element(at: result.path, within: row) else { return nil }
        for (index, entry) in state.entries.enumerated() where entry.element === element {
            if NSIntersectionRange(entry.sourceRange, resultRange) == resultRange,
               entry.text?.substring(with: resultRange) == result.text {
                return LoomRenderedTextMatch(segmentID: LoomRenderedTextID(generation: snapshot.generation, index: index), range: NSRange(location: resultRange.location - entry.sourceRange.location, length: resultRange.length))
            }
        }
        return nil
    }

    private func releaseSelection() {
        guard retainsSelection else { return }
        retainsSelection = false
        view?.activeTextSearches -= 1
    }

    deinit {
        if retainsSelection {
            if Thread.isMainThread { view?.activeTextSearches -= 1 }
            else { DispatchQueue.main.async { [weak view] in view?.activeTextSearches -= 1 } }
        }
    }

    private func validate() -> Bool {
        guard status != .cancelled, status != .invalidated else { return false }
        guard let view, let list, let runtime, view.permitsTextSearch(true),
              loomRustControls ? loom_find_valid(view.runtime === runtime, view.theme.identity, themeIdentity, view.textVisibilityGeneration, visibilityGeneration, view.bounds.width, view.bounds.height, viewSize.width, viewSize.height)
                : (view.runtime === runtime && view.theme.identity == themeIdentity && view.textVisibilityGeneration == visibilityGeneration && view.bounds.size == viewSize),
              scope.holds(for: list, in: runtime) else {
            buffer.invalidate()
            releaseSelection()
            matches.removeAll()
            return false
        }
        return true
    }
}

extension LoomView {
    fileprivate func permitsTextSearch(_ trusted: Bool) -> Bool {
        loomRustControls ? loom_find_access(trusted, hasPendingUpdate, isHiddenOrHasHiddenAncestor, !interactionHidden.isEmpty)
            : trusted && !hasPendingUpdate && !isHiddenOrHasHiddenAncestor && interactionHidden.isEmpty
    }
    public func makeTextSearch(in list: Element, query: String, projection: LoomTextFindProjection = LoomTextFindProjection()) -> LoomLazyTextSearch? {
        precondition(Thread.isMainThread)
        guard permitsTextSearch(trust == .app),
              LoomTextFindScope.canSearch(list, in: runtime) else { return nil }
        return LoomLazyTextSearch(view: self, list: list, query: query, projection: projection)
    }
}
