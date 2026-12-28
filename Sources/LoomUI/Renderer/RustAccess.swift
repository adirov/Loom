import Foundation
import LoomCore
#if LOOM_PORTABLE && !os(Android)
import CLoomBridge
#endif

extension Screen {
    private func isReadable(_ sensitive: Bool) -> Bool { !(isOutsideAccess && !hidesHostedViews || isWithheld(sensitive)) }

    func access(_ focus: Element?, readsSensitive: Bool) -> Access {
        Access(screen: self, type: type, field: painter.field, timeEntry: painter.timeEntry, focus: focus, texts: painter.texts, readsSensitive: readsSensitive,
               hidesText: sequence(first: self, next: \.parent).contains(where: \.isSecret), leavesOut: { [painter, hostLeavesOut] in painter.isHosted($0) || hostLeavesOut($0) }, place: { self.stableLayer($0).then(self.placement) },
               embedded: { self.documents(in: $0).filter { $0.isReadable(readsSensitive) } })
    }

    #if LOOM_PORTABLE && !os(Android)
    func finishRustPage(at time: Double) {
        answerRustWishes()
        if LoomSwiftTrial.rustOnly, Self.rustTypist == nil { publish() } else { publishRustField() }
        if parent == nil { (GlassHost.size, GlassHost.scale) = (size, scale) }
        sound?.didRender()
        if hostedPage != nil, parent == nil, let next = describe(at: time) { RenderWindows.current.wake(after: next) }
    }

    func rustNodes(_: Element?, readsSensitive: Bool, in area: CGRect) -> [Access.Node]? {
        guard drawsRustPage, let owner = hostedPage, let page = owner.handle else { return nil }
        if owner.holdsLists, !runtime.root.rendered { wakeForReading() }
        guard reorder == nil, let inside = placement.inverse?.bounds(area),
              let bytes = try? loom_page_told(page, readsSensitive, Double(inside.minX), Double(inside.minY), Double(inside.width), Double(inside.height)).bytes() else { return [] }
        var reader = LoomRustReader(bytes, start: 5), nodes: [Access.Node] = [], inputs: [Element] = []
        if document.nodes.contains(where: { Self.tabKinds.contains($0.kind) }) { forEachVisibleField(pickers: true) { inputs.append($0) } }
        let fields = Dictionary(owner.handles(inputs).map { ($0.id, $0.element) }, uniquingKeysWith: { first, _ in first })
        for case let .list(row) in reader.values() ?? [] {
            if row.count == 6 {
                guard let name = row[0].asString, let child = nested[name], child.parent === self, child.isReadable(readsSensitive),
                      let element = child.hostElement, !hostLeavesOut(element) else { continue }
                let frame = CGRect(x: row[2].asDouble ?? 0, y: row[3].asDouble ?? 0, width: row[4].asDouble ?? 0, height: row[5].asDouble ?? 0)
                var inner = child.accessNodes(readsSensitive: readsSensitive, in: placement.bounds(frame), isEmbedded: true)
                if row[1].isTruthy { for i in inner.indices where !inner[i].busy { inner[i].markBusy(spokenWord("Loading")) } }
                nodes += inner
            } else if let node = rustNode(row, owner, page, input: row.first?.asInt.flatMap { fields[$0] }) { nodes.append(node) }
        }
        return nodes
    }

    private func rustNode(_ row: [Value], _ owner: RustHostedPage, _ page: UInt64, input: Element?) -> Access.Node? {
        let whole = row.map { UInt64(bitPattern: Int64($0.asInt ?? 0)) }, numbers = row.map { $0.asDouble ?? 0 }, texts = row.map { $0.asString ?? "" }, flags = row.map { if case let .bool(on) = $0 { on } else { Bool?.none } }
        guard (16...18).contains(row.count), let role = Access.Role(rawValue: UInt32(whole[2])), let range = row[11].asList?.compactMap(\.asDouble), let names = row[15].asList?.compactMap(\.asString) else { return nil }
        var node = Access.Node(element: input ?? runtime.root, screen: self, part: UInt32(whole[1]), role: role, frame: placement.bounds(CGRect(x: numbers[7], y: numbers[8], width: numbers[9], height: numbers[10])),
                               label: texts[12], value: texts[13], help: texts[14], enabled: flags[4] == true, on: flags[5], selected: flags[6], range: range.count == 3 ? (range[0], range[1], range[2]) : nil,
                               allowed: .init(rawValue: UInt32(whole[3])), actions: .init(hostedNames: names), link: row.count == 17 ? row[16].asString : nil, owner: owner, hostedID: 1 << 61 | (page & 0xffff) << 40 | whole[0])
        node.focused = row.count == 17 && flags[16] == true
        if let e = input, e.kind == .timePicker {
            if node.part != 0 || e.style.accessibilityLabel.isEmpty { node.label = spokenWord(node.label) }
            if let entry = painter.timeEntry, entry.element === e { node.focused = entry.index == Int(node.part) - 1 }
        } else if let e = input, role != .scrollBar {
            node.owner = nil
            if e.kind == .codeField, painter.field?.element === e, !Field.secret(e) {
                let entry = painter.digits(e).entry, index = Int(node.part) - 1
                node.focused = entry.focused == index
                node.value = node.part == 0 ? entry.code : entry.text(at: index)
            } else if node.part == 0, painter.field?.element === e { node.focused = true; node.text = access(e, readsSensitive: true).fieldText(e) }
            if e.kind == .tokenField, node.part != 0, painter.field?.element === e { node.selected = painter.field?.token == node.part }
            return node
        }
        if row.count == 18 { (node.jump, node.horizontal) = (numbers[16], flags[17] == true) }
        node.act = { [weak self, weak root = frameRoot, identity = whole[0], part = node.part, enabled = node.enabled] action, value in
            guard let self, hostedPage === owner, owner.handle == page else { return }
            if role == .scrollBar, action != .reveal {
                guard enabled, let root, isDrawn(with: root), isReadable(true), !isBusy(runtime.root),
                      action == .increment || action == .decrement || action == .edit && value.isFinite else { return }
                let target: Value = action == .edit ? .double(value) : .string(action == .increment ? "increment" : "decrement")
                if owner.turnScrollBar(identity, to: target) { redraw() }
                return
            }
            let place = loom_page_told_place(page, identity)
            wakeHostedPage()
            guard place != .max, let e = element(Int32(truncatingIfNeeded: place >> 32), UInt32(truncatingIfNeeded: place)),
                  var now = access(nil, readsSensitive: true).nodes(runtime.root, in: placement.bounds(CGRect(origin: .zero, size: size))).first(where: { $0.element === e && $0.part == part }), now.role == role, now.names == names else { return }
            now.enabled = now.enabled && enabled
            perform(now, action, value: value, text: "")
            guard let index = action == .named ? UInt32(exactly: value) : action == .reveal ? part : nil, loom_page_follow_told(page, identity, action == .named, index) else { return }
            _ = owner.readMotion()
            redraw()
        }
        return node
    }

    func element(_ node: Int32, _ name: UInt32) -> Element? {
        var left = name & 4095
        func find(_ e: Element, _ outer: UInt32) -> Element? {
            let row = outer != 0 ? outer : e.parent?.kind == .forEach ? UInt32(truncatingIfNeeded: (e.locals.last?.asInt ?? -1) + 1) : 0
            if e.node == node, row == name >> 12 {
                if left == 0 { return e }
                left -= 1
            }
            return e.children.lazy.map { find($0, row) }.first(where: { $0 != nil }) ?? nil
        }
        return find(runtime.root, 0)
    }
    #else
    func rustNodes(_: Element?, readsSensitive _: Bool, in _: CGRect) -> [Access.Node]? { nil }
    #endif
}
