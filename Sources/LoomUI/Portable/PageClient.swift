import Foundation
import LoomCore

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
    func redactor() -> LoomRedactor { runtime.redactor() }
    func measurePage(in size: CGSize) -> CGSize { layoutEngine.size(runtime.root, size) }
    func layoutPage(in size: CGSize) -> CGSize {
        layoutEngine.layout(runtime.root, in: size)
        return runtime.root.frame.size
    }
    @discardableResult func dispatchTap(on element: Element, arguments: [Value] = [], directInput: Bool = false) -> Bool {
        guard let action = element.style.onTap else { return false }
        runtime.perform(action: action, on: element, arguments: arguments, directInput: directInput)
        return true
    }
    private func pageElement(id: String) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive { return page.inputField(id: id) ?? element(id: id, within: runtime.root) }
        #endif
        return element(id: id)
    }
    func attachmentLayer(id: String) -> LoomPlatformLayer? { pageElement(id: id).flatMap(attachmentLayer(for:)) }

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

    func pageRect(id: String) -> CGRect? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive, rustDeferredLayout {
            return page.frame(of: id).map(viewRect(fromProjection:)) ?? page.inputField(id: id).map(rect(of:))
        }
        #endif
        return frame(ofElement: id)
    }

    func rowBounds(id: String, in scroll: any LoomScrollMetrics) -> (top: CGFloat, height: CGFloat)? {
        #if os(macOS) && !LOOM_PORTABLE
        if rustPage?.isLive == true, let viewport = scroll as? Element {
            return pageRect(id: id).map { ($0.minY - rect(of: viewport).minY + scroll.scrollOffset.y, $0.height) }
        }
        #endif
        guard let row = element(id: id), let bottom = row.bottom(in: scroll) else { return nil }
        return (bottom - row.frame.height, row.frame.height)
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
    public func tap(directInput: Bool) { view.dispatchTap(on: item, directInput: directInput) }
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
    public var animatedOffset: CGFloat? { view.animatedScrollOffset(of: item) }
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
        let drawn = view.rustPage?.isLive == true ? view.rustPage?.layers(of: [item])[identity] ?? [] : Renderer.topLayers(item)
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
    public var isRendered: Bool { view.isRendered(item) }
    public var frame: CGRect { view.absoluteFrame(item) }
    public var rect: CGRect { view.rect(of: item) }
    public var nativeView: LoomPlatformView? { view.nativeView(for: item) }
}

public extension LoomView {
    func rect(of place: LoomPlacement) -> CGRect { rect(of: place.item) }
    func pointerHit(at point: CGPoint, limit: Int) -> (frame: CGRect, coverage: CGFloat, layer: LoomPlatformLayer?)? {
        func accepts(_ item: Element) -> Bool {
            let style = item.style
            return !style.disabled && (item.kind == .button || style.onTap != nil || style.onLongPress != nil ||
                style.onDoubleTap != nil || style.onDrag != nil || style.onHover != nil || style.onPress != nil)
        }
        guard let hit = deepestElement(at: point, where: accepts) else { return nil }
        let area = RenderedInspection.elements(in: runtime.root, limit: limit, where: accepts).reduce(CGFloat(0)) { total, item in
            let rect = renderedFrame(item)
            return total + max(0, rect.width) * max(0, rect.height)
        }
        return (renderedFrame(hit), area, attachmentLayer(for: hit))
    }
    func imagePlacement(prefix: String) -> LoomPlacement? {
        var found: LoomPlacement?
        forEachDescendant { item in
            if found == nil, item.kind == .image, item.style.image.hasPrefix(prefix) { found = LoomPlacement(view: self, item: item) }
        }
        return found
    }
    @_spi(LoomTools) func automationPlacement(_ query: String, tappable: Bool = false) -> LoomPlacement? {
        let match = tappable ? findTappable(query) : pageElement(id: query)
        return match.map { LoomPlacement(view: self, item: $0) }
    }
    @_spi(LoomTools) func tap(_ place: LoomPlacement) { if place.view === self { tap(place.item) } }
    @_spi(LoomTools) func automationType(_ input: String, into place: LoomPlacement) -> Bool {
        place.view === self && automationType(input, into: place.item)
    }
    func flushPageIfNeeded() { if hasPendingUpdate { updateNow() } }
    var pageViewport: LoomPlacement? { firstScroll().map(placement(of:)) }
    func scrollPlacement(id: String) -> LoomPlacement? { scrollElement(id: id).map(placement(of:)) }
    func placement(of item: Element) -> LoomPlacement { LoomPlacement(view: self, item: item) }
    func placement(id: String, inScroll scroll: String) -> LoomPlacement? {
        scrollElement(id: scroll).flatMap { element(id: id, within: $0) }.map(placement(of:))
    }
    func placement(id: String) -> LoomPlacement? { pageElement(id: id).map(placement(of:)) }
    func placements(_ ids: Set<String>) -> [String: LoomPlacement] {
        var found: [String: LoomPlacement] = [:]
        guard !ids.isEmpty else { return found }
        forEachDescendant { item in
            let id = item.style.id
            if !id.isEmpty, ids.contains(id), found[id] == nil { found[id] = LoomPlacement(view: self, item: item) }
        }
        return found
    }
}

public protocol LoomListHost: AnyObject {
    var root: LoomView { get }
    func rowLocation(key: Int) -> (index: Int, count: Int, id: String)?
}

public extension LoomListHost {
    var scrollElement: Element? { root.firstScroll() }
    func realizedRowRect(key: Int) -> CGRect? {
        #if os(macOS) && !LOOM_PORTABLE
        if root.rustPage?.isLive == true { return rowLocation(key: key).flatMap { root.pageRect(id: $0.id) } }
        #endif
        return realizedRowElement(key: key).map(root.rect(of:))
    }
    func realizedRowElement(key: Int) -> Element? {
        guard let list = root.pageLists.first, let rows = list.lazyRows, let location = rowLocation(key: key) else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        if root.showsRustRows { return root.rowElement(id: location.id, index: location.index) }
        #endif
        let row = rows.count == location.count && rows.indices.contains(location.index) ? rows[location.index] : list.children.first { root.rowKey(of: $0) == .int(key) }
        guard let target = row?.leadingChild(id: location.id), root.isRendered(target) else { return nil }
        return target
    }
    func realizedRows<T>(_ items: ArraySlice<T>, id: KeyPath<T, AnyHashable>, key: (T) -> Int?) -> [AnyHashable: Element] {
        items.reduce(into: [:]) { rows, item in rows[item[keyPath: id]] = key(item).flatMap(realizedRowElement(key:)) }
    }
}

public extension Element {
    func leadingChild(id: String) -> Element? {
        sequence(first: self, next: { $0.children.first }).lazy.prefix(6).first { $0.style.id == id }
    }
}

public struct LoomListLayout {
    fileprivate let view: LoomView, list: Element
    public var originY: CGFloat { list.layoutParent?.frame.minY ?? 0 }
    public var rowOffsets: [CGFloat] { list.rowOffsets }
    public var rowHeightList: [CGFloat] { list.rowHeightList }
    public var count: Int? { list.lazyRows?.count }
    public func index(of key: Value, hint: Int? = nil) -> Int? { view.rowIndex(of: key, in: list, hint: hint) }
    public func row(at index: Int) -> LoomPlacement? {
        list.lazyRows.flatMap { $0.indices.contains(index) ? $0[index] : nil }.map(view.placement(of:))
    }
}

public extension LoomView {
    func listLayout(in scroll: any LoomScrollMetrics) -> LoomListLayout? {
        pageLists.first { sequence(first: $0, next: \.layoutParent).dropFirst().contains { $0 === scroll } }
            .map { LoomListLayout(view: self, list: $0) }
    }
}
