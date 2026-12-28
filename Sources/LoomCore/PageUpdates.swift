import Foundation
import LoomGeometry

#if LOOM_PORTABLE
public final class LoomLayoutSession {
    public let runtime: LoomRuntime
    public let engine: LoomHostLayout
    public var keptElements: [Element] = []
    public private(set) var rowGeneration = 0
    public private(set) var lastUpdate: TimeInterval = 0
    package var moveCurve: LoomCurve?
    public var onAnimatedUpdate: ((LoomAnimatedUpdate) -> Void)?
    public var onCarriedRows: ((_ scroll: Element, _ distance: CGPoint) -> Void)?
    public var flushed: ((_ result: UpdateResult, _ animation: Double) -> Void)?
    public var structuralAnimation: Double {
        didSet { _ = runtime.pageSession?.handle?.observe([.string("structuralAnimation"), .double(structuralAnimation)]) }
    }
    private var asked: LoomCurve?
    public private(set) var askedMotion: (duration: Double, curve: LoomCurve?) = (0, nil)
    public var nextCurve: LoomCurve?
    public var hostRules = LoomHostRules()
    public var willMoveRows: (([Element]) -> Void)?
    private var listMoves = LoomNotedListMoves()
    public weak var freeScroll: Element?
    public var followsLists = false, listsChanged = false
    private let visibleRowsOnly: Bool
    private var margins: LoomRowMargins
    private lazy var appearances = runtime.document.hasAppearanceHandlers ? LoomAppearanceTracker() : nil
    private var layoutScale: CGFloat?
    private var fonts = LoomTextShapers.revision
    public var awaitsRows: Bool { engine.awaitsRows }
    private var openingStep = 0

    public init(document: Document, state: [String: Value] = [:], measurer: TextMeasurer,
                environment: LoomEnvironment? = nil, libraries: LoomLibraries? = nil,
                trust: LoomTrust = .untrusted, maximumElements: Int = LoomRuntimeLimits.elements, visibleRowsOnly: Bool = false,
                imageSizes: ((String) -> CGSize?)? = nil) {
        self.visibleRowsOnly = visibleRowsOnly
        margins = LoomRowMargins(document)
        structuralAnimation = document.meta["structuralAnimation"]?.asFiniteDouble ?? 0
        runtime = LoomRuntime(document: document, environment: environment, initialState: state,
                              lazy: visibleRowsOnly, libraries: libraries ?? .standard, trust: trust, maximumElements: maximumElements,
                              spanTextLayout: measurer as? LoomSpanTextLayout, imageSizes: imageSizes, projectsElements: !LoomSwiftTrial.rustOnly,
                              openSession: { LoomRustSession($0, text: measurer, drawsPins: true) })
        engine = LoomHostLayout(measurer: measurer)
        engine.fractionalFrames = document.usesFractionalFrames
    }

    public func holdsRowContent(_ element: Element) -> Bool {
        guard hostRules.rigidRows, element.style.animation <= 0 else { return false }
        var isDeeper = false
        for ancestor in sequence(first: element, next: \.parent).dropFirst() {
            if ancestor.isLazy, isDeeper { return true }
            if !ancestor.kind.isTransparent { isDeeper = true }
        }
        return false
    }

    public func holdsRowMotion(_ element: Element) -> Bool {
        guard holdsRowMotionForUpdate, element.style.animation <= 0 else { return false }
        return element.parent?.anchorsBottom == true && element.children.contains(where: \.isLazy) || sequence(first: element, next: \.parent).dropFirst().contains { $0.isLazy }
    }

    public static var standardLazyMargin: CGFloat { LoomRowMargins.standard }

    private var holdsRowMotionForUpdate = false
    public var lazyMargin: CGFloat? { get { margins.list } set { margins.list = newValue } }

    public func runAppearanceHandlers() -> Bool { appearances?.update(runtime, switches: engine.alternativeSwitchCount) ?? false }

    public func size(maxWidth: CGFloat) -> CGSize {
        prepareLayout()
        asked = nextCurve
        runtime.restoreDeferredFlush()
        _ = update()
        for list in runtime.lazyForEaches where list.children.isEmpty && list.rowCount > 0 { _ = runtime.realize(list, row: 0) }
        return engine.measurePage(runtime, CGSize(width: LoomChildDocumentPolicy.measurementWidth(maxWidth), height: .infinity))
    }

    private func prepareLayout() {
        if let layoutScale, layoutScale != engine.scale {
            runtime.root.invalidateSubtreeLayout()
        }
        layoutScale = engine.scale
        guard fonts != LoomTextShapers.revision else { return }
        fonts = LoomTextShapers.revision
        let asksAgain = engine.measurer.forgetShapes()
        runtime.invalidate(where: engine.measurer.isOutdated)
        if asksAgain { runtime.refreshEnvironment() }
    }

    public func insetTopLists(by inset: CGFloat, atTop: (Element) -> Bool) -> (list: Element?, changed: Bool) {
        var changed = Set<ObjectIdentifier>()
        func fit(_ e: Element, _ top: CGFloat) -> Element? {
            if e.style.hidden { return nil }
            if e.isPager {
                let pages = e.layoutChildren
                guard !pages.isEmpty else { return nil }
                let selected = pages[e.selectedPage]
                let list = fit(selected, top)
                for page in engine.pagesToShape(in: e) where page !== selected {
                    _ = fit(page, list == nil ? 0 : top)
                }
                return list
            }
            if e.kind == .scroll {
                guard atTop(e) else { return nil }
                if !e.hasStyleContentInsets, e.contentInsetTop != top {
                    e.contentInsetTop = top
                    e.invalidateLayout()
                    changed.insert(ObjectIdentifier(e))
                }
                return e
            }
            for child in e.children where e.hostsChosenAlternative(child) {
                if let list = fit(child, top) { return list }
            }
            return nil
        }
        let list = fit(runtime.root, inset)
        return (list, !changed.isEmpty)
    }

    public func layout(in viewport: CGSize) -> Element {
        prepareLayout()
        let movesRows = nextCurve != nil
        (asked, nextCurve) = (nextCurve, nil)
        listMoves = LoomNotedListMoves()
        let result = update(followsLists: followsLists)
        askedMotion = (result.animation, result.animationCurve)
        lastUpdate = LoomHostClock.now
        freeScroll = nil
        if result.changesChildren { rowGeneration &+= 1 }
        let tracks = result.needsLayout && (asked != nil || structuralAnimation > 0)
        if tracks { engine.leftPlaces = [] }
        engine.leftOffsets = tracks || onCarriedRows != nil ? [] : nil
        if engine.placePage(runtime, in: viewport, keeping: keptElements, later: hostRules.buildsRowsAheadLater, step: openingStep, margin: lazyMargin, rowKeep: hostRules.rowKeep), runtime.hasPendingChanges { flush() }
        openingStep = 0
        announce(result, rowsChanged: result.changesChildren || engine.rowsResized, movesRows: movesRows)
        return runtime.root
    }

    private func carry(_ scroll: Element, by distance: CGPoint) {
        if distance != .zero { onCarriedRows?(scroll, distance) }
    }

    private func announce(_ result: UpdateResult, rowsChanged: Bool, movesRows: Bool) {
        var places = engine.leftPlaces ?? []
        let offsets = engine.leftOffsets ?? []
        (engine.leftPlaces, engine.leftOffsets) = (nil, nil)
        let scrolls = scrolls(leaving: offsets)
        for scroll in scrolls { carry(scroll.element, by: scroll.carried) }
        let fades = hostRules.fadesOffscreenMoves ? listMoves.fades(in: runtime) : []
        let lifted = hostRules.moveBackdrop == nil ? [] : listMoves.rows(in: runtime)
        listMoves = LoomNotedListMoves()
        guard asked != nil || !places.isEmpty || !result.removed.isEmpty || !fades.isEmpty else { return }
        let grows = places.contains { $0.element.kind == .textField && $0.element.frame.height != $0.frame.height }
        let change = LoomUpdateChange(result, isForced: false, rowsChanged: rowsChanged, fieldsChanged: grows, holdsStill: false, requested: asked?.duration, structuralDuration: structuralAnimation)
        guard change.duration > 0 else { return }
        holdsRowMotionForUpdate = hostRules.suppressesRowMotion && !movesRows
        leaveOut(fades, of: &places)
        onAnimatedUpdate?(LoomAnimatedUpdate(curve: LoomUpdateChange.curve(asked, duration: change.duration), onlyMoves: asked == nil, places: places,
                                             scrolls: scrolls, fades: fades, lifted: lifted))
        moveCurve = LoomUpdateChange.curve(asked, duration: change.duration)
    }

    private func leaveOut(_ fades: [LoomListFade], of places: inout [(element: Element, frame: CGRect)]) {
        if !fades.isEmpty {
            let faded = Set(fades.flatMap { $0.leaving.map(\.element) + $0.coming }.map(ObjectIdentifier.init))
            places.removeAll { place in sequence(first: place.element, next: \.parent).contains { faded.contains(ObjectIdentifier($0)) } }
        }
        places.removeAll { holdsRowContent($0.element) || holdsRowMotion($0.element) }
    }

    private func scrolls(leaving offsets: [(element: Element, offset: CGPoint)]) -> [(element: Element, carried: CGPoint, slid: CGPoint)] {
        var known = Set<ObjectIdentifier>()
        return offsets.compactMap { scroll, old in
            let by = scroll.kind == .hscroll ? CGPoint(x: scroll.scrollPosition - old.x, y: -old.y) : CGPoint(x: -old.x, y: scroll.scrollPosition - old.y)
            guard known.insert(ObjectIdentifier(scroll)).inserted, by != .zero else { return nil }
            let held = scroll.kind == .hscroll ? by.y : (scroll.sticksToBottom ? 0 : by.y), slid = by.y - held
            return (scroll, CGPoint(x: by.x, y: held), CGPoint(x: 0, y: abs(slid) < 0.01 ? 0 : slid))
        }
    }

    public func realizeAllRows(containing kinds: Set<NodeKind>) {
        var visited = Set<ObjectIdentifier>()
        while true {
            let pending = runtime.lazyForEaches.filter { visited.insert(ObjectIdentifier($0)).inserted }
            guard !pending.isEmpty else { return }
            for rows in pending where template(rows, contains: kinds) {
                for index in 0..<rows.rowCount { runtime.realize(rows, row: index) }
                rows.orderRealizedRows()
            }
        }
    }

    private func template(_ rows: Element, contains kinds: Set<NodeKind>) -> Bool {
        let nodes = runtime.document.nodes
        var visited = Set<Int32>()
        func contains(_ index: Int32) -> Bool {
            guard visited.insert(index).inserted else { return false }
            let node = nodes[Int(index)]
            return kinds.contains(node.kind) || node.children.contains(where: contains)
        }
        return contains(rows.node)
    }

    @discardableResult
    private func update(followsLists: Bool = false) -> UpdateResult {
        let lists = followsLists ? LoomListStamps(runtime) : nil
        let result = flush()
        if lists?.differ(in: runtime) == true { listsChanged = true }
        if visibleRowsOnly, runtime.realizeRevealedRows() { flush() }
        return result
    }

    @discardableResult
    private func flush() -> UpdateResult {
        let result = runtime.flush()
        if hostRules.followsListMoves, !result.lazyRowMoves.isEmpty {
            let shown = listMoves.note(result.lazyRowMoves)
            if !shown.isEmpty { willMoveRows?(shown) }
        }
        if result.animation > asked?.duration ?? 0 { asked = LoomUpdateChange.curve(result.animationCurve, duration: result.animation) }
        flushed?(result, LoomUpdateChange(result, isForced: false, rowsChanged: result.changesChildren, fieldsChanged: false, holdsStill: false, requested: asked?.duration, structuralDuration: structuralAnimation).duration)
        return result
    }

    public func buildMoreRows() { openingStep = max(openingStep, 1) }
    public func buildAllRows() { openingStep = 2 }
    public func awaitsRows(in scroll: Element, _ viewport: CGSize) -> Bool {
        guard awaitsRows, let id = scroll.scrollInstance else { return false }
        return runtime.pageSession?.handle?.observe([.string("awaitsRows"), .int(Int(truncatingIfNeeded: id))])?.firstFlag == true
    }
}

private extension Element {
    func orderRealizedRows() {
        let children = storedChildren
        guard children.count > 1 else { return }
        let table = lazyRows
        var previous = children[0].locals.last?.asInt ?? 0
        for i in 1..<children.count {
            if let table, previous >= 0, previous < table.count - 1, children[i] === table[previous + 1] {
                previous += 1
                continue
            }
            let current = children[i].locals.last?.asInt ?? 0
            if previous > current {
                revise()
                storedChildren = children.sorted { ($0.locals.last?.asInt ?? 0) < ($1.locals.last?.asInt ?? 0) }
                forgetLayoutChildren()
                return
            }
            previous = current
        }
    }
}
#endif
