import Foundation

extension LoomRustSession {
    public static let redacted = "<redacted>"

    public var secretSlots: Set<Int> {
        var out = document.secretSlots
        func visit(_ e: Element) {
            if e.storedStyle.secure, let b = e.storedStyle.binding, b >= 0, Int(b) < document.state.count { out.insert(Int(b)) }
            for c in e.children { visit(c) }
        }
        if let root = root { visit(root) }
        return out
    }

    public var secretSlotNames: Set<String> {
        Set(secretSlots.map { document.state[$0].name })
    }

    public func redactor() -> LoomRedactor {
        var names: Set<String> = []
        var secrets: [String] = []
        for slot in secretSlots {
            let name = document.state[slot].name
            names.insert(name)
            if case let .string(value)? = value(of: name), !value.isEmpty { secrets.append(value) }
        }
        return LoomRedactor(slots: names, secrets: secrets)
    }
}

public struct LoomRedactor {
    public let slots: Set<String>
    public let secrets: [String]

    public var isEmpty: Bool { slots.isEmpty && secrets.isEmpty }

    public func slot(_ name: String, _ value: Value) -> Value {
        guard slots.contains(name) else { return self.value(value) }
        if case let .string(s) = value, s.isEmpty { return value }
        return value == .null ? value : .string(LoomRustSession.redacted)
    }

    public func text(_ s: String) -> String {
        guard !s.isEmpty, !secrets.isEmpty else { return s }
        for secret in secrets where s == secret || (secret.count >= 3 && s.contains(secret)) {
            return LoomRustSession.redacted
        }
        return s
    }

    public func value(_ v: Value) -> Value {
        guard !secrets.isEmpty else { return v }
        switch v {
        case let .string(s): return .string(text(s))
        case let .list(l): return .list(l.map { value($0) })
        case let .record(r): return .record(LoomRecord(r.dictionary.mapValues { value($0) }))
        case let .spans(s): return text(s.string) == s.string ? v : .string(LoomRustSession.redacted)
        default: return v
        }
    }
}
