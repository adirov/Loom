import CLoomBridge
import Foundation
import LoomBridge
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
        let stops = LoomFocusTraversal.order(in: runtime, keeping: nil) { $0.isInteractive }
        guard let current = stops.first(where: matches) else { return nil }
        return LoomFocusTraversal.next(in: stops, after: current, forward: forward)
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

extension LoomRustReader {
    mutating func readLeaf(into style: inout Style, keeping kept: LoomRustSpans? = nil, keepsRounding: Bool = false, inspecting: Bool = false) -> (kind: NodeKind, font: FontSpec, foreground: ColorRef?)? {
        guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let own = count() else { return nil }
        for _ in 0 ..< own {
            guard let code = integer(2) else { return nil }
            guard let key = PropKey(rawValue: UInt16(code)), inspecting || kind == .searchField || kind == .textField || !Element.isBoxKey(key) || (keepsRounding && key == .cornerRadius) || (kind == .media && key == .mask) || (kind == .radialProgress && key == .background) else {
                guard skipValue() else { return nil }; continue
            }
            guard let v = key == .spans && kept != nil ? spans(kept!) : value() else { return nil }
            if key == .binding { style.apply(.value, v); if kind == .text || kind == .textField || kind.isFieldInput { style.apply(.text, v) } }
            else if key != .svg { style.apply(key, v) }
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
    private static let hostKey = "Loom.OffscreenHost"
    private static let ask: LoomPageAsk = { _, kind, request, length in
        guard let (text, environment, runtime) = Thread.current.threadDictionary[TextSystem.hostKey] as? (TextSystem, LoomEnvironment, LoomRuntime?) else { return }
        var bytes = [UInt8](repeating: 0, count: length)
        guard loom_bridge_read(request, &bytes, length) else { return }
        var reader = LoomRustReader(bytes), answer: [UInt8]?
        if kind == 2 {
            guard let name = reader.text(), let args = reader.values() else { return }
            answer = runtime?.answer(function: name, args).map { LoomRustPacket($0).bytes }
        } else if kind == 3 {
            guard let code = reader.byte().flatMap(Builtin.init(rawValue:)), code == .l10n || code == .l10nPlural,
                  let args = reader.values(), var key = args.first?.text else { return }
            if code == .l10nPlural, !key.hasSuffix("_other") { key += "_other" }
            let value = args.count == 1 ? environment.localized(key) : environment.formatted(key, Array(args.dropFirst()))
            answer = value.map { LoomRustPacket(.string($0)).bytes }
        } else { answer = text.pageMeasurement(kind, reader) }
        if let answer { _ = loom_page_answer(request, answer, answer.count) }
    }

    func query(_ document: Document, environment: LoomEnvironment, slots: [Value], trust: LoomTrust, request: [Value], size: CGSize? = nil, rtl: Bool = false, runtime: LoomRuntime? = nil, bindings: Value = .list([])) -> LoomRustReader? {
        let thread = Thread.current.threadDictionary, previous = thread[Self.hostKey]
        thread[Self.hostKey] = (self, environment, runtime)
        defer { thread[Self.hostKey] = previous }
        let surface: Value = .list([.double(Double(size?.width ?? 0)), .double(Double(size?.height ?? 0)), .int(0), .int(1), .double(Double(scale)), .int(rtl ? 2 : 0), .null, .int(0)])
        let fields = [surface, bindings, .list(slots), .record([:]), .null]
        let config = LoomRustPacket(.list(size == nil ? fields + [.bool(true)] : fields), compact: true).bytes
        let data = document.memoized("offscreenBytes") { [UInt8](document.withoutBehaviour().encoded()) }
        return (try? LoomBridgeObject(loom_page_open_hosted(data, data.count, UInt32(trust.rawValue), config, config.count, 0, Self.ask)))?.observe(request)
    }

    public func inspectLayout(document: Document, state: [String: Value], environment: LoomEnvironment, trust: LoomTrust, maxWidth: CGFloat,
                              _ visit: (String, CGRect, Bool, String?, FontSpec) -> Void) -> CGSize? {
        let slots = state.compactMap { name, value in document.slot(named: name).map { Value.list([.int($0), value]) } }
        guard var result = query(document, environment: environment, slots: slots, trust: trust, request: [.string("offscreen"), .double(maxWidth)]), let size = result.size() else { return nil }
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
