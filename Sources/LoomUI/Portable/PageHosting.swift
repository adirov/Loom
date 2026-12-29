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
        let current = rustPage?.fieldIdentity(matching: matches)
        #else
        let current = pageSlots.mounts.first { matches($0.value.element) }?.key
        #endif
        return current.flatMap { nextTab(.bool(forward), .int(Int(truncatingIfNeeded: $0)))?.element }
    }
    internal func nextTab(_ direction: Value, _ from: Value) -> (id: UInt64, element: Element, scrolls: LoomRustReader)? {
        guard var r = presentedPage?.observe([.string("tabStop"), direction, from]),
              let item = r.integer(8), item != .max, let index = r.count(), let id = r.integer(8) else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        let mounted = rustPage?.fieldOwner(id)
        #else
        let mounted = pageSlots.mounts[id]?.element ?? runtime.projectedElement(instance: id)
        #endif
        if let mounted { return (id, mounted, r) }
        guard var target = presentedPage?.observe([.string("inputTarget"), .int(index), .int(Int(truncatingIfNeeded: id))]),
              let element = readTarget(&target, node: Int(item >> 32)) else { return nil }
        return (id, element, r)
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
    func setKeyedListSnapshot(_ name: String, _ value: Value) { runtime.set(name, value) }
    @discardableResult func applyListOps(_ slot: String, field: String, _ ops: [LoomListOp]) -> Bool {
        runtime.applyListOps(slot, field: field, ops)
    }
    @discardableResult func dispatchLink(_ link: String, on element: Element, directInput: Bool) -> Bool {
        guard let action = element.style.onLink else { return false }
        runtime.perform(action: action, on: element, arguments: [.string(link)], directInput: directInput)
        return true
    }
}

public protocol LoomStateSession: LoomListPublisher {
    @discardableResult func handle(_ name: String, _ arguments: [Value], directInput: Bool) -> Bool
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

extension LoomTestPage: LoomStateSession {
    public func publish(_ name: String, _ value: Value) {
        if Thread.isMainThread { set(name, value) } else { DispatchQueue.main.async { self.set(name, value) } }
    }
    public var liveElements: Int { root?.subtreeCount ?? Int.max }
    public func fitsStateBudget(_ maximum: Int) -> Bool { LoomRuntimeLimits.fitsValueBudget(slots, maximum: maximum) }
    public func detachDelegate() { origin = nil; onEmit = nil; onNeedsFlush = nil }
}

extension LoomRustSession: LoomStateSession {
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

public extension LoomRustSession {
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
