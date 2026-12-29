import LoomGeometry

public final class LoomHostLayout {
    public private(set) var moveCount = 0, placeCount = 0, arrangeCount = 0, listWalks = 0
    package var presentsPlacement = false
    var leftPlaces: [(element: Element, frame: CGRect)]?
    var leftOffsets: [(element: Element, offset: CGPoint)]?
    package weak var hostedSession: LoomRustSession?
    public let measurer: TextMeasurer
    public internal(set) var measureCount = 0
    package internal(set) var alternativeSwitchCount = 0
    package var mediaGeneration = 1
    public var scale: CGFloat = 2, interfaceScale: CGFloat = 1
    public var fractionalFrames = false
    public var visibleResizeOnly = false, visibleReflowOnly = false, resizeMargin: CGFloat = 250
    public var rightToLeft = false
    var leastPassLimit = 16_384, measuresPerView = 64
    private weak var lastPage: LoomRustSession?
    public var holdsHiddenPages = false
    public private(set) var hasDeferredResize = false
    public func takeDeferredResize() -> Bool {
        guard hasDeferredResize, var reply = lastPage?.handle?.observe([.string("finishResize")]) else { return false }
        hasDeferredResize = false
        return reply.byte() == 1
    }
    public var rowsResized = false
    package var awaitsRows = false
    public func pagesToShape(in pager: Element) -> [Element] {
        holdsHiddenPages ? pager.layoutChildren.filter { pager.showsPage($0) } : pager.layoutChildren
    }
    public init(measurer: TextMeasurer) { self.measurer = measurer }
}

extension LoomHostLayout {
    func page(_ runtime: LoomRustSession) -> LoomRustSession? {
        guard runtime.permitsPageSession else { return nil }
        runtime.text = measurer
        if runtime.pageSession?.measuringLeaf == true { return LoomRustSession(runtime, text: measurer) }
        if let page = runtime.pageSession {
            if page.owner == nil { page.text = measurer }
            if runtime.root.subtreeInvalidated {
                _ = page.handle?.observe([.string("invalidateLayout")])
                runtime.root.subtreeInvalidated = false
            }
        }
        return runtime.pageSession
    }

    #if LOOM_PORTABLE
    public func measurePage(_ runtime: LoomRustSession, _ limit: CGSize) -> CGSize {
        guard let page = page(runtime) else { return .zero }
        defer { page.measuring = nil }
        var reader = page.handle?.observe([.string("measureHost"), .double(limit.width.isFinite ? Double(limit.width) : -1), .double(limit.height.isFinite ? Double(limit.height) : -1), .int(runtime.layoutRevision), .double(Double(scale))])
        guard let size = reader?.size(), let n = reader?.count(), let range = reader?.byte().flatMap(MeasureWidthRange.init(rawValue:)) else { return .zero }
        if !runtime.root.frame.isEmpty { _ = page.adoptFrames(runtime, placed: true) }
        if runtime.root.measuredFor == nil { runtime.root.setMeasurement(limit, size, range) }
        measureCount &+= n
        return size
    }
    #endif

    @discardableResult
    public func placePage(_ runtime: LoomRustSession, in size: CGSize, realizedRowsOnly: Bool = false, keeping: [Element] = [], later: Bool = false, step: Int = 0, margin: CGFloat? = nil, rowKeep: CGFloat? = nil, curve: LoomCurve? = nil) -> Bool {
        guard let page = page(runtime) else { return false }
        defer { page.measuring = nil }
        var surface: [Value] = [.double(size.width), .double(size.height), .double(page.windowClock?.now() ?? LoomHostClock.now), .double(interfaceScale), .double(scale), .int(rightToLeft ? 2 : 0), rowKeep.map { .double(Double($0)) } ?? .null, .int(mediaGeneration)]
        var rows: [Value] = []
        var deferRetirement = false
        defer { if deferRetirement { page.retirePageRows() } }
        if runtime.hasLazyRowResources {
            guard let nodes = runtime.pageResourceLists, page.leasePageRows(nodes) else { return false }
            deferRetirement = true
        }
        if realizedRowsOnly {
            rows = runtime.lazyForEaches.map { list in
                let node = Value.int(Int(list.node))
                if list.rowCount == list.children.count { return .list([node, .int(0), .int(list.rowCount)]) }
                return .list([node, .list(list.children.compactMap { $0.locals.last })])
            }
        }
        var kept: [Value] = [], prior: [Value] = []
        for element in keeping {
            for row in sequence(first: element, next: \.parent) {
                if let list = row.parent, list.isLazy, let id = list.scrollInstance, let index = list.reorderIndex(of: row) {
                    kept.append(.list([.int(Int(truncatingIfNeeded: id)), .int(index)]))
                }
            }
        }
        runtime.root.forEachInSubtree { e in
            if !runtime.lazyAllowed, e.kind == .forEach, let parent = e.layoutParent, parent.kind == .list || parent.kind == .hlist || parent.kind == .grid {
                rows.append(.list([.int(Int(e.node)), .int(0), .int(e.children.count)]))
            }
            if leftPlaces != nil, e.frame != .zero { leftPlaces?.append((e, e.frame)) }
            if e.kind.isScroll {
                if e.kind == .scroll, surface.count == 8, !e.hasStyleContentInsets, e.contentInsetTop != 0 || e.contentInsetBottom != 0 {
                    surface += [.double(e.contentInsetTop), .double(e.contentInsetBottom)]
                }
                leftOffsets?.append((e, e.scrollOffset))
                prior.append(.list([.int(Int(e.node)), e.scrollInstance.map { .int(Int(truncatingIfNeeded: $0)) } ?? .null, .double(e.scrollOffset.x), .double(e.scrollOffset.y), .int(e.pagerShown), .int(e.pagerKeep), .double(e.pagerOffset), .double(e.revealAnimationFrom), .bool(e.elasticOffsets), .bool(e.sticksToBottom)]))
            }
        }
        if !rows.isEmpty {
            if surface.count == 8 { surface += [.null, .null] }
            surface.append(.list(rows))
        }
        let hints: [Value] = runtime.rowHeightHint == nil ? [] : runtime.lazyForEaches.compactMap { list in
            guard runtime.document.nodes[Int(list.node)].prop(.rowHeight) == nil else { return nil }
            return .list([.int(Int(list.node)), .list(list.lazyState.rowHeights.map { .double(Double($0)) })])
        }
        let options: Value = .list([.bool(holdsHiddenPages), .bool(visibleResizeOnly), .bool(visibleReflowOnly), .double(resizeMargin), .int(leastPassLimit), .int(measuresPerView), .bool(fractionalFrames), .list(hints), curve.map { .list($0.event) } ?? .null])
        lastPage = page
        guard page.accept([.string("place"), .list(surface), options, .list(prior), .list(kept), .bool(later), .int(step), margin.map { .double(Double($0)) } ?? .null], reply: { r in
            guard let measures = r.count(), let places = r.count(), let arrangements = r.count(), let moves = r.count(), let walks = r.count() else { return }
            self.measureCount &+= measures
            self.placeCount &+= places
            self.arrangeCount &+= arrangements
            self.moveCount &+= moves
            self.listWalks &+= walks
            guard let flags = r.byte(), r.isAtEnd else { return }
            self.awaitsRows = flags & 1 != 0
            self.hasDeferredResize = flags & 2 != 0
            self.rowsResized = flags & 4 != 0
        }) != nil else { return false }
        let scope = presentsPlacement ? try? page.handle?.scope() : nil
        guard page.adoptFrames(runtime, placed: true) else { return false }
        return !presentsPlacement || scope.flatMap { try? page.handle?.present($0, success: true) } != nil
    }
}

extension LoomRustSession {
    package func pagePath(to item: Element, _ paths: inout [ObjectIdentifier: [Value]]) -> [Value]? {
        let key = ObjectIdentifier(item)
        if let path = paths[key] { return path }
        guard let parent = item.parent else { return item === root ? [.int(Int(item.node)), .int(0), .null] : nil }
        guard var path = pagePath(to: parent, &paths) else { return nil }
        let keyed = parent.kind == .forEach
        let ordinal = keyed ? -1 : parent.children.prefix { $0 !== item }.filter { $0.node == item.node }.count
        path += [.int(Int(item.node)), .int(ordinal), keyed ? item.key : .null]
        paths[key] = path
        return path
    }
}

extension LoomRustSession {
    package func adoptFrames(_ runtime: LoomRustSession, placed: Bool = false) -> Bool {
        guard var frames = handle?.observe([.string(placed ? "placedFrames" : "hostFrames")]) else { return false }
        guard runtime.readElements(projectingRows: true) else { return false }
        if !placed { _ = runtime.flush() }
        guard runtime.root.adoptPageFrames(&frames, runtime: runtime, placed: placed), frames.isAtEnd else { return false }
        return true
    }
}

extension LoomHostLayout {
    package func detachedPage(_ runtime: LoomRustSession, size: CGSize? = nil) -> LoomRustSession? {
        guard runtime.pageSession == nil, runtime.permitsPageSession else { return nil }
        let surface: Value = .list([.double(Double(size?.width ?? 0)), .double(Double(size?.height ?? 0)), .int(0), .double(interfaceScale), .double(scale), .int(rightToLeft ? 2 : 0), .null, .int(0)])
        return LoomRustSession(runtime.document, runtime.trust, runtime.libraries, measurementEnvironment: size == nil ? runtime.environment ?? DefaultEnvironment() : nil, runtime: runtime, text: measurer, settings: surface)
    }
    package func proposedSize(_ runtime: LoomRustSession, _ limit: CGSize) -> CGSize {
        (runtime.pageSession ?? hostedSession ?? detachedPage(runtime))?.measure(limit, text: measurer, resources: runtime.layoutRevision, scale: Double(scale)) ?? .zero
    }
    #if !LOOM_PORTABLE
    public func measurePage(_ runtime: LoomRustSession, _ limit: CGSize) -> CGSize { proposedSize(runtime, limit) }
    #endif
}
