import CLoomBridge
import Foundation

public struct LoomTimeValue: Equatable {
    public var hours: Int
    public var minutes: Int
    public var seconds: Int?

    public init(hours: Int, minutes: Int, seconds: Int? = nil) {
        self.hours = hours
        self.minutes = minutes
        self.seconds = seconds
    }

    public init(_ value: Value) {
        guard case let .record(r) = value else {
            self.init(hours: 0, minutes: 0)
            return
        }
        let seconds = r["seconds"] ?? .null
        self.init(hours: r["hours"]?.asInt ?? 0, minutes: r["minutes"]?.asInt ?? 0, seconds: seconds == .null ? nil : seconds.asInt)
    }

    public static func limit(_ field: Int) -> Int { loom_time_limit(field) }

    public var value: Value {
        .record(["hours": .int(hours), "minutes": .int(minutes), "seconds": seconds.map { .int($0) } ?? .null])
    }

    public var fields: [Int] { [hours, minutes] + (seconds.map { [$0] } ?? []) }

    public var digits: [String] { fields.map { $0 < 10 ? "0\($0)" : "\($0)" } }

    public func field(at index: Int) -> Int? { fields.indices.contains(index) ? fields[index] : nil }

    public func setting(_ field: Int, _ v: Int) -> LoomTimeValue {
        var t = self
        switch field {
        case 0: t.hours = v
        case 1: t.minutes = v
        default: t.seconds = v
        }
        return t
    }
}

public struct LoomTimePickerState {
    public enum Key: Equatable {
        case digit(Int)
        case move(right: Bool)
        case leave
        case ignored
    }

    public struct Entry: Equatable {
        public let time: LoomTimeValue
        public let advances: Bool
    }

    private var state = LoomPickerEdit(time: LoomClockFields(), focused: -1, replaces: false, accepted: false, advances: false)

    public init() {}

    public var time: LoomTimeValue { state.time.value }
    public var focusedField: Int? { state.focused < 0 ? nil : state.focused }

    private static func key(_ result: Int8) -> Key {
        switch result {
        case -1: return .move(right: false)
        case -2: return .move(right: true)
        case -3: return .leave
        case 0...9: return .digit(Int(result))
        default: return .ignored
        }
    }

    public static func key(_ code: UInt16, shift: Bool, busy: Bool, enabled: Bool = true) -> Key {
        key(loom_time_key(code, shift, busy, enabled))
    }

    public static func key(_ name: String, shift: Bool, busy: Bool, enabled: Bool = true) -> Key {
        let bytes = Array(name.utf8.prefix(7))
        return key(loom_time_key_name(bytes, bytes.count, shift, busy, enabled))
    }

    public mutating func beginFocus(enabled: Bool) -> Bool { update(loom_time_begin(state, -1, enabled)) }
    public mutating func show(_ next: LoomTimeValue) -> Bool { update(loom_time_show(state, next.clock)) }
    public mutating func apply(_ next: LoomTimeValue) { state = loom_time_apply(state, next.clock) }
    public mutating func aim(at field: Int?) { state.focused = field ?? -1 }
    public mutating func select(_ field: Int) -> Bool { update(loom_time_select(state, field)) }
    public mutating func begin(at field: Int? = nil) { state = loom_time_begin(state, field ?? -1, true) }
    public mutating func end() { state = loom_time_end(state) }
    public func neighbor(right: Bool) -> Int { loom_time_neighbor(state, right) }
    public func tabsOut(forward: Bool) -> Bool { loom_time_tabs_out(state, forward) }

    private mutating func update(_ result: LoomPickerEdit) -> Bool {
        state = result
        return result.accepted
    }

    private mutating func proposal(_ result: LoomPickerEdit) -> Entry? {
        state.replaces = result.replaces
        return result.accepted ? Entry(time: result.time.value, advances: result.advances) : nil
    }

    public mutating func type(_ digit: Int, busy: Bool = false, enabled: Bool = true) -> Entry? {
        guard let digit = UInt8(exactly: digit) else { return nil }
        return proposal(loom_time_digit(state, digit, busy, enabled, false))
    }

    public mutating func typeText(_ text: String, busy: Bool = false, enabled: Bool = true) -> LoomTimeValue? {
        guard let first = text.first, text.index(after: text.startIndex) == text.endIndex,
              let number = first.wholeNumberValue, let digit = UInt8(exactly: number) else { return nil }
        return update(loom_time_digit(state, digit, busy, enabled, true)) ? time : nil
    }

    public mutating func adjust(_ field: Int, up: Bool, busy: Bool = false, enabled: Bool = true) -> LoomTimeValue? {
        proposal(loom_time_adjust(state, field, up, busy, enabled, false))?.time
    }

    public mutating func step(_ field: Int, up: Bool, busy: Bool = false, enabled: Bool = true) -> LoomTimeValue? {
        update(loom_time_adjust(state, field, up, busy, enabled, true)) ? time : nil
    }

    public mutating func enter(_ value: Double, in field: Int, busy: Bool = false, enabled: Bool = true) -> LoomTimeValue? {
        proposal(loom_time_enter(state, field, value, busy, enabled, false))?.time
    }

    public mutating func setField(_ value: Double, in field: Int, busy: Bool = false, enabled: Bool = true) -> LoomTimeValue? {
        update(loom_time_enter(state, field, value, busy, enabled, true)) ? time : nil
    }
}

private extension LoomTimeValue {
    var clock: LoomClockFields { LoomClockFields(hours: Int64(hours), minutes: Int64(minutes), seconds: Int64(seconds ?? 0), hasSeconds: seconds != nil) }
}

private extension LoomClockFields {
    var value: LoomTimeValue { LoomTimeValue(hours: Int(hours), minutes: Int(minutes), seconds: hasSeconds ? Int(seconds) : nil) }
}

public struct LoomTimePickerPalette<Color: Equatable>: Equatable {
    public let text, separator, accent, selected: Color

    public init(resolve: (ColorRef?, String) -> Color) {
        text = resolve(nil, "text")
        separator = resolve(nil, "secondary")
        accent = resolve(nil, "accent")
        selected = resolve(nil, "accentText")
    }
}

public struct LoomTimePickerLayout: Equatable {
    public let fields: [CGRect]
    public let separators: [CGRect]

    public init?(size: CGSize, fields sizes: [CGSize], separator: CGSize) {
        guard sizes.count >= 2 else { return nil }
        func frame(_ s: CGSize, x: CGFloat) -> CGRect { CGRect(x: x, y: ((size.height - s.height) / 2).rounded(), width: s.width, height: s.height) }
        let hours = sizes[0], minutes = sizes[1]
        let x = sizes.count < 3 ? size.width - minutes.width - 30 : ((size.width - minutes.width) / 2).rounded()
        let seconds = sizes.dropFirst(2).map { frame($0, x: x + minutes.width + separator.width + 5) }
        fields = [frame(hours, x: x - hours.width - separator.width - 5), frame(minutes, x: x)] + seconds
        separators = [frame(separator, x: x - separator.width - 2), frame(separator, x: x + minutes.width + 3)]
    }

    public func field(at point: CGPoint) -> Int? { fields.firstIndex { $0.contains(point) } }
}
