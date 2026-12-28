import Foundation
import LoomCore

public struct LoomPluginNeeds: OptionSet {
    public let rawValue: UInt8

    public init(rawValue: UInt8) {
        self.rawValue = rawValue
    }

    public static let transforms = LoomPluginNeeds(rawValue: 1)
    public static let hitMapping = LoomPluginNeeds(rawValue: 2)
}

enum LoomPluginHostPlan {
    static func keyName(keyCode: UInt16, charactersIgnoringModifiers: String?) -> String {
        keyCode == 48 ? "tab" : LoomKeyNames.navigation(keyCode) ?? (charactersIgnoringModifiers ?? "").lowercased()
    }

    static func orderedByRenderOrder<T>(_ items: [T], order: (T) -> Int) -> [T] {
        guard items.count > 1, items.contains(where: { order($0) != 100 }) else {
            return items
        }
        return items
            .enumerated()
            .sorted { (order($0.element), $0.offset) < (order($1.element), $1.offset) }
            .map(\.element)
    }

    static func belongs<Node: AnyObject>(_ node: Node, to root: Node, parent: (Node) -> Node?) -> Bool {
        var ancestor: Node? = node
        while let current = ancestor {
            if current === root { return true }
            ancestor = parent(current)
        }
        return false
    }
}
