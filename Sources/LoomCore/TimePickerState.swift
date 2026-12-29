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
        let fields = try? LoomRecordFields(value)
        self.init(hours: fields?["hours"]?.asInt ?? 0, minutes: fields?["minutes"]?.asInt ?? 0, seconds: fields?["seconds"]?.asInt)
    }

    public static func limit(_ field: Int) -> Int { loom_time_limit(field) }

    public var value: Value {
        .record(["hours": .int(hours), "minutes": .int(minutes), "seconds": seconds.map { .int($0) } ?? .null])
    }

    public var fields: [Int] { [hours, minutes] + (seconds.map { [$0] } ?? []) }

    public var digits: [String] { fields.map { $0 < 10 ? "0\($0)" : "\($0)" } }

    public func field(at index: Int) -> Int? { fields.indices.contains(index) ? fields[index] : nil }

    public func setting(_ field: Int, _ v: Int) -> LoomTimeValue { loom_time_setting(clock, field, Int64(v)).value }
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

    public mutating func press(_ code: UInt16, shift: Bool, busy: Bool, enabled: Bool) -> Key {
        let result = loom_time_press(state, code, shift, busy, enabled)
        state = result.state
        return Self.key(result.action)
    }

    public mutating func press(_ name: String, shift: Bool, busy: Bool, enabled: Bool) -> Key {
        let bytes = Array(name.utf8.prefix(7))
        let result = loom_time_press_name(state, bytes, bytes.count, shift, busy, enabled)
        state = result.state
        return Self.key(result.action)
    }

    public mutating func beginFocus(enabled: Bool) -> Bool { beginFocus(at: nil, enabled: enabled) }
    public mutating func beginFocus(at field: Int?, enabled: Bool) -> Bool { update(loom_time_begin(state, field ?? -1, enabled)) }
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
    public let fields, separators: [CGRect]

    private static let metrics = loom_time_metrics()
    public static let fontSize = metrics.fontSize, weight = metrics.weight, radius = metrics.radius
    public static let padding = CGSize(width: metrics.paddingX, height: metrics.paddingY)

    public init?(size: CGSize, fields sizes: [CGSize], separator: CGSize) {
        guard sizes.count >= 2 else { return nil }
        func point(_ s: CGSize) -> LoomVectorPoint { .init(x: s.width, y: s.height) }
        func rect(_ f: LoomControlRect) -> CGRect { CGRect(x: f.x, y: f.y, width: f.width, height: f.height) }
        func layout(_ last: CGSize) -> LoomTimeFrames {
            loom_time_frames(point(size), point(separator), point(sizes[0]), point(sizes[1]), point(last), sizes.count > 2)
        }
        let f = layout(sizes.count > 2 ? sizes[2] : .zero)
        var frames = sizes.count > 2 ? [rect(f.hours), rect(f.minutes), rect(f.seconds)] : [rect(f.hours), rect(f.minutes)]
        for extra in sizes.dropFirst(3) { frames.append(rect(layout(extra).seconds)) }
        fields = frames
        separators = [rect(f.separators.first), rect(f.separators.second)]
    }

    public func field(at point: CGPoint) -> Int? {
        fields.firstIndex { loom_time_contains(.init(x: $0.origin.x, y: $0.origin.y, width: $0.size.width, height: $0.size.height), point.x, point.y) }
    }
}
