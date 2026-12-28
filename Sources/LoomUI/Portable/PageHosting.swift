import Foundation
import LoomCore

public extension LoomView {
    var statePublisher: (String, Value) -> Void { pageSession.publish }
    var pageDocument: Document { runtime.document }
    var pageEnvironment: LoomEnvironment? { runtime.environment }
    var pageLibraries: LoomLibraries? { runtime.libraries }
    var secretSlotNames: Set<String> { runtime.secretSlotNames }
    var isHandlingDirectInput: Bool { runtime.isHandlingDirectInput }
    var userActionUptime: Double { runtime.userActionUptime }
    var pageError: String? { runtime.lastActionError }
    var limitExceeded: String? { pageSession.exceeded }
    var elementCount: Int { pageSession.liveElements }
    var pendingAwaitCount: Int { runtime.pendingAwaitCount }
    var defaultAwaitTimeout: Double {
        get { runtime.defaultAwaitTimeout }
        set { runtime.defaultAwaitTimeout = newValue }
    }
    func inheritEnvironment(from source: LoomView) {
        runtime.environment = source.pageEnvironment
        runtime.refreshEnvironment()
    }
    func stopSources() { pageSession.stopSources() }
    func cancelScheduledActions() { pageSession.cancelScheduledActions() }
    func animateNextUpdate(_ duration: Double, curve: LoomCurve?) { runtime.animateNextFlush(duration, curve: curve) }
    func flushState() { _ = runtime.flush() }
    func forEachDescendant(_ body: (Element) -> Void) { runtime.root.forEachDescendant(body) }
    func element(atPath path: String) -> Element? {
        guard var node = runtime.root else { return nil }
        for part in path.split(separator: ".").dropFirst() {
            guard let index = Int(part), node.children.indices.contains(index) else { return nil }
            node = node.children[index]
        }
        return node
    }
    func nextFocus(forward: Bool, from matches: (Element) -> Bool) -> Element? {
        guard LoomDocumentModal.allowsKeys(self) else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        return rustPage?.nextFocus(forward: forward, from: matches)
        #else
        guard let current = pageSlots.mounts.first(where: { matches($0.value.element) })?.key,
              let next = nextTab(forward, .int(Int(truncatingIfNeeded: current))) else { return nil }
        if let mount = pageSlots.mounts[next.id] { return mount.element }
        guard var item = presentedPage?.observe([.string("inputTarget"), .int(next.index), next.identity]) else { return nil }
        return readTarget(&item, node: next.node)
        #endif
    }
    internal func nextTab(_ forward: Bool, _ from: Value) -> (id: UInt64, identity: Value, index: Int, node: Int, scrolls: LoomRustReader)? {
        guard var r = presentedPage?.observe([.string("tabStop"), .bool(forward), from]),
              let item = r.integer(8), item != .max, let index = r.count(), let id = r.integer(8) else { return nil }
        return (id, .int(Int(truncatingIfNeeded: id)), index, Int(item >> 32), r)
    }
    func isPageRoot(_ element: Element?) -> Bool { element === runtime.root }
    func dispatchLongPress(on element: Element, directInput: Bool) {
        if let action = element.style.onLongPress { runtime.perform(action: action, on: element, directInput: directInput) }
    }
    var pageLists: [Element] { runtime.lazyForEaches }
    var rowHeightHint: ((Element, Value) -> CGFloat?)? {
        get { runtime.rowHeightHint }
        set { runtime.rowHeightHint = newValue }
    }
    func rowIndex(of key: Value, in list: Element, hint: Int? = nil) -> Int? { runtime.lazyIndex(of: key, in: list, hint: hint) }
    func rowKey(of row: Element) -> Value? { runtime.rowKey(of: row) }
    func setKeyedListSnapshot(_ name: String, _ value: Value) { runtime.setKeyedListSnapshot(name, value) }
    @discardableResult func applyListOps(_ slot: String, field: String, _ ops: [LoomListOp]) -> Bool {
        runtime.applyListOps(slot, field: field, ops)
    }
    @discardableResult func dispatchLink(_ link: String, on element: Element, directInput: Bool) -> Bool {
        guard let action = element.style.onLink else { return false }
        runtime.perform(action: action, on: element, arguments: [.string(link)], directInput: directInput)
        return true
    }
}

public protocol LoomStateSession: AnyObject {
    func publishList(_ slot: String, updates: [LoomListOp]?, count: Int, fallback: () -> [Value]) -> (rows: [Value], incremental: Bool)
    func value(of name: String) -> Value?
    func set(_ name: String, _ value: Value)
    @discardableResult func handle(_ name: String, _ arguments: [Value], directInput: Bool) -> Bool
    @discardableResult func applyListOps(_ name: String, _ edits: [LoomListOp]) -> Bool
    func publish(_ name: String, _ value: Value)
    func activateSources()
    func stopSources()
    func cancelScheduledActions()
    func cancelPendingAwaits()
    func detachDelegate()
    var exceeded: String? { get }
    var liveElements: Int { get }
    func fitsStateBudget(_ maximum: Int) -> Bool
}

public extension LoomStateSession {
    @discardableResult func handle(_ name: String, _ arguments: [Value] = []) -> Bool { handle(name, arguments, directInput: false) }
}

extension LoomRuntime: LoomStateSession {
    public func fitsStateBudget(_ maximum: Int) -> Bool { LoomRuntimeLimits.fitsValueBudget(slots, maximum: maximum) }
    public func detachDelegate() { delegate = nil }
}

extension LoomView {
    func readTarget(_ reply: inout LoomRustReader, node: Int, keeping previous: Element? = nil, inspecting: Bool = false) -> Element? {
        reply.target(runtime.document, node, previous, inspecting)
    }

    func readPageTree(_ reply: inout LoomRustReader, pose: ((Element) -> Void)? = nil) -> Element? {
        reply.readTree(runtime.document, pose: pose)
    }
}

extension LoomRustReader {
    package mutating func target(_ document: Document, _ node: Int, _ previous: Element?, _ inspecting: Bool) -> Element? {
        var style = Style()
        guard document.nodes.indices.contains(node), let locals = values(),
              let leaf = readLeaf(into: &style, keepsRounding: true, inspecting: inspecting, vectors: document.vectors) else { return nil }
        let old = previous.flatMap { $0.node == node && $0.kind == leaf.kind ? $0 : nil }
        return Element.hostedTarget(old, node: Int32(node), props: document.nodes[node].props, locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: leaf.kind)
    }

    mutating func readTree(_ document: Document, pose: ((Element) -> Void)? = nil) -> Element? {
        var elements: [Element] = []
        while !self.isAtEnd {
            guard let parent = self.count(), elements.isEmpty || elements.indices.contains(parent), let node = self.count(), let kind = self.byte(),
                  let direction = self.byte(), let choice = self.count(), let rect = self.rect(), let size = self.count(), var target = self.slice(size),
                  let item = target.target(document, node, nil, true), item.kind.rawValue == kind else { return nil }
            item.adoptRustFrame(rect, direction: direction, choice: choice, rendered: true)
            if item.hasExtendedStyle { pose?(item) }
            if !elements.isEmpty { item.attach(to: elements[parent]) }
            elements.append(item)
        }
        return elements.first
    }
}

extension LoomRustReader {
    mutating func readLeaf(into style: inout Style, keeping kept: LoomRustSpans? = nil, keepsRounding: Bool = false, inspecting: Bool = false, vectors: [LoomVector] = []) -> (kind: NodeKind, font: FontSpec, foreground: ColorRef?)? {
        guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let own = count() else { return nil }
        for _ in 0 ..< own {
            guard let code = integer(2) else { return nil }
            guard let key = PropKey(rawValue: UInt16(code)), inspecting || kind == .searchField || kind == .textField || !Element.isBoxKey(key) || (keepsRounding && key == .cornerRadius) || (kind == .media && key == .mask) || (kind == .radialProgress && key == .background) else {
                guard skipValue() else { return nil }; continue
            }
            guard let v = key == .spans && kept != nil ? spans(kept!) : value() else { return nil }
            if key == .binding { style.apply(.value, v); if kind == .text || kind == .textField || kind.isFieldInput { style.apply(.text, v) } }
            else { style.apply(key, v, vectors: vectors) }
        }
        var font = style.font, foreground = style.foreground
        while !isAtEnd {
            guard byte().flatMap(NodeKind.init(rawValue:)) != nil, let n = count() else { return nil }
            var ancFont = FontSpec(), ancFontSet = false, ancFg: ColorRef?
            for _ in 0 ..< n {
                guard let code = integer(2) else { return nil }
                if let key = PropKey(rawValue: UInt16(code)) { guard let v = value() else { return nil }; Style.applyInherited(key, v, font: &ancFont, fontSet: &ancFontSet, foreground: &ancFg) }
                else if !skipValue() { return nil }
            }
            if ancFontSet { font = font.merged(with: ancFont) }
            if foreground == nil { foreground = ancFg }
        }
        return (kind, font, foreground)
    }
}

extension TextSystem {
    public func inspectLayout(document: Document, state: [String: Value], environment: LoomEnvironment, trust: LoomTrust, maxWidth: CGFloat,
                              _ visit: (String, CGRect, Bool, String?, FontSpec) -> Void) -> CGSize? {
        let surface: Value = .list([.int(0), .int(0), .int(0), .int(1), .double(scale), .int(theme.isDark ? 1 : 0), .null, .int(0)])
        guard let session = LoomRustSession(document, trust, nil, measurementEnvironment: environment, initialState: state, text: self, settings: surface),
              var result = withExtendedLifetime(session, { session.handle?.observe([.string("offscreen"), .double(maxWidth)]) }), let size = result.size() else { return nil }
        while !result.isAtEnd {
            guard let rect = result.rect(), let leaf = result.byte(), let id = result.text(), let n = result.count(), var data = result.slice(n) else { return nil }
            var style = Style()
            if n == 0 { visit(id, rect, leaf != 0, nil, style.font) }
            else if let label = data.readLeaf(into: &style) { visit(id, rect, leaf != 0, style.text, label.font) }
            else { return nil }
        }
        return size
    }
}

public extension LoomRuntime {
    func inspectLayout(_ body: (String, CGRect, Bool, String?, FontSpec) -> Void) {
        func visit(_ node: Element, _ origin: CGPoint) {
            var point = origin
            if !node.kind.isTransparent {
                let frame = node.frame.offsetBy(dx: origin.x, dy: origin.y)
                body(node.style.id, frame, node.children.isEmpty, node.kind == .text ? node.style.text : nil, node.style.font)
                point = frame.origin
            }
            for child in node.children { visit(child, point) }
        }
        visit(root, .zero)
    }
}
