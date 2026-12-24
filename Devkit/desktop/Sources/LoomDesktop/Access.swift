import CLoomHost
import Foundation
import LoomCore

struct Access {
    enum Role: UInt32 {
        case group, button, checkBox, radioButton, text, link, image, slider, progress, meter, field, area, search, secret, radioGroup, row, menuItem, tabGroup, tab, toggle

        init(_ state: LoomSpokenContent.State) {
            switch state {
            case .checkBox: self = .checkBox
            case .radioButton: self = .radioButton
            case .toggle: self = .toggle
            }
        }

        init(_ role: LoomAccessibilityRole) {
            switch role {
            case .button: self = .button
            case .checkBox: self = .checkBox
            case .radioButton: self = .radioButton
            case .staticText: self = .text
            case .link: self = .link
            case .image: self = .image
            case .slider: self = .slider
            case .levelIndicator: self = .meter
            case .progressIndicator: self = .progress
            case .group: self = .group
            case .row: self = .row
            case .menuItem: self = .menuItem
            case .tabGroup: self = .tabGroup
            case .textField: self = .field
            case .radioGroup: self = .radioGroup
            }
        }

        init?(named name: String) {
            if let state = LoomSpokenContent.State(role: name) {
                self.init(state)
            } else if let role = LoomAccessibilityRole(named: name) {
                self.init(role)
            } else {
                return nil
            }
        }

        var holdsState: Bool { self == .checkBox || self == .radioButton || self == .toggle }
    }

    enum Action: UInt32 { case press, menu, increment, decrement, focus, edit, reveal, named, select }

    struct Allowed: OptionSet {
        let rawValue: UInt32
        static let press = Allowed(rawValue: 1 << 5), menu = Allowed(rawValue: 1 << 6), adjust = Allowed(rawValue: 1 << 7)
        static let focus = Allowed(rawValue: 1 << 9), edit = Allowed(rawValue: 1 << 11), reveal = Allowed(rawValue: 1 << 12), select = Allowed(rawValue: 1 << 13)
    }

    struct Node {
        let element: Element
        weak var screen: Screen?
        var part: UInt32 = 0
        var role: Role
        var frame = CGRect.zero
        var label = ""
        var value = ""
        var help = ""
        var enabled = true
        var focused = false
        var on: Bool?
        var selected: Bool?
        var range: (value: Double, low: Double, high: Double)?
        var text: FieldSpeech?
        var speaks = false
        var allowed: Allowed = []
        var names: [String] = []
        var link: String?
        var panel: AnyObject?
        var act: ((Action, Double) -> Void)?

        var id: UInt64 { UInt64(UInt(bitPattern: ObjectIdentifier(panel ?? element))) }

        func waiting(_ loading: String) -> Node {
            var node = self
            if on == nil, range == nil, element.isInteractive, !Field.takes(element), !value.hasSuffix(loading) { node.value += value.isEmpty ? loading : ", " + loading }
            node.enabled = false
            node.allowed = []
            node.names = []
            return node
        }

        var flags: UInt32 {
            var flags = allowed.rawValue
            if !enabled { flags |= 1 }
            if let on { flags |= on ? 6 : 2 }
            if let selected { flags |= selected ? 24 : 8 }
            if range != nil { flags |= 1 << 8 }
            if focused { flags |= 1 << 10 }
            if speaks { flags |= 1 << 14 }
            if role == .secret || Field.secret(element) { flags |= 1 << 15 }
            return flags
        }

        func send() {
            loom_access_node(id, part, LoomAccessNode(x: Float(frame.minX), y: Float(frame.minY), w: Float(frame.width), h: Float(frame.height), role: role.rawValue, flags: flags,
                                                      value: range?.value ?? 0, low: range?.low ?? 0, high: range?.high ?? 0), Self.clean(label), Self.clean(value), Self.clean(help))
            for name in names { loom_access_action(Self.clean(name)) }
            text?.send()
        }

        private static func clean(_ text: String) -> String {
            text.utf8.contains(0) ? text.replacingOccurrences(of: "\0", with: "") : text
        }
    }

    let screen: Screen
    let type: Typesetter
    let field: Field?
    let timeEntry: TimeEntry?
    var focus: Element?
    let texts: FieldTexts
    let strings: [String: String]
    var readsSensitive = false
    var hidesText = false
    let place: (Element) -> Affine
    let embedded: (Element) -> Screen?
    private let parsed = Parsed()

    private final class Parsed {
        var element: Element?
        var text: LoomAccessibilityText?
    }

    func nodes(_ root: Element, in area: CGRect? = nil) -> [Node] {
        var found: [Node] = []
        visit(root, in: area ?? bounds(root), &found)
        prefix(&found)
        return found
    }

    static func joinHosts(_ nodes: inout [Node]) {
        func belongs(_ node: Node, to screen: Screen) -> Bool { node.screen.map { sequence(first: $0, next: \.parent).contains { $0 === screen } } == true }
        var screens: [Screen] = []
        for case let screen? in nodes.lazy.map(\.screen) where screens.last !== screen { screens.append(screen) }
        for child in screens.reversed() {
            guard let host = child.accessHost().screen, host !== child, nodes.contains(where: { belongs($0, to: host) }) else { continue }
            let own = nodes.filter { belongs($0, to: child) }
            nodes.removeAll { belongs($0, to: child) }
            nodes.insert(contentsOf: own, at: (nodes.lastIndex { belongs($0, to: host) } ?? nodes.count - 1) + 1)
        }
    }

    private static func clips(_ e: Element) -> Bool { e.kind.isScroll || e.style.clip }

    private func isWithheld(_ e: Element) -> Bool { e.style.accessibilityRole == "sensitive" && !readsSensitive }

    private func bounds(_ e: Element) -> CGRect { place(e).bounds(CGRect(origin: .zero, size: e.layerFrame.size)) }

    private func cut(_ node: inout Node, to area: CGRect) {
        let isTrusted = screen.runtime.trust == .app
        if isTrusted, node.element.kind == .segments, node.role == .radioButton { return }
        let visible = node.frame.intersection(area)
        if visible.isNull || visible.isEmpty {
            node.frame = .zero
        } else if !isTrusted || !node.element.style.accessibilityUnclippedFrame {
            node.frame = visible
        }
    }

    private func visit(_ e: Element, in area: CGRect, _ found: inout [Node]) {
        let s = e.style
        if s.hidden || s.accessibilityRole == "none" || isWithheld(e) { return }
        let start = found.count
        defer {
            if s.busy {
                let loading = strings["VoiceOver.Common.Loading"] ?? "Loading"
                for i in start..<found.count { found[i] = found[i].waiting(loading) }
            }
        }
        let inside = Self.clips(e) ? area.intersection(bounds(e)) : area
        func add(_ nodes: [Node]) {
            for var node in nodes {
                cut(&node, to: area)
                found.append(node)
            }
        }
        if let inner = embedded(e) { return found.append(contentsOf: inner.accessNodes(readsSensitive: readsSensitive, in: area.intersection(bounds(e)))) }
        if hidesText, Field.takes(e) || [.text, .segments, .timePicker, .codeField, .tokenField].contains(e.kind) { return add(secret(e)) }
        if e.kind == .segments { return add(segments(e)) }
        if e.kind == .timePicker { return add(timeFields(e)) }
        if e.kind == .codeField { return add(codeCells(e)) }
        if e.kind == .tokenField { add(tokens(e)) }
        if let role = shownRole(e) {
            var node = describe(e, role)
            let text = styledText(e)
            node.frame = e.kind == .tokenField ? shown(type.tokens(e).input, in: e) : bounds(e)
            node.selected = s.accessibilitySelected
            node.focused = field?.element === e
            node.allowed.formUnion(allowed(e))
            node.text = [.field, .area, .search].contains(node.role) ? fieldText(e) : nil
            if node.text != nil, !s.disabled { node.allowed.insert(.select) }
            node.names = screen.rowMoves(e).map(\.name) + Self.names(e).map(\.name) + Self.swipes(e).map(\.title) + screen.chartSteps(e).map(\.name)
            if hidesText { (node.value, node.range) = ("", nil) }
            node.link = e.singleLink(in: text)
            if node.link != nil, !s.disabled { node.allowed.insert(.press) }
            add([node])
            if node.link == nil, text?.links.isEmpty == false { add(links(e)) }
            guard Self.exposesChildren(e) else {
                guard let focus, LoomFocusTraversal.speaks(focus, inside: e, readsSensitive: readsSensitive) else { return }
                let first = found.count
                let around = sequence(first: focus, next: \.parent).dropFirst().prefix { $0 !== e }.filter(Self.clips)
                visit(focus, in: around.reduce(inside) { $0.intersection(bounds($1)) }, &found)
                for i in first..<found.count where found[i].label.isEmpty && found[i].role != .button { found[i].label = node.label }
                return
            }
        }
        if e.isPager {
            let pages = e.layoutChildren
            if !pages.isEmpty { visit(pages[e.selectedPage], in: inside, &found) }
            return
        }
        for c in e.children where e.hostsChosenAlternative(c) { visit(c, in: inside, &found) }
    }

    private func secret(_ e: Element) -> [Node] {
        guard e.kind != .text || role(of: e) != nil else { return [] }
        let s = e.style
        return [Node(element: e, screen: screen, role: .secret, frame: bounds(e), label: s.accessibilityLabel.isEmpty ? s.placeholder : s.accessibilityLabel, help: s.accessibilityHelp, enabled: !s.disabled,
                     focused: field?.element === e, allowed: allowed(e).subtracting(.edit))]
    }

    private static func exposesChildren(_ e: Element) -> Bool {
        let name = e.style.accessibilityRole
        return LoomAccessibilityRole.exposesChildren(named: name) || LoomAccessibilityRole(named: name) == .tabGroup
    }

    static func names(_ e: Element) -> [(index: Int, name: String)] {
        guard e.style.onAccessibilityAction != nil, !e.style.disabled else { return [] }
        let names = e.style.accessibilityActions
        return (names.isEmpty ? [e.style.accessibilityAction] : names).enumerated().compactMap { $1.isEmpty ? nil : ($0, $1) }
    }

    static func swipes(_ e: Element) -> [SwipeOption] {
        guard !e.style.disabled, let row = swipeRow(e) else { return [] }
        let named = names(e).map(\.name)
        return SwipeOption.all(row).filter { !$0.title.isEmpty && !named.contains($0.title) }
    }

    static func swipeRow(_ e: Element) -> Element? { sequence(first: e, next: \.parent).first { $0.style.onReveal != nil } }

    private func allowed(_ e: Element) -> Allowed {
        let s = e.style
        var allowed: Allowed = [.reveal]
        if Screen.opensMenu(e) { allowed.insert(.menu) }
        if e.kind == .searchField, !s.disabled, field?.element !== e { allowed.insert(.press) }
        if Field.takes(e) { return s.disabled ? allowed : allowed.union(Field.secret(e) ? .focus : [.focus, .edit]) }
        let charts = e.kind == .chart || e.kind == .chartPreview || e.kind == .chartLegend
        if s.onAccessibilityPress != nil ? !s.disabled : Screen.interactive(e) && e.kind != .slider && (!charts || s.onTap != nil) { allowed.insert(.press) }
        let slides = (e.kind == .slider || e.kind == .stepSlider) && e.isInteractive
        if !s.disabled, slides || s.onAccessibilityAdjust != nil { allowed.insert(.adjust) }
        if !s.disabled, slides { allowed.insert(.edit) }
        return allowed
    }

    private func shownRole(_ e: Element) -> Role? {
        let s = e.style
        if let role = Role(named: s.accessibilityRole) { return role }
        switch e.kind {
        case .text:
            let held: LoomAccessibilityRole? = e !== focus ? nil : pressAction(for: e) != nil ? .button : e.singleLink(in: styledText(e)) == nil ? .staticText : .link
            guard let role = role(of: e) ?? held, role == .button || role == .slider || !text(of: e).isEmpty else { return nil }
            return role == .group ? .text : Role(role)
        case .toggle: return .toggle
        case .image where s.checkmark.isEmpty && s.onTap != nil: return .button
        case .textField: return Field.secret(e) ? .secret : Field.multiline(e) ? .area : .field
        case .searchField: return .search
        case .tokenField: return Field.secret(e) ? .secret : .field
        case .keyEntry, .codeField: return .field
        default: return role(of: e).map(Role.init)
        }
    }

    private func describe(_ e: Element, _ role: Role) -> Node {
        let s = e.style
        var node = Node(element: e, screen: screen, role: role, label: s.accessibilityLabel, help: s.accessibilityHelp, enabled: !s.disabled)
        if e.kind == .keyEntry {
            if s.accessibilityValue != .null, !s.accessibilityValue.text.isEmpty { node.help = s.accessibilityValue.text }
            node.value = s.text
            return node
        }
        let spoken = spoken(e, role: self.role(of: e) ?? .group)
        if let state = spoken.state { node.role = Role(state) }
        (node.label, node.value, node.on, node.help) = (spoken.label, spoken.value ?? "", spoken.isOn, spoken.help)
        if let number = spoken.number { node.range = e.kind == .slider ? (number, s.minValue, s.maxValue) : (number, 0, 1) }
        if e.kind == .stepSlider { node.range = (Double(screen.shownStep(e)), 0, Double(max(0, s.stepCount - 1))) }
        if node.role == .text, !node.value.isEmpty { (node.label, node.value) = (node.label == node.value ? node.value : spoken.labelWithValue, "") }
        return node
    }

    private func segments(_ e: Element) -> [Node] {
        let s = e.style, pose = place(e), frames = screen.segmentFrames(of: e), menu: Allowed = s.onMenu == nil ? [] : .menu
        let options = LoomSegmentOption.read(s.steps), picked = LoomSegmentSelection.exactIndex(of: s.value, count: options.count)
        let buttons = zip(options, frames).enumerated().map { index, item in
            Node(element: e, screen: screen, part: UInt32(index), role: .radioButton, frame: pose.bounds(item.1), label: item.0.title, help: s.accessibilityHelp, enabled: !s.disabled,
                 on: index == picked, allowed: s.disabled ? [.reveal] : [.press, menu, .reveal])
        }
        guard !s.accessibilityLabel.isEmpty else { return buttons }
        return [Node(element: e, screen: screen, part: UInt32(options.count), role: .radioGroup, frame: pose.bounds(CGRect(origin: .zero, size: e.layerFrame.size)), label: s.accessibilityLabel,
                     value: picked.map { options[$0].title } ?? "", help: s.accessibilityHelp, enabled: !s.disabled, allowed: .reveal)] + buttons
    }

    private func links(_ e: Element) -> [Node] {
        let pose = place(e)
        return type.links(e).enumerated().map { index, link in
            Node(element: e, screen: screen, part: UInt32(index + 1), role: .link, frame: pose.bounds(link.frame), label: link.text,
                 enabled: !e.style.disabled, allowed: e.style.disabled ? [.reveal] : [.press, .reveal], link: link.target)
        }
    }

    private func prefix(_ nodes: inout [Node]) {
        let controls = nodes.indices.filter { ![.text, .link, .group].contains(nodes[$0].role) && nodes[$0].part == 0 }
        let headings = LoomSpokenHeadings.find(for: controls, isText: { nodes[$0].role == .text && nodes[$0].screen === nodes[$0 + 1].screen }, label: { nodes[$0].label }, text: { nodes[$0].label })
        for (index, heading) in headings { nodes[index].label = "\(heading), \(nodes[index].label)" }
    }
}

extension Access: LoomAccessibilityReader {
    var hasAdjustables: Bool { true }
    func pressAction(for e: Element) -> Int32? { e.style.onAccessibilityPress ?? e.style.onTap }
    func isReadable(_ e: Element) -> Bool { embedded(e) != nil || shownRole(e) != nil }
    func offersTextActions(_ e: Element) -> Bool { false }
    func secretText(_ e: Element) -> String? { type.secret(e.style) }
    func readsParts(of e: Element) -> Bool { !Self.exposesChildren(e) }
    func shownChoice(_ e: Element) -> Bool { screen.painter.toggleChoice(e) ?? (e.style.value != 0) }
    func shownStep(_ e: Element, count _: Int) -> Int { screen.shownStep(e) }
    func shownChart(_ e: Element) -> ChartAccessibility { ChartAccessibility(e) }
    func fieldValue(_ e: Element) -> String? { Field.secret(e) ? nil : field?.element === e ? field?.edit.text ?? "" : texts.text(e) }

    func styledText(_ e: Element) -> LoomAccessibilityText? {
        guard e.kind == .text, !e.style.markdown.isEmpty || !e.style.spans.isNull else { return nil }
        if parsed.element !== e {
            let rich = e.textRuns
            let headers = rich.rich.runs.filter(\.opensHeader).compactMap { run in run.quote?.link.map { (range: NSRange(location: NSNotFound, length: 0), target: $0) } }
            parsed.element = e
            parsed.text = (rich.string as NSString, rich.rich.links + headers)
        }
        return parsed.text
    }
}

extension Screen {
    func describe(at time: Double) -> Double? {
        guard loom_access_active() else { return nil }
        let busy = busyNodes(at: time), nodes = accessNodes() + busy.nodes
        described = Dictionary(nodes.map { (Described(id: $0.id, part: $0.part), $0) }, uniquingKeysWith: { first, _ in first })
        for node in nodes { node.send() }
        return busy.next.map { max(0, $0 - time) }
    }

    func perform(_ id: UInt64, part: UInt32, action: UInt32, value: Double, text: String) {
        guard let action = Access.Action(rawValue: action), let node = described[Described(id: id, part: part)], let owner = node.screen else { return }
        if node.panel == nil, action == .focus || action == .edit || action == .select || action == .press && Field.takes(node.element) {
            guard owner.hasKeyboard() else { return }
            release(except: owner)
        }
        owner.perform(node, action, value: value, text: text)
    }
}
