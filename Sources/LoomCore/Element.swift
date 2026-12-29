import LoomGeometry
import Foundation

public struct Dirty: OptionSet {
    public let rawValue: UInt8
    public init(rawValue: UInt8) { self.rawValue = rawValue }
    public static let paint = Dirty(rawValue: 1)
    public static let layout = Dirty(rawValue: 2)
    public static let children = Dirty(rawValue: 4)
    public static let created = Dirty(rawValue: 8)
    public static let inserted = Dirty(rawValue: 16)
    public static let opacity = Dirty(rawValue: 32)
    public static let transform = Dirty(rawValue: 64)
    public static let moved = Dirty(rawValue: 128)
    public static let motion: Dirty = [.opacity, .transform]
    public static let unpainted: Dirty = [.opacity, .transform, .moved]
}

final class ScrollState {
    weak var factsPage: LoomRustSession?

    func readFacts() {
        guard let page = factsPage, let id = pageInstance else { return }
        factsPage = nil
        guard var reader = page.handle?.observe([.string("listFacts"), .int(Int(truncatingIfNeeded: id))]),
              let heights: [CGFloat] = reader.items(minimum: 8, { $0.double().map { $0 < 0 ? 0 : LoomRowGeometry.stored(CGFloat($0)) } }),
              let sections = reader.counts(), reader.isAtEnd else { return }
        if !heights.isEmpty { rowHeights = heights }
        sectionRows = sections
    }

    func adoptRows(_ count: Int, positions: inout LoomRustReader, heights: inout LoomRustReader) -> Bool {
        factsPage = nil
        rowOffsets.removeAll(keepingCapacity: true)
        rowHeights.removeAll(keepingCapacity: true)
        rowOffsets.reserveCapacity(count)
        rowHeights.reserveCapacity(count)
        for _ in 0..<count {
            guard let position = positions.double(), let height = heights.double() else { return false }
            rowOffsets.append(CGFloat(position))
            rowHeights.append(CGFloat(height))
        }
        return true
    }

    var insetTop: CGFloat = 0, insetBottom: CGFloat = 0
    var contentSize: CGSize = CGSize.zero
    var pageInstance: UInt64?
    var pinsHeaders = false
    var pageHeader: (index: Int, dy: CGFloat)?
    weak var headerPage: LoomRustSession?
    weak var headerScroll: Element?
    var headerOffset: CGFloat = 0
    var renderedRange: Range<Int> = 0..<0, createdRange: Range<Int> = 0..<0
    var createdLo: CGFloat = 0, createdHi: CGFloat = -1
    var scrollOffset: CGPoint = CGPoint.zero
    var lazyRows: [Element?]? = nil
    var realizedLo: Int = .max, realizedHi: Int = -1, realizedKnown = false
    var rowOffsets: [CGFloat] = []
    var rowHeights: [CGFloat] = []
    var estimatedRowHeight: CGFloat = 0
    var estimatedHeaderHeight: CGFloat = 0
    var offsetsValid: Bool = false, offsetsPlaced: Bool = false
    var totalHeight: CGFloat = 0
    var listBase: CGFloat = 0
    var choice: Int = 0
    var displayOrder: [Int]?
    var revealed: String?, revealedWidth: CGFloat = 0, revealFromX: CGFloat = .nan
    var pagerOffset: CGFloat = 0, pagerShown: Int = -1, pagerKeep: Int = -1, pagerShift: CGFloat = 0
    var stickyNodes: [Int32] = []
    var sectionRows: [Int]? = nil
    var grid: GridGeometry?
    var pinnedRow: Element?, pinnedOffset: CGFloat = 0
    var measuresPages = false, sticksToBottom = true
    var contentLead: CGFloat = 0
    var elastic = false, resizeDeferred = false
    var hostScrollerInsets: (top: CGFloat, bottom: CGFloat)? = nil
}

struct UnownedElement {
    unowned let element: Element
}

public final class ElementLink {
    fileprivate var target: UnownedElement?
    var actionID: Int?
    fileprivate var unplaced: [Element] = []

    fileprivate init(_ element: Element) {
        target = UnownedElement(element: element)
    }

    public var element: Element? { target?.element }
}

public final class Element {
    private var scroll: ScrollState?
    public var fitsChoice: Int { get { scroll?.choice ?? 0 } set { if newValue != 0 || scroll != nil { scrollState.choice = newValue } } }
    public var contentInsetTop: CGFloat {
        get {
            if case let .record(r) = storedStyle.contentInsets, let top = r["top"].flatMap(Style.finite) { return top }
            return scroll?.insetTop ?? 0
        }
        set { scrollState.insetTop = newValue }
    }
    public var contentInsetBottom: CGFloat {
        get {
            if case let .record(r) = storedStyle.contentInsets, let bottom = r["bottom"].flatMap(Style.finite) { return bottom }
            return scroll?.insetBottom ?? 0
        }
        set { scrollState.insetBottom = newValue }
    }
    public var hasStyleContentInsets: Bool {
        if case .record = storedStyle.contentInsets { return true }
        return false
    }
    public var styleScrollerInsets: (top: CGFloat, bottom: CGFloat)? {
        guard case let .record(r) = storedStyle.scrollerInsets else { return nil }
        return (r["top"].flatMap(Style.finite) ?? 0, r["bottom"].flatMap(Style.finite) ?? 0)
    }
    public var hostScrollerInsets: (top: CGFloat, bottom: CGFloat)? {
        get { scroll?.hostScrollerInsets }
        set { if newValue != nil || scroll != nil { scrollState.hostScrollerInsets = newValue } }
    }
    public var shownScrollerInsets: (top: CGFloat, bottom: CGFloat) { styleScrollerInsets ?? hostScrollerInsets ?? (0, 0) }
    public var anchorsBottom: Bool { kind == .scroll && style.anchor.asString == "bottom" }
    public var sticksToBottom: Bool { get { anchorsBottom && (scroll?.sticksToBottom ?? true) } set { if anchorsBottom { scrollState.sticksToBottom = newValue } } }
    public var maxScrollOffset: CGFloat { max(0, contentSize.height - frame.height) }
    public var scrollsContent: Bool { kind == .scroll ? maxScrollOffset > 0 : kind == .hscroll && !(isPager && style.disabled) && contentSize.width > frame.width }
    public var pageDistance: CGFloat { max(1, frame.height - contentInsetTop - contentInsetBottom - 24) }
    public var elasticOffsets: Bool { get { scroll?.elastic ?? false } set { if newValue || scroll != nil { scrollState.elastic = newValue } } }
    public var contentLead: CGFloat { get { scroll?.contentLead ?? 0 } set { if newValue != 0 || scroll != nil { scrollState.contentLead = newValue } } }
    public var resizeDeferred: Bool { get { scroll?.resizeDeferred ?? false } set { if newValue || scroll != nil { scrollState.resizeDeferred = newValue } } }
    var measuresPages: Bool { get { scroll?.measuresPages ?? false } set { if newValue || scroll != nil { scrollState.measuresPages = newValue } } }

    private var scrollState: ScrollState {
        if let s = scroll { return s }
        let s = ScrollState()
        scroll = s
        return s
    }
    public var contentSize: CGSize { get { scroll?.contentSize ?? CGSize.zero } set { scrollState.contentSize = newValue } }
    package internal(set) var scrollInstance: UInt64? { get { scroll?.pageInstance } set { scrollState.pageInstance = newValue } }
    package var headerPin: (index: Int, dy: CGFloat)? {
        get {
            if let state = scroll, let page = state.headerPage, let id = state.pageInstance,
               let offset = state.headerScroll?.scrollOffset.y, state.headerOffset != offset,
               var reply = page.handle?.observe([.string("headerAt"), .int(Int(truncatingIfNeeded: id)), .double(offset)]),
               let index = reply.count(), let dy = reply.double(), reply.isAtEnd {
                state.headerOffset = offset
                state.pageHeader = index < rowCount ? (index, CGFloat(dy)) : nil
            }
            return scroll?.pageHeader
        }
        set { scrollState.pageHeader = newValue }
    }
    public var renderedRange: Range<Int> { get { scroll?.renderedRange ?? 0..<0 } set { scrollState.renderedRange = newValue } }
    public var createdRange: Range<Int> { get { scroll?.createdRange ?? 0..<0 } set { scrollState.createdRange = newValue } }
    public var createdSpan: ClosedRange<CGFloat>? {
        get {
            guard let s = scroll, s.createdLo <= s.createdHi else { return nil }
            return s.createdLo...s.createdHi
        }
        set {
            let s = scrollState
            s.createdLo = newValue?.lowerBound ?? 0
            s.createdHi = newValue?.upperBound ?? -1
        }
    }
    public var scrollOffset: CGPoint { get { scroll?.scrollOffset ?? CGPoint.zero } set { scrollState.scrollOffset = newValue } }

    public var lazyRows: [Element?]? {
        get { scroll?.lazyRows ?? nil }
        _modify {
            let s = scrollState
            var rows: [Element?]? = nil
            swap(&rows, &s.lazyRows)
            defer {
                swap(&rows, &s.lazyRows)
                s.realizedKnown = false
            }
            yield &rows
        }
        set {
            scrollState.lazyRows = newValue
            scrollState.realizedKnown = false
        }
    }

    package func isLazyRowRealized(_ index: Int) -> Bool { scroll?.lazyRows?[index] != nil }

    package func firstUnrealizedLazyRow(from start: Int, offsets: [CGFloat], limit: CGFloat, forward: Bool) -> Int {
        guard let rows = scroll?.lazyRows else { return start }
        var index = start
        if forward {
            while index < offsets.count, offsets[index] <= limit, rows[index] != nil { index += 1 }
        } else {
            while index >= 0, offsets[index] >= limit, rows[index] != nil { index -= 1 }
        }
        return index
    }

    public var realizedSpan: ClosedRange<Int>? {
        guard let s = scroll, s.lazyRows != nil else { return nil }
        if !s.realizedKnown { spanRealizedRows() }
        return s.realizedLo <= s.realizedHi ? s.realizedLo...s.realizedHi : nil
    }

    package func spanRealizedRows(in kept: Range<Int> = 0..<Int.max) {
        let s = scrollState
        var lo = Int.max, hi = -1
        for row in children {
            if let i = row.locals.last?.asInt, i >= kept.lowerBound, i < kept.upperBound { (lo, hi) = (min(lo, i), max(hi, i)) }
        }
        (s.realizedLo, s.realizedHi, s.realizedKnown) = (lo, hi, true)
    }

    public var rowOffsets: [CGFloat] {
        get { scroll?.rowOffsets ?? [] }
        _modify { yield &scrollState.rowOffsets }
        set { scrollState.rowOffsets = newValue }
    }
    public var rowHeightList: [CGFloat] { rowHeights }
    var rowHeights: [CGFloat] {
        get { scroll?.readFacts(); return scroll?.rowHeights ?? [] }
        _modify { yield &scrollState.rowHeights }
        set { scrollState.rowHeights = newValue }
    }
    var lazyState: ScrollState { scrollState }
    var estimatedRowHeight: CGFloat { get { scroll?.estimatedRowHeight ?? 0 } set { scrollState.estimatedRowHeight = newValue } }
    var estimatedHeaderHeight: CGFloat { get { scroll?.estimatedHeaderHeight ?? 0 } set { scrollState.estimatedHeaderHeight = newValue } }
    public internal(set) var offsetsValid: Bool {
        get { scroll?.offsetsValid ?? false }
        set {
            scrollState.offsetsValid = newValue
            if !newValue { scrollState.offsetsPlaced = false }
        }
    }
    public var offsetsLaidOut: Bool { scroll.map { $0.offsetsValid || $0.offsetsPlaced } ?? false }
    var stickyNodes: [Int32] { get { scroll?.stickyNodes ?? [] } set { scrollState.stickyNodes = newValue } }
    public internal(set) var sectionRows: [Int]? { get { scroll?.readFacts(); return scroll?.sectionRows } set { if newValue != nil || scroll != nil { scrollState.sectionRows = newValue } } }
    public internal(set) var gridGeometry: GridGeometry? { get { scroll?.grid } set { if newValue != nil || scroll != nil { scrollState.grid = newValue } } }
    public var pinnedRow: (row: Element, dy: CGFloat)? {
        get { scroll?.pinnedRow.map { ($0, scroll?.pinnedOffset ?? 0) } }
        set {
            if newValue == nil && scroll?.pinnedRow == nil { return }
            scrollState.pinnedRow = newValue?.row
            scrollState.pinnedOffset = newValue?.dy ?? 0
        }
    }

    func headerHeight(at index: Int) -> CGFloat {
        let height = rowHeights[index]
        if LoomRowGeometry.measured(height) { return height }
        return gridGeometry != nil && estimatedHeaderHeight > 0 ? estimatedHeaderHeight : rowHeightEstimate
    }


    package var totalHeight: CGFloat { get { scroll?.totalHeight ?? 0 } set { scrollState.totalHeight = newValue } }
    public internal(set) var displayOrder: [Int]? {
        get { scroll?.displayOrder ?? nil }
        set {
            if newValue == nil && scroll == nil { return }
            scrollState.displayOrder = newValue
        }
    }
    var revealed: (id: String?, width: CGFloat) {
        get { (scroll?.revealed, scroll?.revealedWidth ?? 0) }
        set {
            scrollState.revealed = newValue.id
            scrollState.revealedWidth = newValue.width
        }
    }
    public func takeRevealAnimation() -> CGFloat? {
        guard let s = scroll, !s.revealFromX.isNaN else { return nil }
        let from = s.revealFromX
        s.revealFromX = .nan
        return from
    }
    public var revealAnimationFrom: CGFloat { get { scroll?.revealFromX ?? .nan } set { scrollState.revealFromX = newValue } }
    public var isPager: Bool { kind == .hscroll && style.pager }
    public var pageCount: Int { layoutChildren.count }
    public var selectedPage: Int {
        let value = style.value
        guard value > 0 else { return 0 }
        let last = max(0, pageCount - 1)
        return value < Double(last) ? Int(value) : last
    }
    public var pagerOffset: CGFloat { get { scroll?.pagerOffset ?? 0 } set { scrollState.pagerOffset = newValue } }
    public var pagerKeep: Int { get { scroll?.pagerKeep ?? -1 } set { scrollState.pagerKeep = newValue } }
    var pagerShown: Int { get { scroll?.pagerShown ?? -1 } set { scrollState.pagerShown = newValue } }
    package func adoptPager(selected: Int, keeping: Int) {
        (styleValue.value, pagerShown, pagerKeep) = (Double(selected), selected, keeping)
    }
    public func takePagerShift() -> CGFloat {
        defer { scroll?.pagerShift = 0 }
        return scroll?.pagerShift ?? 0
    }
    func setPagerShift(_ shift: CGFloat) { scrollState.pagerShift = shift }
    public func pageAttached(_ page: Element) -> Bool {
        let pages = layoutChildren
        let keep = pagerKeep
        return !pages.isEmpty && (pages[selectedPage] === page || pages.indices.contains(keep) && pages[keep] === page)
    }

    public let node: Int32
    public let kind: NodeKind
    private var storedHitFlags: UInt8 = 0
    private var storedPaintFlags: UInt8 = 0
    private var cachedLayoutParentKind: NodeKind??
    private var styleValue = Style()
    var storedStyle: Style { get { styleValue } set { styleValue = newValue } }
    @inlinable public var style: ElementStyle { ElementStyle(self) }
    @inline(__always) package func withStyle<R>(_ body: (borrowing Style) -> R) -> R { body(styleValue) }

    @inline(__always)
    func updateStyle(_ body: (inout Style) -> Void) {
        var s = Style()
        swap(&s, &styleValue)
        body(&s)
        swap(&s, &styleValue)
    }

    package func attach(to parent: Element) { self.parent = parent; parent.storedChildren.append(self) }
    var storedChildren: [Element] = []
    private var storedParent: UnownedElement?
    public internal(set) var children: [Element] {
        get { storedChildren }
        set {
            revise()
            storedChildren = newValue
        }
    }
    public internal(set) var parent: Element? { get { storedParent?.element } set { storedParent = newValue.map(UnownedElement.init) } }
    var storedKey: Value = .null
    var storedDirty: Dirty = [.created]
    private var storedBits: UInt8 = Element.touchedBit
    private var measuredRange = MeasureWidthRange.exact
    var storedStyleStamp: UInt32 = 0
    public internal(set) var key: Value {
        get { storedKey }
        set {
            var value = newValue
            swap(&value, &storedKey)
        }
    }
    public internal(set) var locals: [Value]
    static let touchedBit: UInt8 = 0x01
    static let renderedBit: UInt8 = 0x02
    static let measuredBit: UInt8 = 0x20
    static let widenedBit: UInt8 = 0x40
    static let walkStaticBit: UInt8 = 0x80

    @inline(__always)
    func bit(_ mask: UInt8) -> Bool { storedBits & mask != 0 }

    @inline(__always)
    func setBit(_ mask: UInt8, _ on: Bool) { if on { storedBits |= mask } else { storedBits &= ~mask } }

    static let directionRTL: UInt8 = 0x10
    static let directionMirrored: UInt8 = 0x20
    static let directionMask: UInt8 = 0x30
    var storedDirection: UInt8 { get { storedHitFlags & Element.directionMask } set { storedHitFlags = (storedHitFlags & ~Element.directionMask) | newValue } }
    public var rightToLeft: Bool { storedDirection & Element.directionRTL != 0 }
    public var mirroredInParent: Bool { storedDirection & Element.directionMirrored != 0 }
    public internal(set) var styleStamp: UInt32 {
        get { storedStyleStamp }
        set {
            revise()
            storedStyleStamp = newValue
            textMeasureWidth = .nan
        }
    }

    public var hitFlags: UInt8 { get { storedHitFlags } set { storedHitFlags = newValue } }

    private var storedFrame = CGRect.zero
    public internal(set) var frame: CGRect {
        get { storedFrame }
        set {
            if storedFrame.size != newValue.size {
                revise()
            } else if storedFrame.origin != newValue.origin {
                parent?.revise()
            }
            storedFrame = newValue
        }
    }
    func revise() {
        guard !isRevised else { return }
        isRevised = true
        var next = parent
        while let e = next, !e.isRevised {
            e.isRevised = true
            next = e.parent
        }
    }

    public func acceptRevision() { isRevised = false }

    private var measuredProposal = CGSize.zero
    private var measuredSize = CGSize.zero
    var storedProposal: CGSize { measuredProposal }
    var measured: CGSize { measuredSize }
    var widthRange: MeasureWidthRange { measuredRange }

    @inline(__always)
    func setMeasurement(_ proposal: CGSize, _ answer: CGSize, _ range: MeasureWidthRange) {
        measuredProposal = proposal
        measuredSize = answer
        measuredRange = range
        storedBits |= Element.measuredBit
    }

    var measuredFor: CGSize? {
        get { bit(Element.measuredBit) ? storedProposal : nil }
        set {
            if let p = newValue {
                measuredProposal = p
                storedBits |= Element.measuredBit
            } else {
                storedBits &= ~(Element.measuredBit | Element.widenedBit)
            }
            measuredRange = .exact
            textMeasureWidth = .nan
        }
    }
    public var awaitsMeasure: Bool { !bit(Element.measuredBit) }
    public var awaitsLayout: Bool { awaitsMeasure || needsLayout || subtreeNeedsLayout }
    public var textStamp: UInt32 { get { storedTextStamp } set { storedTextStamp = newValue } }
    var storedRenderObject: AnyObject?
    var storedTextLayout: AnyObject?
    public var dirty: Dirty { get { storedDirty } set { storedDirty = newValue } }
    public var uniformPaint: Bool { get { storedPaintKinds == Element.shaderPaint } set { storedPaintKinds = newValue ? Element.shaderPaint : Element.otherPaint } }
    public var backgroundPaint: Bool { storedPaintKinds == Element.backgroundPaint }
    public var textPaint: Bool { storedPaintKinds == Element.textPaint }
    static let revisedBit: UInt8 = 0x80
    static let invalidatedBit: UInt8 = 0x40
    static let paintMask = ~(revisedBit | invalidatedBit)
    var storedPaintKinds: UInt8 { get { storedPaintFlags & Element.paintMask } set { storedPaintFlags = storedPaintFlags & ~Element.paintMask | newValue } }
    var subtreeInvalidated: Bool {
        get { storedPaintFlags & Element.invalidatedBit != 0 }
        set { storedPaintFlags = newValue ? storedPaintFlags | Element.invalidatedBit : storedPaintFlags & ~Element.invalidatedBit }
    }
    public private(set) var isRevised: Bool {
        get { storedPaintFlags & Element.revisedBit != 0 }
        set { storedPaintFlags = newValue ? storedPaintFlags | Element.revisedBit : storedPaintFlags & ~Element.revisedBit }
    }
    static let shaderPaint: UInt8 = 1
    static let backgroundPaint: UInt8 = 2
    static let otherPaint: UInt8 = 4
    static let textPaint: UInt8 = 8
    public var touched: Bool { get { bit(Element.touchedBit) } set { setBit(Element.touchedBit, newValue) } }
    public var rendered: Bool { get { bit(Element.renderedBit) } set { setBit(Element.renderedBit, newValue) } }
    public var walkStatic: Bool { get { bit(Element.walkStaticBit) } set { setBit(Element.walkStaticBit, newValue) } }
    public var cullPlain: UInt16 { get { storedCullPlain & ~Element.flatKindsMask } set { storedCullPlain = newValue == 0 ? 0 : storedCullPlain & Element.flatKindsMask | newValue } }
    package var flatKinds: UInt8 { get { UInt8(storedCullPlain >> 14) } set { storedCullPlain = storedCullPlain & ~Element.flatKindsMask | UInt16(newValue & 3) << 14 } }
    public var renderObject: AnyObject? { get { storedRenderObject } set { storedRenderObject = newValue } }
    public var textLayout: AnyObject? { get { storedTextLayout } set { storedTextLayout = newValue } }

    init(node: Int32, kind: NodeKind, locals: [Value] = []) {
        self.node = node
        self.kind = kind
        self.locals = locals
    }

    var canReleaseStorage: Bool {
        renderObject == nil && storedChildren.allSatisfy(\.canReleaseStorage)
    }

    func releaseStorage(into spare: inout [Int32: [Element]]) {
        dropLayoutChildren()
        storedLink?.target = nil
        storedLink = nil
        scroll = nil
        cachedLayoutParentKind = nil
        storedParent = nil
        while var child = storedChildren.popLast() {
            child.parent = nil
            if isKnownUniquelyReferenced(&child) { child.releaseStorage(into: &spare) }
        }
        storedTextLayout = nil
        storedTextStamp = .max
        storedTextMeasureWidth = .nan
        storedFrame = .zero
        storedBits = Element.touchedBit
        storedHitFlags = 0
        storedPaintFlags = 0
        storedCullPlain = 0
        measuredProposal = .zero
        measuredSize = .zero
        measuredRange = .exact
        storedNeedsLayout = true
        storedSubtreeNeedsLayout = true
        storedDirty = [.created]
        storedKey = .null
        locals.removeAll()
        styleValue = Style()
        spare[node, default: []].append(self)
    }

    deinit {
        storedLink?.target = nil
        storedLink?.unplaced = []
        var i = 0
        while i < children.count {
            children[i].parent = nil
            i += 1
        }
    }

    fileprivate var storedLink: ElementLink?
    public var link: ElementLink {
        if let link = storedLink { return link }
        let link = ElementLink(self)
        storedLink = link
        return link
    }

    fileprivate(set) var cachedLayoutChildren: [Element]?
    func dropLayoutChildren() {
        cachedLayoutChildren = nil
        storedLink?.unplaced = []
    }

    func forgetLayoutChildren() {
        dropLayoutChildren()
        var next = parent
        while let e = next {
            e.dropLayoutChildren()
            if !e.kind.isTransparent { break }
            next = e.parent
        }
    }
    public var isLazy: Bool { lazyRows != nil }
    package var hasDynamicRows: Bool {
        guard let scroll else { return false }
        return scroll.lazyRows != nil || scroll.pinnedRow != nil || scroll.pinsHeaders
    }
    package var hasExtendedStyle: Bool { styleValue.rare != nil }
    public var rowHeightEstimate: CGFloat { estimatedRowHeight > 0 ? estimatedRowHeight : 44 }
    public var rowCount: Int { lazyRows?.count ?? 0 }

    public func invalidateSubtreeLayout() {
        if parent == nil { subtreeInvalidated = true }
        needsLayout = true
        subtreeNeedsLayout = true
        measuredFor = nil
        touched = true
        cullPlain = 0
        for c in children { c.invalidateSubtreeLayout() }
    }

    public func invalidateLayout() {
        var p: Element? = self
        needsLayout = true
        while let x = p {
            x.measuredFor = nil
            x.subtreeNeedsLayout = true
            x.touched = true
            x.cullPlain = 0
            p = x.parent
        }
    }

    public var layoutChildren: [Element] {
        if let c = cachedLayoutChildren { return c }
        if !storedChildren.contains(where: { $0.kind.isTransparent || $0.storedStyle.hidden }) {
            cachedLayoutChildren = storedChildren
            return storedChildren
        }
        var r: [Element] = [], unplaced: [Element] = []
        r.reserveCapacity(children.count)
        appendLayoutChildren(into: &r, unplaced: &unplaced)
        cachedLayoutChildren = r
        if !unplaced.isEmpty { link.unplaced = unplaced }
        return r
    }

    public var unplacedChildren: [Element] { storedLink?.unplaced ?? [] }

    private func appendLayoutChildren(into r: inout [Element], unplaced: inout [Element]) {
        for c in children {
            let hidden = c.storedStyle.hidden
            if !hidden, !c.kind.isTransparent {
                r.append(c)
                continue
            }
            unplaced.append(c)
            if !hidden { c.appendLayoutChildren(into: &r, unplaced: &unplaced) }
        }
    }

    public var chosenAlternative: Element? {
        guard kind == .fits else { return nil }
        let c = layoutChildren
        return fitsChoice < c.count ? c[fitsChoice] : nil
    }

    @inlinable public func hostsChosenAlternative(_ child: Element) -> Bool {
        if kind == .fits { return hostsFitsChoice(child) }
        if kind.isTransparent, layoutParentKind == .fits, let owner = layoutParent {
            return owner.hostsFitsChoice(child)
        }
        return true
    }

    @usableFromInline func hostsFitsChoice(_ child: Element) -> Bool {
        guard let chosen = chosenAlternative else { return false }
        if child === chosen { return true }
        return child.kind.isTransparent && child.layoutChildren.contains { $0 === chosen }
    }

    public func isShown(in root: Element) -> Bool {
        guard !style.hidden else { return false }
        var child = self
        while let next = child.parent {
            guard !next.style.hidden, next.hostsChosenAlternative(child) else { return false }
            child = next
        }
        return child === root
    }

    public var isInactiveAlternative: Bool {
        var child = self
        while let next = child.parent {
            guard next.hostsChosenAlternative(child) else { return true }
            child = next
        }
        return false
    }

    public var effectiveFont: FontSpec {
        var f = style.font
        var p = parent
        while let x = p {
            if x.storedStyle.fontSet { f = f.merged(with: x.storedStyle.font) }
            p = x.parent
        }
        return f
    }

    public var effectiveForeground: ColorRef? {
        var p: Element? = self
        while let x = p {
            if let c = x.storedStyle.foreground { return c }
            p = x.parent
        }
        return nil
    }

    var storedTextStamp: UInt32 = .max
    private var storedTextMeasureWidth: Float = .nan
    var textMeasureWidth: Float { get { storedTextMeasureWidth } set { storedTextMeasureWidth = newValue } }
    var storedCullPlain: UInt16 = 0
    private static let flatKindsMask: UInt16 = 0xC000
    private var storedNeedsLayout = true
    private var storedSubtreeNeedsLayout = true
    var needsLayout: Bool { get { storedNeedsLayout } set { storedNeedsLayout = newValue } }
    var subtreeNeedsLayout: Bool { get { storedSubtreeNeedsLayout } set { storedSubtreeNeedsLayout = newValue } }

    public var layoutParentKind: NodeKind? {
        if let k = cachedLayoutParentKind { return k }
        let k = layoutParent?.kind
        cachedLayoutParentKind = .some(k)
        return k
    }

    public var isInRow: Bool {
        switch layoutParent?.kind {
        case .hstack, .button, .hlist, .hscroll: return true
        default: return false
        }
    }

    public var insetsLayer: Bool {
        switch kind {
        case .divider, .image, .spinner, .svg, .media, .segments, .toggle, .progress, .colorPicker: return true
        case .slider: return !style.vertical && (style.lineWidth == nil || style.linear == .null)
        default: return false
        }
    }

    public var roundsLayer: Bool {
        switch kind {
        case .divider, .toggle, .colorPicker, .progress, .slider, .stepSlider, .radialProgress, .infiniteProgress, .voiceBlob, .pieChart, .fireTimer, .chart, .chartPreview, .chartLegend, .glassWave: return false
        default: return true
        }
    }

    @inline(__always)
    var alignCode: UInt8 {
        let c = storedStyle.alignCode
        if c != Style.alignUnparsed { return c }
        let parsed = Style.alignCode(storedStyle.align)
        storedStyle.cacheAlignCode(parsed)
        return parsed
    }

    @inline(__always)
    func alignment(axis: Int) -> Align {
        let c = alignCode
        return c == 0 ? .center : Align(rawValue: c >> (axis == 0 ? 0 : 2) & 3) ?? .center
    }

    public var layoutParent: Element? {
        var p = parent
        while let e = p, e.kind.isTransparent { p = e.parent }
        return p
    }

    public var needsLayer: Bool {
        switch kind {
        case .text, .image, .button, .toggle, .slider, .stepSlider, .media, .progress, .spinner, .scroll, .hscroll, .rect, .circle, .divider, .textField, .scene3D, .particles, .segments,
             .svg, .radialProgress, .infiniteProgress, .voiceBlob, .pieChart, .searchField, .tokenField, .fireTimer, .timePicker, .colorPicker, .codeField, .keyEntry, .chart,
             .chartPreview, .chartLegend, .glassWave:
            return true
        case .vstack, .hstack, .zstack, .list, .hlist, .grid, .wrap, .fits:
            return style.needsLayer
        case .spacer, .conditional, .forEach, .group, .bind:
            return false
        }
    }

    public var isInBusySubtree: Bool {
        var p: Element? = self
        while let e = p {
            if e.storedStyle.busy { return true }
            p = e.parent
        }
        return false
    }

    public func forEachDescendant(_ body: (Element) -> Void) {
        for c in children {
            body(c)
            c.forEachDescendant(body)
        }
    }

    package func forEachInSubtree(_ body: (Element) -> Void) {
        body(self)
        forEachDescendant(body)
    }

    package func descendant(id: String) -> Element? {
        for child in children {
            if child.style.id == id { return child }
            if let found = child.descendant(id: id) { return found }
        }
        return nil
    }

    package func touchToRoot() {
        var next: Element? = self
        while let e = next {
            e.touched = true
            next = e.parent
        }
    }

    public var subtreeCount: Int {
        var n = 1
        for c in children { n += c.subtreeCount }
        return n
    }
}

public extension LoomRuntimeDelegate {
    var loomCallOrigin: AnyObject { self }
}

public protocol LoomRuntimeDelegate: AnyObject {
    var loomCallOrigin: AnyObject { get }
    func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value])
    func loomRuntimeNeedsFlush(_ runtime: LoomRustSession)
    func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession)
}

package struct LoomLazyRowMove {
    package let list: Element
    package let key: Value
    package let row: Element?
    package let oldOffset: CGFloat
    var oldIndex: Int? = nil
}

public struct UpdateResult {
    public var changed: [Element] = []
    public var removed: [Element] = []
    public var formerChildren: [(parent: Element, children: [Element])] = []
    public var realizedRows: [Element] = []
    public var needsLayout = false
    public var animation: Double = 0
    public var animationCurve: LoomCurve?
    package var lazyRowMoves: [LoomLazyRowMove] = []
    package var changesChildren = false
    package var movedRows: Set<ObjectIdentifier> { Set(lazyRowMoves.compactMap { $0.row.map(ObjectIdentifier.init) }) }
}

public final class LoomGeometryTarget {
    public weak var element: Element?
    public var published: Value = .null
    public var previous: Value = .null
    public var previousAt: Double = 0

    init(_ element: Element) {
        self.element = element
    }
}
