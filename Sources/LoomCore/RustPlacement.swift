import Foundation
import LoomGeometry

public final class LoomHostLayout {
    public private(set) var moveCount = 0, placeCount = 0, arrangeCount = 0, listWalks = 0
    package var presentsPlacement = false
    var leftPlaces: [(element: Element, frame: CGRect)]?
    var leftOffsets: [(element: Element, offset: CGPoint)]?
    package weak var hostedSession: LoomRustSession?
    private static let whyLog = ProcessInfo.processInfo.environment["TG_WHY"].flatMap { fopen($0, "a") }
    package static func why(_ kind: String) {
        guard let whyLog else { return }
        let names = Thread.callStackSymbols.dropFirst(2).prefix(14).map { line in line.split(whereSeparator: { " ()".contains($0) }).first { $0.contains("$s") || $0.hasPrefix("+0x") }.map(String.init) ?? "?" }
        fputs("SWIFT \(kind) \(names.joined(separator: " "))\n", whyLog)
        fflush(whyLog)
    }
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

    public func measurePage(_ page: LoomRustSession, _ limit: CGSize) -> CGSize { proposedSize(page, limit, rows: true) }

    package func proposedSize(_ page: LoomRustSession, _ limit: CGSize, rows: Bool = false) -> CGSize {
        guard limit.width >= 0, limit.height >= 0, page.prepareLayout(self) else { return .zero }
        defer { page.measuring = nil }
        let hosted = page.owner != nil || hostedSession === page, details = rows && !hosted
        var request: [Value] = [.string(details ? "measureHost" : "measure"), .double(limit.width.isFinite ? limit.width : -1), .double(limit.height.isFinite ? limit.height : -1)]
        if !hosted { request += [.int(page.layoutRevision &+ mediaGeneration), .double(scale / interfaceScale), .double(interfaceScale), .bool(rightToLeft)] }
        guard var reader = page.handle?.observe(request), let size = reader.size() else { return .zero }
        if details {
            guard let count = reader.count(), let range = reader.byte().flatMap(MeasureWidthRange.init(rawValue:)) else { return .zero }
            while !reader.isAtEnd {
                guard let index = reader.count(), let node = reader.count(), let frame = reader.rect(), page.measuredElement(index, node, frame) != nil else { return .zero }
            }
            if page.root.measuredFor == nil { page.root.setMeasurement(limit, size, range) }
            measureCount &+= count
        }
        return reader.isAtEnd ? size : .zero
    }

    @discardableResult
    public func placePage(_ runtime: LoomRustSession, in size: CGSize, realizedRowsOnly: Bool = false, keeping: [Element] = [], later: Bool = false, step: Int = 0, margin: CGFloat? = nil, rowKeep: CGFloat? = nil, curve: LoomCurve? = nil) -> Bool {
        Self.why("place-kept\(keeping.map { Int($0.node) })-lazy\(runtime.lazyAllowed)-res\(runtime.hasLazyRowResources)-keep\(rowKeep ?? -1)".replacingOccurrences(of: " ", with: ""))
        guard runtime.prepareLayout(self) else { return false }
        defer { runtime.measuring = nil }
        var surface: [Value] = [.double(size.width), .double(size.height), .double(runtime.windowClock?.now() ?? LoomHostClock.now), .double(interfaceScale), .double(scale / interfaceScale), .int(rightToLeft ? 2 : 0), rowKeep.map { .double(Double($0)) } ?? .null, .int(runtime.layoutRevision &+ mediaGeneration)]
        var rows: [Value] = []
        var deferRetirement = false
        defer { if deferRetirement { runtime.retirePageRows() } }
        if runtime.hasLazyRowResources {
            guard let nodes = runtime.pageResourceLists, runtime.leasePageRows(nodes) else { return false }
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
        lastPage = runtime
        guard runtime.accept([.string("place"), .list(surface), options, .list(prior), .list(kept), .bool(later), .int(step), margin.map { .double(Double($0)) } ?? .null], reply: { r in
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
        let scope = presentsPlacement ? try? runtime.handle?.scope() : nil
        guard runtime.adoptFrames(runtime, placed: true) else { return false }
        return !presentsPlacement || scope.flatMap { try? runtime.handle?.present($0, success: true) } != nil
    }
}

extension LoomRustSession {
    func measuredElement(_ index: Int, _ node: Int, _ frame: CGRect, row: Int = Int(UInt32.max)) -> Element? {
        if measuring == nil {
            var all: [Element] = []
            root.forEachInSubtree { all.append($0) }
            measuring = all
        }
        guard let all = measuring, all.indices.contains(index), Int(all[index].node) == node else { return nil }
        let element = all[index]
        if row != Int(UInt32.max), sequence(first: element, next: { $0.parent }).first(where: { $0.parent?.kind == .forEach })?.locals.last?.asInt != row { return nil }
        if element.frame != frame { element.touchToRoot(); element.dirty.insert(.moved); element.frame = frame }
        return element
    }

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

    package func adoptFrames(_ runtime: LoomRustSession, placed: Bool = false) -> Bool {
        guard var frames = handle?.observe([.string(placed ? "placedFrames" : "hostFrames")]), runtime.readElements(projectingRows: true) else { return false }
        if !placed { _ = runtime.flush() }
        return runtime.root.adoptPageFrames(&frames, runtime: runtime, placed: placed) && frames.isAtEnd
    }
}
