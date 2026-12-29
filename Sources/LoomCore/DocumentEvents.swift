import CLoomBridge
import Foundation

public enum DocumentWindowInput {
    public enum Phase: String {
        case none = "", began, changed, ended, cancelled
    }

    case scroll(dx: Double, dy: Double, phase: Phase, precise: Bool, momentum: Bool)
    case primary(control: Bool)
    case context
}

public protocol DocumentEventHost: AnyObject {
    var runtime: LoomRustSession { get }
    var documentLiveScroll: Element? { get set }
    var documentLiveScrollOffset: CGFloat { get set }
    var documentEventTime: Double { get }
    var observesLiveScroll: Bool { get }
    func liveScrolled(_ e: Element, started: Bool)
    func updateNow()
}

public extension DocumentEventHost {
    var observesLiveScroll: Bool { false }
    var followsLiveScroll: Bool { observesLiveScroll || runtime.hasHandler(Self.liveScrollHandler) }
    func liveScrolled(_ e: Element, started: Bool) {}

    static var wheelRest: Double { 0.1 }
    static var liveScrollHandler: String { "liveScroll" }
    static var windowInputHandler: String { "windowInput" }

    func reportLiveScroll(_ e: Element, started: Bool) {
        let offset = e.scrollPosition
        let event = loom_scroll_event(started ? 1 : 3, e.kind == .scroll, followsLiveScroll, documentLiveScroll === e, offset, documentLiveScrollOffset)
        guard event != 0 else { return }
        if event == 1 { documentLiveScroll = e; documentLiveScrollOffset = offset }
        else { documentLiveScroll = nil }
        liveScrolled(e, started: started)
        reportDocumentEvent(Self.liveScrollHandler, [.string(started ? "began" : "ended"), .double(Double(offset)), scrollIdentifier(e), .double(documentEventTime)], now: true)
    }

    func reportLiveScrollStep(_ e: Element, now: Bool = true) {
        let offset = e.scrollPosition
        guard loom_scroll_event(2, e.kind == .scroll, true, documentLiveScroll === e, offset, documentLiveScrollOffset) == 2 else { return }
        documentLiveScrollOffset = offset
        reportDocumentEvent(Self.liveScrollHandler, [.string("changed"), .double(Double(offset)), scrollIdentifier(e), .double(documentEventTime)], now: now)
    }

    private func reportDocumentEvent(_ name: String, _ arguments: [Value], now: Bool) {
        guard runtime.handle(name, arguments), now, runtime.hasPendingChanges else { return }
        updateNow()
    }

    private func scrollIdentifier(_ e: Element) -> Value {
        e.style.id.isEmpty ? .null : .string(e.style.id)
    }

    func reportWindowInput(_ input: DocumentWindowInput, over: Bool) {
        let arguments: [Value]
        switch input {
        case let .scroll(dx, dy, phase, precise, momentum):
            arguments = [.string("scroll"), .double(runtime.root.rightToLeft ? -dx : dx), .double(dy), .string(phase.rawValue), .bool(precise), .bool(over), .bool(momentum)]
        case .primary, .context:
            let kind = if case .primary(control: false) = input { "press" } else { "menu" }
            arguments = [.string(kind), .double(0), .double(0), .string(""), .bool(false), .bool(over), .bool(false)]
        }
        reportDocumentEvent(Self.windowInputHandler, arguments, now: true)
    }
}
