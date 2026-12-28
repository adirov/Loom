import Foundation
import LoomBridge
import LoomCore

extension LoomBridgeObject {
    func pageRect(_ id: String, _ skipHidden: Bool, _ layoutOnly: Bool, slide: (Value, Double) = (.null, 0)) -> CGRect? {
        readFrame(layoutOnly ? [.string("frame"), .string(id)] : [.string("rect"), .string(id), .bool(skipHidden), slide.0, .double(slide.1)])
    }
    func readFrame(_ request: [Value]) -> CGRect? {
        guard var reply = observe(request), let frame = reply.rect(), reply.isAtEnd else { return nil }
        return frame
    }
}

extension LoomRuntime {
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

public extension LoomDocumentHost {
    var pageSession: any LoomStateSession { runtime }
    func value(of name: String) -> Value? { pageSession.value(of: name) }
    func listCount(of name: String) -> Int? { runtime.listCount(of: name) }
    func set(_ name: String, _ value: Value) { pageSession.set(name, value) }
    func set(_ name: String, _ value: Value, animation: Double) { runtime.set(name, value, animation: animation) }
    @discardableResult func dispatch(_ name: String, _ arguments: [Value] = [], directInput: Bool = false) -> Bool {
        pageSession.handle(name, arguments, directInput: directInput)
    }
}

public extension LoomView {
    var pageRightToLeft: Bool { layoutEngine.rightToLeft }
    func redactor() -> LoomRedactor { runtime.redactor() }
    func measurePage(in size: CGSize) -> CGSize { layoutEngine.proposedSize(runtime, size) }
    func layoutPage(in size: CGSize) -> CGSize {
        #if LOOM_PORTABLE
        _ = layoutEngine.placePage(runtime, in: size)
        #else
        syncRustPage(.update)
        _ = rustPage?.adoptOpeningFrames()
        #endif
        return runtime.root.frame.size
    }
    @discardableResult func dispatchTap(on element: Element, arguments: [Value] = [], directInput: Bool = false) -> Bool {
        guard let action = element.style.onTap else { return false }
        runtime.perform(action: action, on: element, arguments: arguments, directInput: directInput)
        return true
    }
    internal func pageElement(id: String) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page.inputField(id: id) ?? renderer.controls.values.first { $0.style.id == id } ?? element(id: id, within: runtime.root) }
        #endif
        return element(id: id)
    }
    func clearTextSelection(inID id: String) { if let item = pageElement(id: id) { clearTextSelection(in: item) } }
    @discardableResult func setTextSelection(id: String, _ range: NSRange) -> Bool {
        guard let item = pageElement(id: id) else { return false }
        setTextSelection(item, range)
        return true
    }
    func shownOpacity(id: String) -> Double? {
        #if os(macOS) && !LOOM_PORTABLE
        if rustPage?.isLive == true {
            if let layer = attachmentLayer(id: id) { return Double(layer.presentation()?.opacity ?? layer.opacity) }
            return visualStyle(ofElement: id).map { Double($0.opacity) }
        }
        #endif
        return pageElement(id: id).flatMap(shownOpacity(of:))
    }
    func attachmentLayer(id: String) -> LoomPlatformLayer? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive {
            let layers = page.layers(id: id)
            return layers.count == 1 ? layers.first : nil
        }
        #endif
        return pageElement(id: id).flatMap(attachmentLayer(for:))
    }

    func attachmentLayer(for element: Element) -> LoomPlatformLayer? {
        #if os(macOS) && !LOOM_PORTABLE
        if let rustPage, rustPage.isLive {
            if let pinned = rustPage.pinnedLayer(of: element) { return pinned }
            guard let layers = rustPage.layers(of: [element])[ObjectIdentifier(element)], layers.count == 1 else { return nil }
            return layers.first
        }
        #endif
        return layer(of: element)
    }

    func pageRect(id: String, skipHidden: Bool = false) -> CGRect? { pageRect(id, skipHidden: skipHidden, layoutOnly: false) }
    internal func pageRect(_ id: String, skipHidden: Bool, layoutOnly: Bool) -> CGRect? {
        guard !id.isEmpty else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        guard let page = rustPage, page.isLive else { return nil }
        return (layoutOnly ? page.frame(of: id) : page.rect(of: id, skipHidden: skipHidden)).map(viewRect(fromProjection:))
        #else
        return presentedPage?.pageRect(id, skipHidden, layoutOnly)
        #endif
    }

    func hasDrawing(in element: Element) -> Bool {
        #if os(macOS) && !LOOM_PORTABLE
        if let rustPage, rustPage.isLive { return rustPage.layers(of: [element])[ObjectIdentifier(element)]?.isEmpty == false }
        #endif
        return element.appKitLayer != nil || element.children.contains(where: hasDrawing(in:))
    }
}

public extension LoomLayerHost {
    func attachmentLayer(id: String) -> LoomHostLayer? { element(id: id)?.appKitLayer }
}

public protocol LoomScrollMetrics: AnyObject {
    var frame: CGRect { get }
    var contentSize: CGSize { get }
    var scrollOffset: CGPoint { get }
    var contentInsetTop: CGFloat { get }
    var contentInsetBottom: CGFloat { get }
}

extension Element: LoomScrollMetrics {}

public protocol LoomPageTarget: AnyObject {
    func placement(in view: LoomView) -> LoomPlacement
    var canMoveRow: Bool { get }
}

extension Element: LoomPageTarget {
    public func placement(in view: LoomView) -> LoomPlacement { view.placement(of: self) }
    public var canMoveRow: Bool { reorderableRow?.row.isMovableRow == true }
}

public protocol LoomScrollingPlugin: LoomViewPlugin {}
public extension LoomScrollingPlugin {
    func didScroll(_ view: LoomView, _ scroll: Element) { didRender(view) }
}

public struct LoomPlacement {
    public let view: LoomView
    fileprivate let item: Element
    public var target: any LoomPageTarget { item }
    public var key: Value { item.key }
    public var renderedFrame: CGRect { view.renderedFrame(item) }
    public var isScroll: Bool { item.kind.isScroll }
    public var kind: NodeKind { item.kind }
    public var searchField: LoomSearchField? { view.searchField(for: item) }
    public func tokenRect(_ token: Int64) -> CGRect? { view.tokenRect(item, token: token) }
    public func setTextSelection(_ range: NSRange) { view.setTextSelection(item, range) }
    public func dispatchLink(_ link: String, directInput: Bool) -> Bool { view.dispatchLink(link, on: item, directInput: directInput) }
    public var isActive: Bool {
        guard !isHidden, opacity > 0 else { return false }
        guard let parent = item.parent else { return view.isPageRoot(item) }
        return parent.hostsChosenAlternative(item) && parent.children.contains { $0 === item }
    }
    public func backing(withHosted: Bool = false) -> LoomElementBacking { LoomElementBacking(item, in: view, withHosted: withHosted) }
    public func matchingTargets(inAncestor id: String, where matches: (String) -> Bool) -> [any LoomPageTarget] {
        guard let row = sequence(first: item, next: \.parent).first(where: { $0.style.id == id }) else {
            return RenderedInspection.elements(in: view.runtime.root, limit: 256) { matches($0.style.id) }
        }
        return RenderedInspection.elements(in: row, limit: .max) { matches($0.style.id) }.reversed()
    }
    public var tapAction: Int32? { item.style.onTap }
    public var longPressAction: Int32? { item.style.disabled ? nil : item.style.onLongPress }
    public var holdDelay: Double? { LoomPointerPress.holdDelay(of: item) }
    @discardableResult public func tap(arguments: [Value] = [], directInput: Bool) -> Bool { view.dispatchTap(on: item, arguments: arguments, directInput: directInput) }
    public func longPress(directInput: Bool) { view.dispatchLongPress(on: item, directInput: directInput) }
    public func scrollWheel(_ event: LoomInputEvent) {
        #if os(macOS) && !LOOM_PORTABLE
        if let event = event as? LoomPlatformEvent { view.scrollWheel(with: event, scrolling: item) }
        #else
        let shown = rect.intersection(view.bounds)
        guard view.shouldScroll?(event) != false, !shown.isEmpty else { return }
        let point = view.convert(event.locationInWindow, from: nil)
        if view.surface.scroll(event, at: shown.contains(point) ? point : CGPoint(x: shown.midX, y: shown.midY)) { view.updateIfPending() }
        #endif
    }
    public func autoscroll(with event: LoomInputEvent) { view.autoscroll(item, with: event) }
    public func scroll(to y: CGFloat, animated: Bool = false) { view.scroll(item, toOffset: y, animated: animated) }
    public func shiftY(by offset: CGFloat) { view.scroll(item, by: offset) }
    public var isLifted: Bool { view.isLifted(item) }
    @discardableResult public func pressScale(on: Bool) -> Bool { view.pressScale(item, on: on) }
    public func descendant(id: String) -> LoomPlacement? { item.descendant(id: id).map(view.placement(of:)) }
    public func pressable(at point: CGPoint) -> LoomPlacement? {
        var hit: LoomPlacement?
        item.forEachDescendant { if $0.style.pressScale != 1, view.isRendered($0), view.rect(of: $0).contains(point) { hit = view.placement(of: $0) } }
        return hit
    }
    public func forEachDescendant(_ visit: (LoomPlacement) -> Void) { item.forEachDescendant { visit(view.placement(of: $0)) } }
    public var isGliding: Bool { view.isGliding(item) }
    public var visualOffset: CGPoint { view.visualScrollOffset(of: item) }
    public func stopGlide() { view.scrollByUser(item, by: 0) }
    public func hold(_ position: LoomView.LoomScrollPosition) -> () -> Void {
        view.setScrollPosition(position, in: item, updateImmediately: true)
        return { [weak view, weak item] in
            if let item { view?.setScrollPosition(nil, in: item, updateImmediately: false) }
        }
    }
    public var identity: ObjectIdentifier { ObjectIdentifier(item) }
    public var visibleChildren: [LoomPlacement] {
        item.layoutChildren.compactMap { $0.style.hidden ? nil : LoomPlacement(view: view, item: $0) }
    }
    public func descendants() -> [ObjectIdentifier: LoomPlacement] {
        var result: [ObjectIdentifier: LoomPlacement] = [:]
        item.forEachDescendant { result[ObjectIdentifier($0)] = LoomPlacement(view: view, item: $0) }
        return result
    }
    #if os(macOS) && !LOOM_PORTABLE
    public var motionLayers: [(LoomPlatformLayer, CGFloat)] {
        let drawn = view.rustPage?.isLive == true ? view.rustPage?.layers(of: [item])[identity] ?? [] : LoomLayerOrder.topLayers(item)
        var layers: [(LoomPlatformLayer, CGFloat)] = drawn.compactMap { $0.superlayer == nil ? nil : ($0, 1) }
        for (id, control) in view.natives {
            guard let node = view.renderer.controls[id], node === item || node.isDescendant(of: item), let layer = control.view.layer else { continue }
            layers.append((layer, control.view.superview?.isFlipped == true ? 1 : -1))
        }
        return layers
    }
    #endif
    public var parent: LoomPlacement? { item.parent.map { LoomPlacement(view: view, item: $0) } }
    public var isHidden: Bool { item.style.hidden }
    public var opacity: CGFloat { item.style.opacity }
    public var clips: Bool { item.style.clip }
    public var scrolls: Bool { item.kind.isScroll || item.kind == .list || item.kind == .hlist || item.isLazy }
    public var isTransformed: Bool {
        let style = item.style
        return style.scale != 1 || style.scaleX != 1 || style.scaleY != 1 || style.rotation != 0 ||
            style.offsetX != 0 || style.offsetY != 0 || style.transform != .null
    }
    public var id: String { item.style.id }
    public var rowKey: Value? { view.rowKey(of: item) }
    public var isLeaf: Bool { item.children.isEmpty }
    public var metrics: any LoomScrollMetrics { item }
    public func shiftX(by offset: CGFloat) { view.scroll(item, byX: offset) }
    public func invalidateIfUndrawn() -> Bool {
        guard !view.hasDrawing(in: item) else { return false }
        item.invalidateLayout()
        return true
    }
    public var image: String { item.style.image }
    public var text: String { item.style.text }
    public var attachment: LoomPlatformLayer? { view.attachmentLayer(for: item) }
    public func firstBaseline(in system: TextSystem) -> CGFloat? { system.firstBaseline(item) }
    public var isTextField: Bool { item.kind == .textField }
    @_spi(LoomTools) public func automationTap() -> Bool { view.automationTap(item) }
    @_spi(LoomTools) public var automationVisible: Bool { view.automationVisible(item) }
    public var isRendered: Bool { view.isRendered(item) }
    public var frame: CGRect { view.absoluteFrame(item) }
    public var rect: CGRect { view.rect(of: item) }
    public var nativeView: LoomPlatformView? { view.nativeView(for: item) }
}

public extension LoomView {
    func rect(of place: LoomPlacement) -> CGRect { rect(of: place.item) }
    typealias DisplayedPart = (identity: UInt64, frame: CGRect, visible: CGRect, movable: Bool)
    #if os(macOS) && !LOOM_PORTABLE
    var showsRustRows: Bool { LoomRustPage.isOn && rustPage?.isLive == true }
    func attachmentLayers(id: String) -> [LoomPlatformLayer] { rustPage?.layers(id: id) ?? [] }
    private func part(_ query: String, _ id: String) -> LoomRustReader? { rustPage?.answer([.string(query), .string(id)], geometry: true, allowsPending: true, awake: true) }
    #else
    var showsRustRows: Bool { presentedPage != nil }
    func attachmentLayers(id: String) -> [LoomPlatformLayer] { attachmentLayer(id: id).map { [$0] } ?? [] }
    private func part(_ query: String, _ id: String) -> LoomRustReader? { presentedPage?.observe([.string(query), .string(id)]) }
    #endif
    func displayedPart(id: String) -> DisplayedPart? {
        guard var r = part("surface", id), let key = r.integer(8), let frame = r.rect(), let visible = r.rect(), let movable = r.byte() else { return nil }
        return (key, viewRect(fromProjection: frame), viewRect(fromProjection: visible), movable != 0)
    }
    func namedParts(in id: String) -> [String] {
        guard var r = part("namedParts", id) else { return [] }
        var ids: [String] = []
        while !r.isAtEnd, let name = r.text() { ids.append(name) }
        return ids
    }
    func pressHit(at point: CGPoint) -> (identity: AnyHashable, target: Element)? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page.pressHit(point) }
        #endif
        return interactiveElement(at: point).map { (ObjectIdentifier($0), $0) }
    }
    func hitID(at point: CGPoint, where matches: (String) -> Bool) -> String? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive {
            guard var reply = page.hits("hitIDs", at: point) else { return nil }
            while let id = reply.text() { if matches(id) { return id } }
            return nil
        }
        #endif
        return deepestElement(at: point) { !$0.style.id.isEmpty && matches($0.style.id) }?.style.id
    }
    func hitsDrag(at point: CGPoint) -> Bool {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page.hits("hitDrag", at: point)?.firstFlag == true }
        #endif
        return deepestElement(at: point) { $0.style.onDrag != nil } != nil
    }
    func hitsHorizontalScroll(at point: CGPoint) -> Bool {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page.hits("hitStrip", at: point)?.firstFlag == true }
        #endif
        return deepestElement(at: point) { $0.kind == .hscroll && !$0.style.pager && $0.contentSize.width > $0.frame.width + 1 } != nil
    }
    func pressTarget(at point: CGPoint, includingTaps: Bool = false) -> (style: ElementStyle, layer: LoomPlatformLayer?)? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page.pressTarget(at: point, includingTaps: includingTaps) }
        #endif
        let target = deepestElement(at: point) { !$0.style.disabled && ($0.style.onPress != nil || includingTaps && $0.style.onTap != nil) }
        return target.map { ($0.style, attachmentLayer(for: $0)) }
    }
    @_spi(LoomTools) func tap(_ place: LoomPlacement) { if place.view === self { tap(place.item) } }
    @_spi(LoomTools) func automationType(_ input: String, into place: LoomPlacement) -> Bool {
        place.view === self && automationType(input, into: place.item)
    }
    func placement(of item: Element) -> LoomPlacement { LoomPlacement(view: self, item: item) }
    func placement(id: String, inScroll scroll: String) -> LoomPlacement? {
        scrollElement(id: scroll).flatMap { element(id: id, within: $0) }.map(placement(of:))
    }
    func placement(id: String) -> LoomPlacement? { pageElement(id: id).map(placement(of:)) }
    func placements(_ ids: Set<String>) -> [String: LoomPlacement] {
        var found: [String: LoomPlacement] = [:]
        func collect(_ item: Element) {
            guard found.count < ids.count else { return }
            let id = item.style.id
            if !id.isEmpty, ids.contains(id), found[id] == nil { found[id] = placement(of: item) }
            for child in item.children where item.hostsChosenAlternative(child) { collect(child) }
        }
        collect(runtime.root)
        return found
    }
}

public protocol LoomListHost: AnyObject {
    var root: LoomView { get }
    func rowLocation(key: Int) -> (index: Int, count: Int, id: String)?
}

public extension LoomListHost {
    var scrollElement: Element? { root.firstScroll() }
    func realizedRowRect(key: Int) -> CGRect? { rowLocation(key: key).flatMap { root.rowPart(key: .int(key), id: $0.id)?.frame } }
    func realizedRowElement(key: Int, forMotion: Bool = false) -> Element? {
        guard let location = rowLocation(key: key) else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        if root.showsRustRows { return forMotion ? root.rustPage?.motionRow(location.id) : root.rowElement(id: location.id, index: location.index) }
        #endif
        guard let list = root.pageLists.first, let rows = list.lazyRows else { return nil }
        let row = rows.count == location.count && rows.indices.contains(location.index) ? rows[location.index] : list.children.first { root.rowKey(of: $0) == .int(key) }
        guard let target = row?.leadingChild(id: location.id), root.isRendered(target) else { return nil }
        return target
    }
    func realizedRowPart(key: Int, last: Bool = false, matching matches: (Element) -> Bool) -> Element? {
        guard let row = realizedRowElement(key: key) else { return nil }
        return withExtendedLifetime(row) {
            var part: Element?
            row.forEachDescendant { if (last || part == nil) && matches($0) { part = $0 } }
            #if os(macOS) && !LOOM_PORTABLE
            if let part, root.showsRustRows {
                part.renderObject = LoomRustPage.BorrowedLayer(row, part: part)
                part.adoptSlot(root.drawnFrameInRoot(part), under: nil)
            }
            #endif
            return part
        }
    }
    func realizedRows<T>(_ items: ArraySlice<T>, id: KeyPath<T, AnyHashable>, key: (T) -> Int?) -> [AnyHashable: Element] {
        items.reduce(into: [:]) { rows, item in rows[item[keyPath: id]] = key(item).flatMap { realizedRowElement(key: $0, forMotion: true) } }
    }
}

public extension Element {
    func leadingChild(id: String) -> Element? {
        sequence(first: self, next: { $0.children.first }).lazy.prefix(6).first { $0.style.id == id }
    }
}

public struct LoomRenderedRow {
    let node: Int32
    public let index: Int, key: Value, rect: CGRect
}

public struct LoomListLayout {
    fileprivate let view: LoomView, list: Element?, pins: LoomPinRows?
    public var originY: CGFloat { pins?.origin ?? list?.layoutParent?.frame.minY ?? 0 }
    public func verticalOrigin(in scroll: any LoomScrollMetrics) -> CGFloat? {
        if let pins { return pins.origin }
        guard let list, list.offsetsLaidOut, let place = list.verticalListPlace, place.scroll === scroll else { return nil }
        return place.top
    }
    public var rowOffsets: [CGFloat] { pins?.offsets ?? list?.rowOffsets ?? [] }
    public var rowHeightList: [CGFloat] { pins?.heights ?? list?.rowHeightList ?? [] }
    public var count: Int? { pins?.offsets.count ?? list?.lazyRows?.count }
    public func index(of key: Value, hint: Int? = nil) -> Int? {
        if let pins { return pins.index(of: key) }
        return list.flatMap { view.rowIndex(of: key, in: $0, hint: hint) }
    }
    public func row(at index: Int) -> LoomPlacement? {
        list?.lazyRows.flatMap { $0.indices.contains(index) ? $0[index] : nil }.map(view.placement(of:))
    }
    public var displayedKeys: [Int: Value] {
        guard pins != nil, let list else { return [:] }
        var keys: [Int: Value] = [:]
        for row in view.renderedRows() where row.node == list.node { keys[row.index] = row.key }
        return keys
    }
}

public extension LoomView {
    func listLayout(in scroll: any LoomScrollMetrics) -> LoomListLayout? {
        let list = pageLists.first { sequence(first: $0, next: \.layoutParent).dropFirst().contains { $0 === scroll } }
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, let scroll = scroll as? Element, let pins = rustPage?.pinRows(scroll) {
            return LoomListLayout(view: self, list: list, pins: pins)
        }
        #endif
        return list.map { LoomListLayout(view: self, list: $0, pins: nil) }
    }
    internal var presentedPage: LoomBridgeObject? { (runtime.pageSession ?? layoutEngine.hostedSession)?.handle }
    #if LOOM_PORTABLE
    internal func projectedPoint(fromView point: CGPoint) -> CGPoint { point }
    internal func projectedRect(fromView rect: CGRect) -> CGRect { rect }
    internal func viewRect(fromProjection rect: CGRect) -> CGRect { rect }
    internal var pageSlide: (Value, Double) { (.null, 0) }
    #else
    internal var pageSlide: (Value, Double) { rustPage?.liveSlide() ?? (.null, 0) }
    #endif

    func rowPart(key: Value, id: String, within scope: String? = nil) -> (frame: CGRect, visible: CGRect)? {
        let slide = pageSlide
        guard var reader = presentedPage?.observe([.string("motionRow"), scope.map(Value.string) ?? .null, key, .string(id), slide.0, .double(slide.1)]),
              reader.integer(8) != nil, let frame = reader.rect(), let visible = reader.rect(), reader.isAtEnd else { return nil }
        return (viewRect(fromProjection: frame), viewRect(fromProjection: visible))
    }

    func revealRow(_ key: String, topInset: CGFloat, direction: Int? = nil, previous: String? = nil) {
        guard var reader = presentedPage?.observe([.string("keyboardRow"), .string(key), .double(topInset), direction.map(Value.int) ?? .null, previous.map(Value.string) ?? .null]),
              let y = reader.double(), reader.isAtEnd, let owner = firstScroll() else { return }
        scroll(owner, toOffset: y, animated: false)
    }

    func renderedRows(presentation: Bool = false) -> [LoomRenderedRow] { rows(nil, presentation, []) }
    func visibleRows(within scope: String? = nil) -> [LoomRenderedRow] {
        let r = projectedRect(fromView: visibleRect)
        return rows(scope, true, [.double(r.minX), .double(r.minY), .double(r.width), .double(r.height), .double(scrollerInsets.top)])
    }
    func renderedRow(at point: CGPoint, within scope: String? = nil) -> LoomRenderedRow? {
        let p = projectedPoint(fromView: point)
        return rows(scope, true, [.double(p.x), .double(p.y)]).first
    }
    private func rows(_ scope: String?, _ presentation: Bool, _ filter: [Value]) -> [LoomRenderedRow] {
        let slide = presentation ? pageSlide : (.null, 0)
        guard var reader = presentedPage?.observe([.string("renderedRows"), scope.map(Value.string) ?? .null, slide.0, .double(slide.1)] + filter) else { return [] }
        var rows: [LoomRenderedRow] = []
        while !reader.isAtEnd {
            guard let node = reader.count().flatMap(Int32.init(exactly:)), let index = reader.count(), let key = reader.value(), let rect = reader.rect() else { return [] }
            rows.append(LoomRenderedRow(node: node, index: index, key: key, rect: viewRect(fromProjection: rect)))
        }
        return rows
    }
}
