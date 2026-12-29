import Foundation
import LoomGeometry

public enum LoomGeometryFeedback {
    case accepted
    case heldFor(seconds: Double, now: Double)
    case heldUntilSettled
}

extension Element {
    private static let geometryKeys = ["height", "rootX", "rootY", "width"]
    private static let scrollGeometryKeys = [
        "contentHeight", "contentWidth", "fromBottom", "fromTrailing", "height", "rootX", "rootY", "width", "x", "y"
    ]

    private static func geometryNumber(_ v: CGFloat) -> Value {
        guard v.isFinite else { return .int(0) }
        return v == v.rounded() && abs(v) < 1e15 ? .int(Int(v)) : .double(Double(v))
    }

    package var publishedScrollOffset: Value {
        Element.geometryNumber(kind == .hscroll ? leadingScrollOffset(scrollOffset.x) : scrollOffset.y)
    }

    package var publishedGeometry: Value {
        var origin = frame.origin
        var parent = layoutParent
        while let x = parent {
            origin.x += x.frame.minX
            origin.y += x.frame.minY
            parent = x.layoutParent
        }
        let number = Element.geometryNumber
        let height = number(frame.height)
        let rootX = number(origin.x)
        let rootY = number(origin.y)
        let width = number(frame.width)
        guard kind.isScroll else {
            return .record(LoomRecord(shape: LoomShape.of(sorted: Element.geometryKeys), values: [height, rootX, rootY, width]))
        }
        let x = leadingScrollOffset(scrollOffset.x)
        return .record(LoomRecord(shape: LoomShape.of(sorted: Element.scrollGeometryKeys), values: [
            number(contentSize.height), number(contentSize.width),
            number(max(0, maxScrollOffset - scrollOffset.y)),
            number(max(0, contentSize.width - frame.width - x)),
            height, rootX, rootY, width, number(x), number(scrollOffset.y)
        ]))
    }
}

extension LoomRustSession {
    public func publishViewSize(_ size: CGSize) {
        if let slot = document.meta["widthState"]?.asString { set(slot, .int(Int(size.width))) }
        if let slot = document.meta["heightState"]?.asString { set(slot, .int(Int(size.height))) }
    }

    @discardableResult
    public func publishGeometry(scrolled: Element? = nil, feedback: LoomGeometryFeedback = .accepted) -> Bool {
        guard hasGeometryBindings else { return false }
        var changed = false
        var pruning = false
        var events: [(Element, Int32)] = []
        for target in geometryTargets {
            guard let e = target.element else { pruning = true; continue }
            if let scrolled, e !== scrolled { continue }
            guard e.isShown(in: root) else { continue }
            var wrote = false
            if let slot = e.style.scrollBinding, set(slot: Int(slot), e.publishedScrollOffset) { wrote = true }
            if let slot = e.style.geometryBinding, publish(e.publishedGeometry, to: slot, target: target, feedback: feedback) { wrote = true }
            guard wrote else { continue }
            changed = true
            if let action = e.style.onChange { events.append((e, action)) }
        }
        if pruning { pruneGeometryTargets() }
        for (e, action) in events {
            perform(action: action, on: e, arguments: [e.style.scrollBinding == nil ? e.publishedGeometry : e.publishedScrollOffset])
        }
        return changed
    }

    private func publish(_ value: Value, to slot: Int32, target: LoomGeometryTarget, feedback: LoomGeometryFeedback) -> Bool {
        var time = 0.0
        switch feedback {
        case .accepted:
            if value == target.published { return false }
        case let .heldFor(seconds, now):
            if value == target.published { return false }
            if value == target.previous, now - target.previousAt < seconds { return false }
            time = now
        case .heldUntilSettled:
            if value == target.published {
                target.previous = .null
                return false
            }
            if value == target.previous { return false }
        }
        target.previous = target.published
        target.previousAt = time
        target.published = value
        return set(slot: Int(slot), value)
    }
}
