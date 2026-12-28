import CLoomBridge
import Foundation

package struct LoomMenuSizing {
    package static let screenMargin: CGFloat = 200
    package let scrolls: Bool, size: CGSize

    package static func widthLimit(screenWidth: CGFloat, minWidth: CGFloat) -> CGFloat? {
        if loomRustControls {
            let width = loom_menu_width(screenWidth, minWidth)
            return width.isNaN ? nil : CGFloat(width)
        }
        guard screenWidth.isFinite, screenWidth > 0 else { return nil }
        return max(minWidth, screenWidth - screenMargin)
    }

    package init(natural: CGSize, minWidth: CGFloat, maxHeight: CGFloat, screenHeight: CGFloat, screenWidth: CGFloat, entries: [LoomMenuEntry]) {
        if loomRustControls {
            let limits = entries.compactMap(\.menuHeightLimit).map { Double($0) }
            let result = loom_menu_size(natural.width, natural.height, minWidth, maxHeight, screenWidth, screenHeight, limits, limits.count)
            (size, scrolls) = (CGSize(width: result.width, height: result.height), result.scrolls)
            return
        }
        let heightLimit = entries.reduce(min(maxHeight, screenHeight - Self.screenMargin)) { limit, entry in
            guard let cap = entry.menuHeightLimit, cap > 0 else { return limit }
            return min(limit, cap)
        }
        let width = Self.widthLimit(screenWidth: screenWidth, minWidth: minWidth).map { min(max(minWidth, natural.width), $0) } ?? max(minWidth, natural.width)
        scrolls = natural.height > heightLimit
        size = CGSize(width: width, height: min(natural.height, heightLimit))
    }
}

package struct LoomMenuWay {
    package enum Step: UInt8 { case off, ahead, idle }

    package static let rest = loom_menu_delay(5)
    private var state = LoomMenuWayState()

    package init(from start: CGPoint? = nil) {
        guard let start else { return }
        (state.x, state.y, state.begun) = (start.x, start.y, true)
    }

    package var isOn: Bool { state.share > 0 }

    package mutating func step(to point: CGPoint, menu: CGRect) -> Step {
        state = loom_menu_way(state, point.x, point.y, .init(menu))
        return Step(rawValue: state.step) ?? .off
    }
}

public enum LoomMenuSubtree {
    public static let openDelay = 0.157, closeDelay = 0.1, hoverDelay = 0.5
    public static let minWidth: CGFloat = 100, clickMaxHeight: CGFloat = 600, hoverMaxHeight: CGFloat = 288
    public static let cornerRadius: CGFloat = 12, submenuAppearScale: CGFloat = 0.55

    public enum SubmenuFocus { case pointer, keyboard }
    public enum Activation: Equatable { case ignore, pick, submenu(SubmenuFocus) }

    public static func activation(_ entry: LoomMenuEntry, byMouse: Bool) -> Activation {
        if loomRustControls {
            switch loom_menu_activate(entry.menuFlags, byMouse) {
            case 1: return .pick
            case 2: return .submenu(.pointer)
            case 3: return .submenu(.keyboard)
            default: return .ignore
            }
        }
        guard entry.selectable, entry.enabled else { return .ignore }
        if entry.hasSubmenu, !(byMouse && entry.picksWithSubmenu) {
            return .submenu(byMouse ? .pointer : .keyboard)
        }
        return .pick
    }

    package final class SubmenuLoad {
        package let row: Int
        private let title: String
        private weak var source: AnyObject?
        private let keyboardRevision: Int

        package init(row: Int, entry: LoomMenuEntry, keyboardRevision: Int) {
            (self.row, title, source, self.keyboardRevision) = (row, entry.title, entry.source, keyboardRevision)
        }

        package func accept(_ submenu: [LoomMenuEntry], in entries: [LoomMenuEntry], loading: inout SubmenuLoad?) -> Bool {
            guard loading === self else { return false }
            loading = nil
            if loomRustControls {
                guard entries.indices.contains(row) else { return false }
                let entry = entries[row]
                return loom_menu_loaded(row, entry.menuFlags, !submenu.isEmpty, entry.source === source, source != nil, entry.title == title)
            }
            return !submenu.isEmpty && entries.indices.contains(row) && entries[row].opensSubmenu(titled: title, from: source)
        }

        package func focus(keyboardRevision: Int, hovered: @autoclosure () -> Int?, selected: @autoclosure () -> Int?) -> SubmenuFocus? {
            if loomRustControls {
                var hover = -2, selection = -2
                while true {
                    switch loom_menu_focus(row, self.keyboardRevision, keyboardRevision, hover, selection) {
                    case 1: return .pointer
                    case 2: return .keyboard
                    case 3: hover = max(-1, hovered() ?? -1)
                    case 4: selection = max(-1, selected() ?? -1)
                    default: return nil
                    }
                }
            }
            if self.keyboardRevision == keyboardRevision, hovered() == row { return .pointer }
            return selected() == row ? .keyboard : nil
        }
    }

    package static func replaceSubmenu(_ list: inout [LoomMenuEntry], source: AnyObject, with entries: [LoomMenuEntry]) -> Bool {
        var found = false
        for index in list.indices {
            if list[index].source === source {
                list[index].submenu = entries
                found = true
            } else if !list[index].submenu.isEmpty, replaceSubmenu(&list[index].submenu, source: source, with: entries) {
                found = true
            }
        }
        return found
    }

    package struct Update {
        package var dismissFrom: Int? = nil, child: Int? = nil, selected: Int? = nil, gainedSelected: Int? = nil, gainedHovered: Int? = nil
        package var clearSelection = false, clearHover = false
    }

    package static func update(entries: [LoomMenuEntry], previous: [LoomMenuEntry], index: Int, childRow: Int?, selected: Int?, hovered: Int?) -> Update {
        if loomRustControls {
            var ids: [Value: UInt64] = [.null: 0], titles: [String: UInt64] = [:]
            func identity(_ entry: LoomMenuEntry) -> LoomMenuIdentity {
                let id = ids[entry.id] ?? UInt64(ids.count), title = titles[entry.title] ?? UInt64(titles.count)
                (ids[entry.id], titles[entry.title]) = (id, title)
                return .init(id: id, title: title, source: entry.source.map { UInt64(UInt(bitPattern: ObjectIdentifier($0))) } ?? 0, flags: entry.menuFlags)
            }
            let plan = loom_menu_changes(entries.map(identity), entries.count, previous.map(identity), previous.count, index, childRow ?? -1, selected ?? -1, hovered ?? -1)
            func value(_ row: Int) -> Int? { row < 0 ? nil : row }
            return .init(dismissFrom: value(plan.dismiss), child: value(plan.child), selected: value(plan.selected), gainedSelected: value(plan.gainedSelected),
                         gainedHovered: value(plan.gainedHovered), clearSelection: plan.clearSelection, clearHover: plan.clearHover)
        }
        if entries.isEmpty, index > 0 { return Update(dismissFrom: index) }
        func moved(_ row: Int?) -> Int? {
            row.flatMap { row in previous.indices.contains(row) && previous[row].id != .null ? entries.firstIndex { $0.id == previous[row].id } : row }
        }
        var plan = Update(child: moved(childRow), selected: moved(selected))
        if let row = childRow, plan.child.map({ $0 >= entries.count || !entries[$0].enabled || !entries[$0].opensSubmenu(titled: previous[row].title, from: previous[row].source) }) != false {
            plan.dismissFrom = index + 1
        }
        func gained(_ row: Int?) -> Int? {
            guard let row, row < entries.count, entries[row].hasSubmenu, entries[row].enabled else { return nil }
            return row < previous.count && previous[row].hasSubmenu ? nil : row
        }
        plan.gainedSelected = plan.selected == selected ? gained(selected) : nil
        plan.gainedHovered = gained(hovered)
        if selected != nil { plan.clearSelection = plan.selected.map { $0 >= entries.count || !entries[$0].selectable } ?? true }
        if let hovered { plan.clearHover = hovered >= entries.count }
        return plan
    }

    package static func path(levels: some BidirectionalCollection<Int?>, row: Int) -> [Int] {
        if loomRustControls {
            var path = levels.map { Int64($0 ?? -1) } + [0]
            let length = loom_menu_path(&path, path.count, row)
            return path.prefix(length).map { Int($0) }
        }
        var path = [row]
        for parent in levels.reversed() {
            guard let parent else { break }
            path.append(parent)
        }
        return path.reversed()
    }

    public enum Arm: Equatable { case cancel, schedule(Int) }

    public static func arm(_ row: Int?, current: Int?, entries: [LoomMenuEntry], handlesHover: Bool) -> Arm? {
        if loomRustControls {
            let result = loom_menu_arm(row.flatMap { entries.indices.contains($0) ? entries[$0].menuFlags : nil } ?? 0, row ?? -1, current ?? -1, handlesHover)
            return result == -2 ? nil : result < 0 ? .cancel : .schedule(result)
        }
        guard current != row else { return nil }
        guard let row, handlesHover, entries.indices.contains(row), entries[row].hovers, entries[row].selectable, entries[row].enabled else { return .cancel }
        return .schedule(row)
    }

    package static func dismiss(from index: Int, count: Int, parentSelection: @autoclosure () -> Int?, parentRow: @autoclosure () -> Int?) -> Bool? {
        if loomRustControls {
            var row = -2, selected = -2
            while true {
                switch loom_menu_dismiss(index, count, selected, row) {
                case 2: row = max(-1, parentRow() ?? -1)
                case 3: selected = max(-1, parentSelection() ?? -1)
                case let result: return result < 0 ? nil : result != 0
                }
            }
        }
        guard index > 0, index < count else { return nil }
        guard let row = parentRow() else { return false }
        return parentSelection() == row
    }

    public static func pointerRows(rects: (Int) -> CGRect?, entries: [LoomMenuEntry], at point: CGPoint, includingHighlight: Bool) -> (hovered: Int?, highlighted: Int?) {
        var hovered: Int?, highlighted: Int?
        for index in entries.indices where entries[index].selectable {
            guard let rect = rects(index) else { continue }
            if loomRustControls {
                let hit = loom_menu_row(index, .init(rect), point.x, point.y, includingHighlight, hovered ?? -1, highlighted ?? -1)
                (hovered, highlighted) = (hit.hovered < 0 ? nil : hit.hovered, hit.highlighted < 0 ? nil : hit.highlighted)
                if hit.stop { break }
                continue
            }
            if hovered == nil, rect.contains(point) { hovered = index }
            if includingHighlight, highlighted == nil, rect.insetBy(dx: 5, dy: 1).contains(point) {
                highlighted = index
            }
            if hovered != nil, !includingHighlight || highlighted != nil { break }
        }
        return (hovered, highlighted)
    }

    public struct PointerMove: Equatable {
        public var highlighted: Int? = nil, clearsSelection = false, leavesSubmenu = false, opening: Int? = nil
    }

    public static func pointerMove(over rows: (hovered: Int?, highlighted: Int?), entries: [LoomMenuEntry], selected: Int?, childRow: Int?) -> PointerMove {
        if loomRustControls {
            let move = loom_menu_move(rows.hovered.map { entries[$0].menuFlags } ?? 0, rows.highlighted.map { entries[$0].menuFlags } ?? 0, rows.hovered ?? -1, rows.highlighted ?? -1, selected ?? -1, childRow ?? -1)
            return .init(highlighted: move.highlighted < 0 ? nil : move.highlighted, clearsSelection: move.clear,
                         leavesSubmenu: move.leave, opening: move.opening < 0 ? nil : move.opening)
        }
        var move = PointerMove(highlighted: rows.highlighted.flatMap { entries[$0].enabled ? $0 : nil }, leavesSubmenu: childRow != nil && childRow != rows.hovered)
        guard let hovered = rows.hovered, hovered != childRow else { return move }
        move.clearsSelection = selected != nil
        if entries[hovered].hasSubmenu, entries[hovered].enabled { move.opening = hovered }
        return move
    }
}
