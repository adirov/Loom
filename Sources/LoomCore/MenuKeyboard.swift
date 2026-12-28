import CLoomBridge
import Foundation
import LoomBridge

public struct LoomMenuKeyPress {
    public let key: String?
    let characters: String, command: Bool
    public let isRepeat: Bool
    let returnKey: LoomMenuNavigation.ReturnKey?, shortcut: String?

    public init(key: String?, modifiers: LoomModifierFlags = [], isRepeat: Bool = false) {
        self.init(key: key, characters: "", command: modifiers.contains(.command), isRepeat: isRepeat, returnKey: LoomMenuNavigation.ReturnKey(modifiers), shortcut: nil)
    }

    package init(key: String?, characters: String, command: Bool, isRepeat: Bool, returnKey: LoomMenuNavigation.ReturnKey?, shortcut: String?) {
        (self.key, self.characters, self.command, self.isRepeat, self.returnKey, self.shortcut) = (key, characters, command, isRepeat, returnKey, shortcut)
    }
}

public struct LoomMenuKeyboard {
    public enum Action: Equatable {
        case pass, consume, close, back(to: Int), activate(Int), shortcut(String), search(Int?), select(Int?)
    }

    public static let searchReset = 0.3

    private let submenus: Bool
    private var rust: LoomBridgeObject?

    public init(submenus: Bool) { self.submenus = submenus }
    package mutating func endSearch() { rust = nil }

    private mutating func dispatch(_ press: LoomMenuKeyPress, _ time: Double, _ entries: [LoomMenuEntry], _ selected: Int?, _ hovered: Int?, _ parent: Int?, _ rtl: Bool) -> Action {
        var text: [UInt8] = [], sizes: [UInt32] = []
        func add(_ s: String) { sizes.append(UInt32(clamping: s.utf8.count)); text.append(contentsOf: s.utf8) }
        add(press.key ?? ""); add(press.characters); add(press.returnKey?.prefix ?? "")
        for entry in entries {
            sizes.append(UInt32(entry.menuFlags))
            add(press.characters.isEmpty && press.key != "space" ? "" : entry.titleWithoutEmoji)
            add(press.key == "return" ? entry.key : "")
        }
        let key = LoomMenuKey(state: rust?.id ?? 0, time: time, selected: selected ?? -1, hovered: hovered ?? -1, parent: parent ?? -1,
                              submenus: submenus, rtl: rtl, command: press.command, repeated: press.isRepeat, shortcut: press.shortcut != nil, enter: press.returnKey != nil)
        let result = withExtendedLifetime(rust) { loom_menu_press(key, text, text.count, sizes, sizes.count) }
        guard let state = try? LoomBridgeObject(result.state) else { return .pass }
        rust = state
        switch result.code {
        case 1: return .consume
        case 2: return .close
        case 3: return .back(to: result.row)
        case 4: return .activate(result.row)
        case 5: return .shortcut(press.shortcut ?? "")
        case 6: return .search(result.row < 0 ? nil : result.row)
        case 7: return .select(result.row < 0 ? nil : result.row)
        default: return .pass
        }
    }

    public mutating func type(_ text: String, at time: Double, entries: [LoomMenuEntry], selected: Int?) -> Action {
        let key = LoomMenuKeyPress(key: text == " " ? "space" : nil, characters: text, command: false, isRepeat: false, returnKey: nil, shortcut: nil)
        return dispatch(key, time, entries, selected, nil, nil, false)
    }

    public mutating func press(_ press: LoomMenuKeyPress, entries: [LoomMenuEntry], selected: Int?, hovered: Int? = nil, parentRow: Int? = nil, rtl: Bool = false) -> Action {
        return dispatch(press, .nan, entries, selected, hovered, parentRow, rtl)
    }
}
