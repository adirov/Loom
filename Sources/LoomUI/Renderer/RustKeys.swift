#if os(Linux) || os(Windows)
import Foundation
import LoomCore

extension Screen {
    static let rustKeys = ProcessInfo.processInfo.environment["TG_RUST_KEYS"] == "1"

    private static let rustKeyCodes: [String: Int] = [
        "left": 123, "right": 124, "down": 125, "up": 126, "escape": 53, "pageup": 116, "pagedown": 121, "home": 115,
        "end": 119, "enter": 36, "backspace": 51, "delete": 117, "a": 0, "x": 7, "c": 8, "z": 6, "y": 16,
    ]

    static var rustTypist: Screen? { rustTypingScreen.flatMap { $0.drawsRustPage && $0.hostedPage != nil ? $0 : nil } }

    func publishRustField() {
        if Self.rustTypist === self { RenderWindows.current.publish(RenderedField(session: .max - 1)) }
    }

    func pressRustField(_ p: CGPoint) -> Bool {
        guard Self.rustKeys else { return false }
        let field = drawsRustPage && hostedPage != nil ? hit(p) { $0.kind == .textField && !$0.style.disabled }?.element : nil
        if let typist = Self.rustTypist, typist !== self || field == nil {
            typist.focusRustField(nil)
            Self.rustTypingScreen = nil
            RenderWindows.current.publish(RenderedField(session: 0))
        }
        guard let field else { return false }
        var fields: [Element] = []
        func gather(_ e: Element) {
            if e.kind == .textField { fields.append(e) }
            e.children.forEach(gather)
        }
        gather(runtime.root)
        Self.rustTypingScreen = self
        focusRustField(fields.firstIndex { $0 === field }, at: p)
        return true
    }

    private func focusRustField(_ place: Int?, at point: CGPoint? = nil) {
        var event: [Value] = [.int(16), .int(place ?? -1)]
        if let point { event += [.double(Double(point.x)), .double(Double(point.y))] }
        sendRust([event])
    }

    func rustKey(_ name: String, modifiers: UInt32) {
        if name == "tab" { return sendRust([[.int(5), .bool(modifiers & 1 == 0)]]) }
        guard let code = Self.rustKeyCodes[name] else { return }
        var flags = 0
        if modifiers & 1 != 0 { flags |= 1 << 17 }
        if modifiers & 2 != 0 { flags |= 1 << 18 }
        if modifiers & 4 != 0 { flags |= 1 << 19 }
        if modifiers & 16 != 0 { flags |= 1 << 20 }
        sendRust([[.int(11), .int(code), name.count == 1 ? .string(name) : .null, .int(flags)]])
    }

    func rustEdit(_ kind: UInt32, text: String, selected: Range<Int>?) {
        switch kind {
        case 0: sendRust([[.int(12), .string(text)]])
        case 1:
            let end = text.utf16.count
            sendRust([[.int(14), .string(text), .int(selected?.lowerBound ?? end), .int(selected?.upperBound ?? end)]])
        case 2: sendRust([[.int(15)]])
        case 4: sendRust([[.int(13), .string(text)]])
        default: break
        }
    }

    private func sendRust(_ events: [[Value]]) {
        defer { redraw() }
        guard let data = hostedPage?.send(events, at: .zero, modifiers: 0), data.count > 5, events.first?.first != .int(5) else { return }
        var at = 5
        func number() -> Int? {
            guard at + 4 <= data.count else { return nil }
            defer { at += 4 }
            return (0..<4).reduce(0) { $0 | Int(data[at + $1]) << (8 * $1) }
        }
        func string() -> String? {
            guard let length = number(), length <= data.count - at else { return nil }
            defer { at += length }
            return String(decoding: data[at..<at + length], as: UTF8.self)
        }
        if data[4] & 2 != 0 {
            guard let copied = string() else { return }
            _ = Self.copyVisible(copied)
        }
        if data[4] & 4 != 0, let slot = number(), let typed = string() { _ = runtime.set(slot: slot, .string(typed)) }
    }
}
#endif
