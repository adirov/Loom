import Foundation
import LoomCore
import LoomLayoutPlans

extension LoomDocumentModal {
    public enum KeyResult {
        case invoked
        case rejected
        case invokeNext
    }

    public struct Traits {
        public var handlesEvents = true
        public var handlesAllEvents = true
        public var redirectsMouse = false
        public var closable = true
        public var fullScreen = false
        public var contentBelow = false
        public var dynamicSize = false
        public var placed = false
        public var visualEffect = false
        public var accepts = false
        public var cancels = false
        public var focus: Bool? = true

        public init() {}
    }

    private static let planner = LoomTokenPlan(LoomPlans.modal)

    public static func installLayoutTokens(_ tokens: [String: Int]) { planner.install(tokens) }
    public static var metrics: LoomRecord { planner.metrics }
    static func evaluate(_ name: String, _ arguments: [Value]) -> LoomRecord { planner.evaluate(name, arguments) }
    static func styled(_ name: String, _ arguments: [Value]) -> LoomRecord { planner.evaluate(name, arguments, styled: true) }

    public static func requested(_ size: CGSize) -> Value {
        .list([.double(size.width), .double(size.height)])
    }

    static func rectValue(_ rect: CGRect) -> Value {
        .list([.double(Double(rect.minX)), .double(Double(rect.minY)), .double(Double(rect.width)), .double(Double(rect.height))])
    }

    static func flight(_ from: CGRect, _ to: CGRect) -> [Value] {
        [styled("exitSheet", [rectValue(from), rectValue(to)])["body"]!]
    }

    static func bindings(_ traits: Traits, overlay: Bool) -> LoomRecord {
        evaluate("modalBindings", [.bool(traits.handlesEvents), .bool(traits.handlesAllEvents),
            .bool(traits.redirectsMouse), .bool(overlay), traits.focus.map(Value.bool) ?? .null, .bool(traits.contentBelow)])
    }

    static func root(_ bounds: CGRect, inset: CGFloat, fullScreen: Bool, initial: CGRect) -> LoomRecord {
        evaluate("modalRoot", [rectValue(bounds), .double(inset), .bool(fullScreen), rectValue(initial)])
    }

    static func route(_ event: String, traits: Traits, isClosing: Bool, footer: Value?, perform: (String) -> KeyResult?) -> KeyResult {
        let input = evaluate("modalInput", [.string(event), .bool(traits.handlesEvents), .bool(traits.redirectsMouse), .bool(isClosing),
            .bool(traits.closable), .bool(traits.accepts), .bool(traits.cancels), footer ?? .null])
        let action = input.layoutName("action")
        let result = action == "ignore" ? nil : perform(action)
        if let result { return result }
        return input["consume"] == .bool(true) ? .invoked : .rejected
    }

    static func accessibilityChildren<View: Equatable>(in subviews: [View], root: View, passive: Bool, hidden: Bool, content: @autoclosure () -> View?) -> [View]? {
        guard !passive, let index = subviews.firstIndex(of: root), !hidden else { return nil }
        var visible = Array(subviews[index...])
        if let contentView = content(), let below = subviews.firstIndex(of: contentView), below < index {
            visible.insert(contentView, at: 0)
        }
        return visible
    }

    static func syncBackdrops(_ items: [Value], changing: Int?, closing: Bool, animated: Bool,
                              blur: (Int, Value) -> Void, handOver: (Int, [Value]) -> Void) {
        let plan = styled("modalStack", [.list(items), changing.map(Value.int) ?? .null,
            .bool(closing), .bool(animated)])
        for item in plan["blur"]?.asList ?? [] {
            guard case let .record(entry) = item, let index = entry["index"]?.asInt, items.indices.contains(index) else { continue }
            blur(index, entry["visible"]!)
        }
        if let index = plan["target"]?.asInt, items.indices.contains(index), let args = plan["handover"]?.asList {
            handOver(index, args)
        }
    }

    static func relativeFrame(_ frame: CGRect?, container: @autoclosure () -> CGRect, missing: @autoclosure () -> CGRect) -> CGRect {
        guard let frame else { return missing() }
        let origin = container()
        return frame.offsetBy(dx: -origin.minX, dy: -origin.minY)
    }

    static func apply(_ values: [String: Value], to runtime: LoomRustSession) -> Bool {
        var changed = false
        for (key, value) in values where runtime.value(of: key) != value {
            runtime.set(key, value)
            changed = true
        }
        return changed
    }

    enum MediaSlot {
        case content, footer

        init?(_ name: String) {
            if name.hasPrefix("modal:content") { self = .content }
            else if name == "modal:footerView" { self = .footer }
            else { return nil }
        }
    }
}
