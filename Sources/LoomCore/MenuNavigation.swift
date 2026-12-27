import CLoomBridge
import Foundation

public struct LoomMenuEntry {
    public var title: String, enabled: Bool, separator: Bool, key: String
    public var submenu: [LoomMenuEntry], data: Value, id = Value.null, menuHeightLimit: CGFloat?
    public var hovers: Bool, source: AnyObject?, inert = false, picksWithSubmenu = false
    public var loadSubmenu: ((@escaping ([LoomMenuEntry]) -> Void) -> Void)?

    public init(title: String, enabled: Bool = true, separator: Bool = false, key: String = "", submenu: [LoomMenuEntry] = [], data: Value = .null, hovers: Bool = false, source: AnyObject? = nil, loadSubmenu: ((@escaping ([LoomMenuEntry]) -> Void) -> Void)? = nil) {
        (self.title, self.enabled, self.separator, self.key) = (title, enabled, separator, key)
        (self.submenu, self.data, self.hovers, self.source, self.loadSubmenu) = (submenu, data, hovers, source, loadSubmenu)
    }

    package var menuFlags: UInt8 {
        var bits: UInt8 = separator ? 1 : 0
        if inert { bits |= 2 }
        if enabled { bits |= 4 }
        if hasSubmenu { bits |= 8 }
        if picksWithSubmenu { bits |= 16 }
        if hovers { bits |= 32 }
        return bits
    }

    public var selectable: Bool { loomRustControls ? loom_menu_selectable(separator, inert) : !separator && !inert }

    public var hasSubmenu: Bool { loomRustControls ? loom_menu_has_submenu(submenu.isEmpty, loadSubmenu != nil) : !submenu.isEmpty || loadSubmenu != nil }

    package func opensSubmenu(titled title: String, from source: AnyObject?) -> Bool {
        loomRustControls ? loom_menu_opens(hasSubmenu, self.source === source, source != nil, self.title == title) : hasSubmenu && self.source === source && (source != nil || self.title == title)
    }

    var titleWithoutEmoji: String { title.filter { $0.isASCII || !$0.unicodeScalars.contains(where: \.properties.isEmoji) } }
    public var searchable: String { titleWithoutEmoji.lowercased().trimmingCharacters(in: .whitespacesAndNewlines) }

    public static func purify(_ entries: [LoomMenuEntry]) -> [LoomMenuEntry] {
        if loomRustControls {
            var kept = [UInt8](repeating: 0, count: entries.count)
            guard loom_menu_purify(entries.map { $0.separator ? 1 : 0 }, entries.count, &kept) else { return [] }
            return entries.indices.compactMap { i in
                guard kept[i] != 0 else { return nil }
                var entry = entries[i]
                if !entry.submenu.isEmpty { entry.submenu = purify(entry.submenu) }
                return entry
            }
        }
        var result: [LoomMenuEntry] = []
        result.reserveCapacity(entries.count)
        for var entry in entries {
            if entry.separator, result.last?.separator ?? true { continue }
            entry.submenu = purify(entry.submenu)
            result.append(entry)
        }
        if result.last?.separator == true { result.removeLast() }
        return result
    }
}

public enum LoomMenuNavigation {
    public static func next(_ entries: [LoomMenuEntry], from selected: Int?) -> Int? { step(entries, from: selected, forward: true, wrap: false) }

    public static func previous(_ entries: [LoomMenuEntry], from selected: Int?) -> Int? { step(entries, from: selected, forward: false, wrap: false) }

    public static func step(_ entries: [LoomMenuEntry], from selected: Int?, forward: Bool, wrap: Bool) -> Int? {
        if loomRustControls {
            let row = loom_menu_step(entries.map(\.menuFlags), entries.count, selected ?? -1, forward, wrap)
            return row < 0 ? nil : row
        }
        var index = selected ?? (forward ? -1 : entries.count)
        for _ in entries.indices {
            index += forward ? 1 : -1
            if !entries.indices.contains(index) {
                guard wrap else { return selected }
                index = forward ? 0 : entries.count - 1
            }
            if entries[index].selectable && (!wrap || entries[index].enabled) { return index }
        }
        return nil
    }

    private static func matching(_ entries: [LoomMenuEntry], kind: UInt8, selected: Int? = nil, repeated: Bool = false, plain: Bool = true, test: (LoomMenuEntry) -> Bool) -> Int? {
        let rows = entries.map { $0.menuFlags | (test($0) ? 64 : 0) }
        let row = loom_menu_match(rows, rows.count, kind, selected ?? -1, repeated, plain)
        return row < 0 ? nil : row
    }

    public static func search(_ entries: [LoomMenuEntry], query: String, enabledOnly: Bool = false) -> Int? {
        let query = query.lowercased()
        if loomRustControls { return matching(entries, kind: enabledOnly ? 1 : 0) { $0.searchable.hasPrefix(query) } }
        return entries.firstIndex(where: { $0.selectable && (!enabledOnly || $0.enabled) && $0.searchable.hasPrefix(query) })
    }

    public static func keyEquivalent(_ entries: [LoomMenuEntry], key: String) -> Int? {
        if loomRustControls { return matching(entries, kind: 2) { $0.key == key } }
        return entries.lastIndex(where: { $0.selectable && $0.enabled && $0.key == key })
    }

    package struct ReturnKey {
        let prefix: String
        package init(control: Bool, option: Bool, shift: Bool, command: Bool) {
            prefix = (control ? "⌃" : "") + (option ? "⌥" : "") + (shift ? "⇧" : "") + (command ? "⌘" : "")
        }
        package init(_ flags: LoomModifierFlags) {
            self.init(control: flags.contains(.control), option: flags.contains(.option), shift: flags.contains(.shift), command: flags.contains(.command))
        }
        package func label(for key: String) -> String? { key == "\r" ? prefix + "↩" : key == "\u{3}" ? prefix + "⌤" : nil }
        package func match(in entries: [LoomMenuEntry]) -> Int? {
            let enter = prefix + "⌤", returnKey = prefix + "↩"
            if loomRustControls { return matching(entries, kind: 3) { $0.key == returnKey || $0.key == enter } }
            return entries.firstIndex { $0.selectable && $0.enabled && !$0.hasSubmenu && ($0.key == returnKey || $0.key == enter) }
        }
        package func selection(in entries: [LoomMenuEntry], selected: Int?, isRepeat: Bool) -> Int? {
            if loomRustControls { return matching(entries, kind: 4, selected: selected, repeated: isRepeat, plain: prefix.isEmpty) { $0.key == prefix + "↩" || $0.key == prefix + "⌤" } }
            if let row = match(in: entries) { return isRepeat ? nil : row }
            guard prefix.isEmpty, let selected, entries.indices.contains(selected), entries[selected].selectable, entries[selected].enabled else { return nil }
            return selected
        }
    }

    package static func commandKey(characters: String, fallback: String?) -> String? {
        let character = characters.lowercased()
        if loomRustControls { return shortcut(character, code: .max, command: true, fallback: fallback) }
        guard let scalar = character.unicodeScalars.first, ("!"..."~").contains(scalar) else { return fallback }
        return ["s", "c", "r", "e"].contains(character) ? "⌘" + character.uppercased() : nil
    }

    package static func shortcut(_ characters: String, code: UInt16, command: Bool, fallback: String? = nil) -> String? {
        let n = loom_menu_command(characters.unicodeScalars.first?.value ?? 0, characters.utf8.count, code, command)
        return [nil, "⌘S", "⌘C", "⌘E", "⌘R", fallback][Int(n)]
    }
    package static func typed(_ characters: String) -> String {
        if loomRustControls {
            let bytes = Array(characters.utf8), span = loom_menu_typed(bytes, bytes.count)
            return span.end > span.start ? String(decoding: bytes[span.start..<span.end], as: UTF8.self) : ""
        }
        return characters.trimmingCharacters(in: CharacterSet.alphanumerics.inverted)
    }
}
