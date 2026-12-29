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
    func finishRustPage(at time: Double, on canvas: Canvas) {
        answerRustWishes()
        if LoomSwiftTrial.rustOnly, Self.rustTypist == nil { publish() } else { publishRustField() }
        if parent == nil { (GlassHost.size, GlassHost.scale) = (size, scale) }
        renderPageMedia { screen in
            if screen.hostedPage?.sendMediaEvents() == true { redraw() }
            guard screen.isDrawn(with: frameRoot ?? self), screen.drawsRustPage, !screen.isSecret, !screen.overlayEffects.isIdle else { return }
            if let wake = screen.hostEffects(at: time)?(canvas.moved(screen.placement)) { screen.painter.again(wake); screen.painter.asksFrame(wake) }
            for then in screen.overlayEffects.takeFinished() { then() }
        }
        if hostedPage != nil, parent == nil, let next = describe(at: time) { RenderWindows.current.wake(after: next) }
    }

    func rustNodes(readsSensitive: Bool, in area: CGRect) -> [Access.Node]? {
        let protected = isReadSecretly
        guard drawsRustPage || protected, let owner = hostedPage, let page = owner.handle else { return protected ? [] : nil }
        guard reorder == nil, let inside = placement.inverse?.bounds(area) else { return [] }
        let reply = protected ? owner.observe([.string("protectedAccess"), .double(inside.minX), .double(inside.minY), .double(inside.width), .double(inside.height)])
            : try? LoomRustReader(loom_page_told(page, readsSensitive, inside.minX, inside.minY, inside.width, inside.height).bytes())
        var nodes: [Access.Node] = []
        guard var reader = reply, let revision = reader.integer(8), let length = reader.count(), var table = reader.slice(length),
              table.integer(5) == 0x063149504c, let rows = table.values(), table.isAtEnd else { return [] }
        let policy = !protected && hostingView?.trust == .app ? hostingView?.accessibilityRowProxyPolicy?() : nil
        let proxy = policy.flatMap { hostingView?.element(id: $0.id) }.flatMap { owner.handles([$0]).first }
        for case let .list(row) in rows {
            if row.count == 6 {
                guard let name = row[0].asString, let child = nested[name], child.parent === self, child.isReadable(readsSensitive),
                      let element = child.hostElement, !hostLeavesOut(element) else { continue }
                let frame = CGRect(x: row[2].asDouble ?? 0, y: row[3].asDouble ?? 0, width: row[4].asDouble ?? 0, height: row[5].asDouble ?? 0)
                var inner = child.accessNodes(readsSensitive: readsSensitive, in: placement.bounds(frame), isEmbedded: true)
                if row[1].isTruthy { for i in inner.indices where !inner[i].busy { inner[i].markBusy(spokenWord("Loading")) } }
                nodes += inner
            } else if var node = rustNode(row, owner, page, revision, readsSensitive, inside, &reader) {
                if let proxy, let policy, node.hostedInstance == UInt64(truncatingIfNeeded: proxy.id) {
                    guard !hostLeavesOut(proxy.element) else { continue }
                    if policy.includes, let model = policy.model { (node.proxy, node.proxyModel) = ((policy.id, page), model) }
                }
                if node.hostedInstance.flatMap({ hostingView?.hostsControl($0) }) != true { nodes.append(node) }
            } else { return [] }
        }
        return reader.isAtEnd ? nodes : []
    }

    private func rustNode(_ row: [Value], _ owner: RustHostedPage, _ page: UInt64, _ revision: UInt64, _ sensitive: Bool, _ area: CGRect, _ speech: inout LoomRustReader) -> Access.Node? {
        let whole = row.map { UInt64(bitPattern: Int64($0.asInt ?? 0)) }, numbers = row.map { $0.asDouble ?? 0 }, texts = row.map { $0.asString ?? "" }, flags = row.map { if case let .bool(on) = $0 { on } else { Bool?.none } }
        guard (16...18).contains(row.count), let role = Access.Role(rawValue: UInt32(whole[2])), let range = row[11].asList?.compactMap(\.asDouble), let offers = row[15].asList else { return nil }
        var node = Access.Node(element: runtime.root, screen: self, part: UInt32(whole[1]), role: role, frame: placement.bounds(CGRect(x: numbers[7], y: numbers[8], width: numbers[9], height: numbers[10])),
                               label: texts[12], value: texts[13], help: texts[14], enabled: flags[4] == true, on: flags[5], selected: flags[6], range: range.count == 3 ? (range[0], range[1], range[2]) : nil,
                               allowed: .init(rawValue: UInt32(whole[3])), actions: .init(hostedNames: offers.compactMap { ($0.asList?.last ?? $0).asString }), link: row.count == 17 ? row[16].asString : nil, owner: owner, hostedID: 1 << 61 | (page & 0xffff) << 40 | whole[0], hostedInstance: whole[0])
        node.focused = row.count == 17 && flags[16] == true
        if whole[3] & (1 << 31) != 0 { node.allowed.remove(.init(rawValue: 1 << 31)); node.label = spokenWord(node.label) }
        if node.allowed.contains(.select) {
            guard let runs = LoomFieldTextRuns(reading: &speech), let focused = speech.byte() else { return nil }
            node.text = FieldSpeech(runs: runs)
            if focused == 1 {
                guard let a = speech.count(), let b = speech.count(), let c = speech.count(), let d = speech.count(), let count = speech.count(), count <= runs.runs.count else { return nil }
                node.text?.selection = (.init(run: a, character: b), .init(run: c, character: d))
                for _ in 0..<count {
                    if speech.byte() == 0 { node.text?.boxes.append(nil); continue }
                    guard let rect = speech.rect(), let characters = speech.items(minimum: 16, { $0.size() }) else { return nil }
                    node.text?.boxes.append(.init(frame: placement.bounds(rect), characters: characters.map { (Double($0.width), Double($0.height)) }))
                }
            }
        }
        if row.count == 18 { (node.jump, node.horizontal) = (numbers[16], flags[17] == true) }
        node.act = { [weak self, weak root = frameRoot, identity = whole[0], part = node.part, input = node.allowed.contains(.focus)] action, value, text in
            guard let self, !isReadSecretly, hostedPage === owner, owner.handle == page, let root, isDrawn(with: root), isReadable(sensitive), !isBusy(runtime.root) else { return }
            let index = Int(loom_access_index(value, offers.count))
            let given = action == .named && offers.indices.contains(index) ? offers[index] : .string(value.isFinite && input && action == .edit ? String(value) : text)
            let args: [Value] = [.int(Int(truncatingIfNeeded: identity)), .bool(sensitive), .int(Int(action.rawValue)), value.isFinite ? .double(value) : .null, given,
                                 .double(area.minX), .double(area.minY), .double(area.width), .double(area.height), .double(owner.now)]
            var link: String?
            guard runtime.pageSession?.access(page, revision: revision, part: part, command: 14, arguments: args, reply: { link = $0.text() }) == true else { return }
            _ = owner.readMotion(turnedAt: owner.now)
            if let link, !link.isEmpty { open(link: link) }
            if input { takeRustKeys(except: self); Self.rustTypingScreen = self }
            publishRustField(); redraw()
        }
        return node
    }
    #else
    func rustNodes(readsSensitive _: Bool, in _: CGRect) -> [Access.Node]? { nil }
    #endif
}
