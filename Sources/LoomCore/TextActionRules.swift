import Foundation

public struct LoomTextActionHit {
    public weak var element: Element?
    public let index: Int, id: String, payload: Value, cursor: String, frame: CGRect

    public init(element: Element, index: Int, id: String, payload: Value = .null, cursor: String = "", frame: CGRect = .zero) {
        (self.element, self.index, self.id, self.payload, self.cursor, self.frame) = (element, index, id, payload, cursor, frame)
    }

    public func isSame(as other: LoomTextActionHit?) -> Bool {
        guard let other, let element else { return false }
        return other.element === element && other.index == index && other.id == id
    }

    @discardableResult
    public func perform(_ phase: String, in runtime: LoomRustSession, directInput: Bool = false) -> Bool {
        guard let element, let (owner, action) = LoomTextActionRules.handler(of: element) else { return false }
        runtime.perform(action: action, on: owner, arguments: LoomTextActionRules.arguments(phase: phase, id: id, payload: payload, frame: frame), directInput: directInput)
        return true
    }
}

public enum LoomTextActionRules {
    public static func handler(of element: Element) -> (owner: Element, action: Int32)? {
        guard let owner = sequence(first: element, next: \.parent).first(where: { $0.style.onTextAction != nil }), let action = owner.style.onTextAction else { return nil }
        return (owner, action)
    }
    public static func firstHit<Items: Collection>(in items: Items, isArea: (Items.Element) -> Bool, hitFrame: (Int, Items.Element) -> CGRect?) -> (index: Int, frame: CGRect)? {
        for wantArea in [true, false] {
            for (index, item) in items.enumerated() where isArea(item) == wantArea {
                if let frame = hitFrame(index, item) { return (index, frame) }
            }
        }
        return nil
    }
    public static func arguments(phase: String, id: String, payload: Value, frame: CGRect) -> [Value] {
        [.string(phase), .string(id), payload, .double(Double(frame.minX)), .double(Double(frame.minY)), .double(Double(frame.width)), .double(Double(frame.height))]
    }
    public static func hoverTransition<Hit>(from old: Hit?, to now: Hit?, isSame: (Hit, Hit?) -> Bool) -> (exit: Hit?, enter: Hit?)? {
        if let old, isSame(old, now) { return nil }
        return old == nil && now == nil ? nil : (old, now)
    }
}
