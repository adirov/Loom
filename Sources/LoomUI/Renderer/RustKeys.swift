#if LOOM_PORTABLE && !os(Android)
import Foundation
import LoomCore
import CLoomBridge

extension Screen {
    static var rustKeys = LoomSwiftTrial.rustOnly || ProcessInfo.processInfo.environment["TG_RUST_KEYS"] != "0"
    private static var rustField = (identity: UInt64?.none, shown: RenderedField(session: .max - 1)), typesEntry = false, typesCode = false
    private(set) static var pressesRustField = false
    static var composesInRust: Bool { rustTypist != nil && rustField.shown.marked != nil }

    static var rustTypist: Screen? { rustTypingScreen.flatMap { $0.drawsRustPage && $0.hostedPage != nil ? $0 : nil } }

    func publishRustField() {
        guard Self.rustTypist === self else { rustDragWindow = nil; return }
        guard case (var answer, let size)? = askRustField([], checkingDrag: rustDragWindow != nil) else { rustDragWindow = nil; Self.rustField.identity = nil; return RenderWindows.current.publish(RenderedField(session: 0)) }
        if rustDragWindow != nil, answer.byte() != 1 { rustDragWindow = nil }
        guard let identity = answer.integer(8) else { return }
        (Self.typesEntry, Self.typesCode) = (size == 44, size == 48)
        let session = identity == Self.rustField.identity ? Self.rustField.shown.session : Self.rustField.shown.session - 1
        if size == 12 || Self.typesEntry || Self.typesCode {
            let frame = answer.rect().map(placement.bounds) ?? .zero, caret = Self.typesCode ? UInt32(answer.count() ?? 0) : 0
            Self.rustField = (identity, RenderedField(session: session, isSecret: true, anchor: caret, caret: caret, frame: frame))
            return RenderWindows.current.publish(Self.rustField.shown)
        }
        guard let text = answer.text(), let secret = answer.count(), let anchor = answer.count(), let caret = answer.count(), let from = answer.count(), let to = answer.count(),
              let undo = answer.count(), let frame = answer.rect() else { return }
        let field = RenderedField(session: session, text: text, isSecret: secret != 0, anchor: UInt32(anchor), caret: UInt32(caret),
                                  marked: from == UInt32.max ? nil : UInt32(from)..<UInt32(to), frame: placement.bounds(frame))
        Self.rustField = (identity, field)
        RenderWindows.current.publish(field)
        trace(field, undo: undo)
    }

    private func askRustField(_ question: [Value], checkingDrag: Bool = false) -> (reader: LoomRustReader, size: Int)? {
        hostedPage?.send([[.int(17)] + (checkingDrag ? [.string("drag")] : question)], at: .zero, modifiers: 0).map { (LoomRustReader($0, start: 4), $0.count - (checkingDrag ? 1 : 0)) }
    }

    static func rustCaret(_ session: UInt32, _ range: Range<Int>) -> CGRect? {
        guard let typist = rustTypist, session == rustField.shown.session, var answer = typist.askRustField([.int(range.lowerBound), .int(range.upperBound)])?.reader else { return nil }
        return answer.rect().map(typist.placement.bounds)
    }

    static func rustIndex(_ session: UInt32, _ p: CGPoint) -> Int? {
        guard let typist = rustTypist, session == rustField.shown.session else { return nil }
        let p = typist.placement.inverse?.apply(p) ?? p
        guard var answer = typist.askRustField([.double(Double(p.x)), .double(Double(p.y)), .null])?.reader else { return nil }
        return answer.count()
    }

    var asksRust: Bool { drawsRustPage && Self.rustKeys && hostedPage?.takesKeys == true && painter.field == nil && painter.timeEntry == nil && focused == nil }

    @discardableResult
    private func findRustField(_ id: String, _ found: Int) -> Bool {
        let last = Self.rustTypist
        if last !== self { takeRustKeys(except: self) }
        Self.rustTypingScreen = self
        guard sendRust([[.int(16), .string(id), .int(found)]]) else {
            if last !== self { Self.rustTypingScreen = nil }
            return false
        }
        sendRust([[.int(19)]])
        return true
    }

    func answerRustWishes() {
        if leavesRust { leaveRust() }
        if let wanted = wantedFocus, asksRust, hasKeyboard() {
            wantedFocus = nil
            if let id = wanted.id { findRustField(id, wanted.selectAll ? 1 : 0) } else if !holdsKeyboard, meta("typeFocus")?.asString.map({ findRustField($0, 0) }) != true { findRustField("", 0) }
        }
        guard !wantedShakes.isEmpty, let page = hostedPage?.handle else { return }
        let wanted = wantedShakes
        wantedShakes = []
        wakeHostedPage()
        for item in wanted {
            switch item.whole ? LoomShakeMotion.wholePlan(id: item.id, in: runtime.root, silent: item.silent) : LoomShakeMotion.plan(id: item.id, in: runtime.root, silent: item.silent) {
            case .none: continue
            case .beep: Self.beep()
            case .codeFieldEmptyCell: findRustField(item.id, 2)
            case let .element(_, beep), let .whole(_, beep):
                shakeInRust(item.id, whole: item.whole, page)
                if beep { Self.beep() }
            case let .input(found, silent) where !silent && !found.style.disabled && Field.secret(found):
                painter.shakes.begin(found, at: clock.now)
                _ = focus(found, selectAll: true)
                Self.beep()
            case let .input(found, silent):
                shakeInRust(item.id, whole: false, page)
                guard !silent else { continue }
                if rustFieldElement === found { findRustField(item.id, 1) }
                Self.beep()
            }
        }
        redraw()
    }

    private func shakeInRust(_ id: String, whole: Bool, _ page: UInt64) {
        let packet = LoomRustPacket(.list([.list([.int(1), .string(id), .bool(whole), .double(clock.now)])])).bytes
        _ = try? loom_page_point_out(page, packet, packet.count).bytes()
    }

    private var rustFieldElement: Element? {
        guard Self.rustTypist === self, let identity = Self.rustField.identity, let page = hostedPage?.handle else { return nil }
        let place = loom_page_told_place(page, identity)
        return place == .max ? nil : element(Int32(truncatingIfNeeded: place >> 32), UInt32(truncatingIfNeeded: place))
    }

    func leaveRust() {
        leavesRust = false
        guard let typist = Self.rustTypist, sequence(first: typist, next: \.enclosing).contains(where: { $0 === self }) else { return }
        takeRustKeys()
    }

    private var rustSelection: String? {
        let field = Self.rustField.shown
        guard Self.offerSelection != nil, Self.rustTypist === self, Self.rustField.identity != nil, !field.isSecret, field.anchor != field.caret else { return nil }
        let start = min(field.anchor, field.caret), end = max(field.anchor, field.caret)
        guard end <= field.text.utf16.count else { return nil }
        return (field.text as NSString).substring(with: NSRange(Int(start)..<Int(end)))
    }

    func offerRustSelection(unless previous: String? = nil) {
        if let text = rustSelection, text != previous { Self.offerSelection?(text) }
    }

    func takeRustKeys(except current: Screen? = nil) {
        guard let typist = Self.rustTypist, typist !== current else { return }
        typist.sendRust([[.int(16), .int(-1)]])
        Self.leaveRustField()
    }

    func pressRustField(_ p: CGPoint, clicks: Int, modifiers: UInt32) -> Bool {
        Self.pressesRustField = false
        guard Self.rustKeys, painter.bar.target(at: p, in: self) == nil, !hostKeepsFocus(at: p) else { return false }
        if Self.rustTypist != nil, Self.rustTypist !== self, child(p) != nil { return false }
        takeRustKeys(except: self)
        guard drawsRustPage, hostedPage?.takesKeys == true, painter.field == nil, painter.timeEntry == nil else { return false }
        Self.rustTypingScreen = self
        Self.pressesRustField = sendRust([[.int(16), .null, .double(Double(p.x)), .double(Double(p.y)), .int(clicks), .bool(modifiers & 1 != 0)]])
        if Self.pressesRustField { (wantedFocus, leavesRust) = (nil, false) }
        return Self.pressesRustField
    }

    func dragRustEntry(_ p: CGPoint, modifiers: UInt32) {
        guard Self.pressesRustField, Self.typesEntry, Self.rustTypist === self else { return }
        sendRust([[.int(21), .double(Double(p.x)), .double(Double(p.y)), .bool(modifiers & 1 != 0)]])
    }

    private static func leaveRustField() {
        rustTypingScreen = nil
        guard rustField.identity != nil else { return }
        rustField = (nil, RenderedField(session: rustField.shown.session))
        RenderWindows.current.publish(RenderedField(session: 0))
    }

    func rustKey(_ name: String, modifiers: UInt32, window: (() -> Bool)?) {
        if !Self.composesInRust, window?() == true { return }
        let flags = [(1, 17), (2, 18), (4, 19), (16, 20)].reduce(UInt32(0)) { modifiers & $1.0 != 0 ? $0 | 1 << $1.1 : $0 }
        if name == "tab" {
            if Self.typesCode, sendRust([[.int(11), .string(name), .null, .int(Int(flags))]]) { return }
            if Self.composesInRust { sendRust([[.int(15)]]) }
            sendRust([[.int(5), .bool(modifiers & 1 == 0)], [.int(19)]])
            return _ = sendRust([[.int(15)]])
        }
        if Self.rustField.identity != nil {
            let before = rustSelection
            sendRust([[.int(11), .string(name), name.count == 1 ? .string(name) : .null, .int(Int(flags))]])
            return offerRustSelection(unless: before)
        }
        sendRust([[.int(4), .string(name), .bool(modifiers & 32 != 0)]], modifiers: flags)
        for (e, does) in hostedPage?.takeCalls("keys") ?? [] {
            switch does {
            case let .bool(up): step(e, by: up ? 1 : -1)
            case let .int(index): e.kind == .stepSlider ? chooseStep(Double(index), in: e) : pick(e, index)
            default: press(e, flipping: e.kind == .toggle ? e : nil)
            }
        }
    }

    func rustEdit(_ kind: UInt32, session: UInt32, range: Range<Int>?, text: String, selected: Range<Int>?) {
        guard session == 0 || session == Self.rustField.shown.session else { return }
        let place = range.map { [Value.int($0.lowerBound), .int($0.upperBound)] } ?? [], end = text.utf16.count
        switch kind {
        case 0: sendRust([[.int(12), .string(text)] + place])
        case 1: sendRust([[.int(14), .string(text)] + place + [.int(selected?.lowerBound ?? end), .int(selected?.upperBound ?? end)]])
        case 2: sendRust([[.int(15)]])
        case 3: sendRust([[.int(18)] + place])
        case 4: sendRust([[.int(13), .string(text)]])
        default: break
        }
    }

    @discardableResult
    private func sendRust(_ events: [[Value]], modifiers: UInt32 = 0) -> Bool {
        defer { redraw() }
        guard let data = hostedPage?.send(events, at: .zero, modifiers: modifiers), data.count > 4, events.first?.first != .int(5) else { return false }
        return receiveRust(data, at: 4)
    }

    func receiveRust(_ data: [UInt8], at offset: Int) -> Bool {
        var answer = LoomRustReader(data, start: offset)
        guard let flags = answer.byte() else { return false }
        rustDragWindow = nil
        if flags & 2 != 0, let text = answer.text() { _ = Self.copyVisible(text) }
        if flags & 4 != 0, let slot = answer.count(), let text = answer.text() { _ = runtime.set(slot: slot, .string(text)) }
        var kept: (name: String, text: String)?
        if flags & 128 != 0, let name = answer.text(), let text = answer.text() { kept = (name, text) }
        if flags & 32 != 0 {
            wakeHostedPage()
            var pickers: [Element] = []
            runtime.root.forEachInSubtree { e in
                if [.timePicker, .keyEntry, .codeField].contains(e.kind) { pickers.append(e) }
            }
            for _ in 0..<(answer.count() ?? 0) {
                guard let place = answer.count(), let kind = answer.byte(), let value = answer.value(), let field = kind == 4 ? rustFieldElement : pickers.dropFirst(place).first else { break }
                switch kind {
                case 1: submit(field, value.text)
                case 2, 4: (kind == 2 ? field.style.onChange : field.style.onRemove).map { runtime.perform(action: $0, on: field, arguments: [value]) }
                case 3: keep(field, value.fields?["code"]?.text ?? "", kind: value.fields?["kind"]?.text ?? "")
                default: change(field, value)
                }
            }
            hostedPage?.follow(runtime)
        }
        if flags & 64 != 0 { Self.beep() }
        if flags & 8 != 0 { Self.leaveRustField() } else { publishRustField() }
        if let kept {
            painter.texts[.id(kept.name)] = kept.text
            typed?(kept.name, kept.text, Int(Self.rustField.shown.caret))
        }
        if flags & 16 != 0 { returned?() }
        return flags & 1 != 0
    }
}
#endif
