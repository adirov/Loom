#if LOOM_PORTABLE && !os(Android)
import Foundation
import LoomCore
import CLoomBridge

extension Screen {
    static var rustKeys = LoomSwiftTrial.rustOnly || ProcessInfo.processInfo.environment["TG_RUST_KEYS"] != "0"
    private static var rustField = (identity: Value?.none, shown: RenderedField(session: .max - 1))
    private static var typesTime = false, typesEntry = false, typesCode = false
    private(set) static var pressesRustField = false
    static var composesInRust: Bool { rustTypist != nil && rustField.shown.marked != nil }

    static var rustTypist: Screen? { rustTypingScreen.flatMap { ($0.drawsRustPage || $0.rustFieldElement?.style.secretField.isEmpty == false) && $0.hostedPage != nil ? $0 : nil } }

    func publishRustField() {
        guard Self.rustTypist === self else { rustDragWindow = nil; return }
        guard let page = hostedPage?.handle, var answer = hostedPage?.observe([.string("editing")] + (rustDragWindow == nil ? [] : [.string("drag")])) else { return }
        guard !answer.isAtEnd else { rustDragWindow = nil; return Self.leaveRustField() }
        guard let lease = answer.integer(8), let size = answer.count() else { return }
        if rustDragWindow != nil, answer.byte() != 1 { rustDragWindow = nil }
        guard let fieldID = answer.integer(8) else { return }
        let identity = Value.list([page, fieldID, lease].map { .int(Int(truncatingIfNeeded: $0)) })
        (Self.typesTime, Self.typesEntry, Self.typesCode) = (size == 12, size == 44, size == 48)
        let changed = identity != Self.rustField.identity, session = Self.rustField.shown.session - (changed ? 1 : 0)
        defer { if changed && Self.rustField.identity == identity { top.releaseKeys(); hostFocus?(rustFieldElement) } }
        if Self.typesTime || Self.typesEntry || Self.typesCode {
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

    private func askRustField(_ question: [Value]) -> LoomRustReader? {
        Self.rustField.identity.flatMap { hostedPage?.observe([.string("editing"), $0] + question) }
    }

    static func rustCaret(_ session: UInt32, _ range: Range<Int>) -> CGRect? {
        guard let typist = rustTypist, session == rustField.shown.session, var answer = typist.askRustField([.int(range.lowerBound), .int(range.upperBound)]) else { return nil }
        return answer.rect().map(typist.placement.bounds)
    }

    static func rustIndex(_ session: UInt32, _ p: CGPoint) -> Int? {
        guard let typist = rustTypist, session == rustField.shown.session else { return nil }
        let p = typist.placement.inverse?.apply(p) ?? p
        guard var answer = typist.askRustField([.double(Double(p.x)), .double(Double(p.y)), .null]) else { return nil }
        return answer.count()
    }

    var asksRust: Bool { drawsRustPage && Self.rustKeys && hostedPage != nil && painter.field == nil && painter.timeEntry == nil && hostFocusTarget == nil }

    @discardableResult
    func findRustField(_ target: Value, _ found: Int) -> Bool {
        let last = Self.rustTypist
        takeRustKeys(except: self)
        Self.rustTypingScreen = self
        guard sendRust([[.int(16), target, .int(found)]]) else { if last !== self { Self.rustTypingScreen = nil }; return false }
        sendRust([[.int(19)]])
        return true
    }

    func answerRustWishes() {
        if let field = carried?.field, hasKeyboard(), findRustField(.string(field.id), 0) {
            fieldSelection = field.selection
            _ = runtime.pageSession?.adoptFrames(runtime)
        }
        carried = nil
        if leavesRust { leaveRust() }
        if let wanted = wantedFocus, asksRust, hasKeyboard() {
            wantedFocus = nil
            if let id = wanted.id { findRustField(.string(id), wanted.selectAll ? 1 : 0) } else if !holdsKeyboard, meta("typeFocus")?.asString.map({ findRustField(.string($0), 0) }) != true { findRustField(.string(""), 0) }
        }
        guard !wantedShakes.isEmpty, let page = hostedPage else { return }
        let wanted = wantedShakes
        wantedShakes = []
        wakeHostedPage()
        for item in wanted {
            switch item.whole ? LoomShakeMotion.wholePlan(id: item.id, in: runtime.root, silent: item.silent) : LoomShakeMotion.plan(id: item.id, in: runtime.root, silent: item.silent) {
            case .none: continue
            case .beep: Self.beep()
            case .codeFieldEmptyCell: findRustField(.string(item.id), 2)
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
                if let id = Self.rustField.identity?.asList?[1].asInt, hostedPage?.handles([found]).first?.id == id { findRustField(.string(item.id), 1) }
                Self.beep()
            }
        }
        redraw()
    }

    private func shakeInRust(_ id: String, whole: Bool, _ page: RustHostedPage) {
        _ = page.pointOut([.list([.int(1), .string(id), .bool(whole)])])
    }

    var rustCodeInput: (element: Element, field: RenderedField)? { Self.typesCode ? rustFieldElement.map { ($0, Self.rustField.shown) } : nil }

    var activeEditor: RenderedField? { isRustTyping && Self.rustField.identity != nil && !Self.rustField.shown.isSecret ? Self.rustField.shown : nil }
    var editorSession: UInt32? { Self.rustTypist === self && Self.rustField.identity != nil ? Self.rustField.shown.session : painter.field?.session }
    var rustFieldElement: Element? {
        guard Self.rustTypingScreen === self, let identity = Self.rustField.identity?.asList?[1].asInt,
              var answer = askRustField([.string("node")]), let node = answer.count() else { return nil }
        return hostedPage?.element(identity, Int32(truncatingIfNeeded: node))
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
        guard Self.rustKeys, painter.bar.target(at: p, in: self) == nil, !hostKeepsFocus(at: p), child(p) == nil else { return false }
        takeRustKeys(except: self)
        guard drawsRustPage, hostedPage != nil, painter.field == nil, painter.timeEntry == nil else { return false }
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
        let prior = rustTypingScreen
        rustTypingScreen = nil
        guard rustField.identity != nil else { return }
        prior?.hostFocus?(nil)
        rustField = (nil, RenderedField(session: rustField.shown.session))
        RenderWindows.current.publish(RenderedField(session: 0))
    }

    func rustKey(_ name: String, modifiers: UInt32, window: (() -> Bool)?, reserved: Bool = false) {
        let composing = Self.rustTypist === self && Self.composesInRust
        let held = Self.rustTypist === self && top.keepsKey(name, modifiers: modifiers, session: Self.rustField.shown.session, marked: composing)
        guard let takes = reserved || focused == nil ? reserved : hostedPage?.focusTakes(name) else { return }
        if !held, !takes, documentTakes(name, typedInto: rustFieldElement, modifiers: modifiers, window: window) == true { return }
        let flags = [(1, 17), (2, 18), (4, 19), (16, 20)].reduce(UInt32(0)) { modifiers & $1.0 != 0 ? $0 | 1 << $1.1 : $0 }
        if name == "tab" {
            if Self.rustTypist === self, Self.typesCode, sendRust([[.int(11), .string(name), .null, .int(Int(flags))]]) { return }
            if composing { sendRust([[.int(15)]]) }
            let back = modifiers & 1 != 0
            if hostedPage?.observe([.string("tabBoundary"), .bool(back)])?.firstFlag == true, handOverTab(back: back) { return }
            takeRustKeys(except: self)
            Self.rustTypingScreen = self
            sendRust([[.int(5), .bool(!back)], [.int(19)]])
            sendRust([[.int(15)]], followsTab: true)
            if let focused { hostFocus?(focused) }
            return
        }
        if Self.rustTypist === self, let editor = Self.rustField.identity {
            if !Self.typesTime, !Self.typesEntry, name != "escape" || rustDragWindow == nil,
               !composing || name == "enter", let take = hostFieldCommand(name, modifiers: modifiers) {
                if composing {
                    guard sendRust([[.int(15)]]), Self.rustField.identity == editor else { return }
                }
                guard !take(), Self.rustField.identity == editor else { return }
            }
            let before = rustSelection, hostBusy = name == "enter" && hosting.map { $0.parent.isBusy($0.element) } == true
            sendRust([[.int(11), .string(name), name.count == 1 ? .string(name) : .null, .int(Int(flags) | (hostBusy ? 1 << 31 : 0))]])
            return offerRustSelection(unless: before)
        }
        if !takes { return page(name, back: modifiers & 1 != 0, repeats: modifiers & 32 != 0) }
        if let frame = focusRing?.frame { menuPoint = CGPoint(x: frame.midX, y: frame.midY) }
        sendRust([[.int(4), .string(name), .bool(modifiers & 32 != 0)]], modifiers: flags)
    }

    func rustEdit(_ kind: UInt32, session: UInt32, range: Range<Int>?, text: String, selected: Range<Int>?) {
        guard Self.rustTypist === self, Self.rustField.identity != nil, session == 0 || session == Self.rustField.shown.session else { return }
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
    private func sendRust(_ events: [[Value]], modifiers: UInt32 = 0, followsTab: Bool = false) -> Bool {
        defer { redraw() }
        let edit = !followsTab && events.first?.first?.asInt.map { (11...15).contains($0) || $0 == 18 || $0 == 21 } == true
        guard let data = hostedPage?.send(events, at: .zero, modifiers: modifiers, editor: edit ? Self.rustField.identity : nil), data.count > 4, events.first?.first != .int(5) else { return false }
        return receiveRust(data, at: 4)
    }

    func receiveRust(_ data: [UInt8], at offset: Int) -> Bool {
        var answer = LoomRustReader(data, start: offset)
        guard let flags = answer.byte() else { return false }
        rustDragWindow = nil
        if flags & 2 != 0, let text = answer.text(), offset != 4 { _ = Self.copyVisible(text) }
        if flags & 64 != 0 { Self.beep() }
        if flags & 8 != 0 { Self.leaveRustField() } else { publishRustField() }
        if flags & 128 != 0, let name = answer.text(), let text = answer.text() { typed?(name, text, Int(Self.rustField.shown.caret)) }
        if flags & 16 != 0 { returned?() }
        return flags & 1 != 0
    }
}
#endif
