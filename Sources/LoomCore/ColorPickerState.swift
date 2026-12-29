import CLoomBridge
import Foundation

public struct LoomHSV: Equatable {
    public var hue: CGFloat
    public var saturation: CGFloat
    public var brightness: CGFloat

    public init(hue: CGFloat, saturation: CGFloat, brightness: CGFloat) {
        self.hue = hue
        self.saturation = saturation
        self.brightness = brightness
    }

    public init(packed: UInt32) {
        func part(_ shift: UInt32) -> Double { Double(packed >> shift & 0xff) / 255 }
        let color = LoomHSBColor(red: part(16), green: part(8), blue: part(0))
        self.init(hue: CGFloat(color.hue), saturation: CGFloat(color.saturation), brightness: CGFloat(color.brightness))
    }

    public var rgb: (red: CGFloat, green: CGFloat, blue: CGFloat) {
        let color = LoomHSBColor(hue: Double(hue), saturation: Double(saturation), brightness: Double(brightness)).rgb
        return (CGFloat(color.red), CGFloat(color.green), CGFloat(color.blue))
    }

    public var packed: UInt32 {
        let color = rgb
        func byte(_ part: CGFloat) -> UInt32 { UInt32((max(0, min(1, part)) * 255).rounded()) }
        return byte(color.red) << 16 | byte(color.green) << 8 | byte(color.blue)
    }

    public var hex: String { Self.hex(packed) }

    fileprivate static func hex(_ packed: UInt32) -> String {
        let digits = String(packed, radix: 16)
        return "#" + String(repeating: "0", count: 6 - digits.count) + digits
    }

    public static func packed(_ text: String) -> UInt32? {
        let digits = (text.hasPrefix("#") ? text.dropFirst() : text[...]).prefix(6)
        guard digits.utf8.count == 6, digits.allSatisfy(\.isHexDigit) else { return nil }
        return UInt32(digits, radix: 16)
    }
}

private extension LoomPickerHSV {
    init(_ color: LoomHSV) {
        self.init(hue: color.hue, saturation: color.saturation, brightness: color.brightness)
    }
    var hsv: LoomHSV { LoomHSV(hue: hue, saturation: saturation, brightness: brightness) }
}

private extension LoomControlRect {
    var pickerRect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

public struct LoomColorPickerGeometry {
    public enum Part { case color, brightness }

    public static let knobSide = LoomColorPickerGeometry(size: .zero).knob(LoomHSV(packed: 0)).width
    public static let pointerSize = LoomColorPickerGeometry(size: .zero).pointer(0).size
    private let layout: LoomPickerLayout
    public var plane: CGRect { layout.plane.pickerRect }
    public var bar: CGRect { layout.bar.pickerRect }

    public init(size: CGSize) { layout = loom_picker_layout(size.width, size.height) }
    public func knob(_ color: LoomHSV) -> CGRect { loom_picker_knob(layout, .init(color)).pickerRect }
    public func pointer(_ brightness: CGFloat) -> CGRect { loom_picker_pointer(layout, brightness).pickerRect }

    public static func pointerTriangles(in rect: CGRect) -> [(left: CGPoint, right: CGPoint, tip: CGPoint)] {
        let p = loom_picker_triangles(.init(rect)).points
        func point(_ p: LoomVectorPoint) -> CGPoint { CGPoint(x: p.x, y: p.y) }
        return [p.0, p.1].map { row in (point(row.0), point(row.1), point(row.2)) }
    }

    public func part(at point: CGPoint, pointer: CGRect) -> Part {
        loom_picker_on_bar(layout, point.x, point.y, .init(pointer)) ? .brightness : .color
    }

    public func pick(_ part: Part, at point: CGPoint, from color: LoomHSV) -> LoomHSV {
        loom_picker_pick(layout, part == .brightness, point.x, point.y, .init(color)).hsv
    }
}

public struct LoomColorPickerState {
    private var state = loom_picker_new()
    public var color: LoomHSV { state.color.hsv }
    private var report: String? { state.result == .max ? nil : LoomHSV.hex(state.result) }

    public init() {}

    private mutating func receive(_ text: String?) -> UInt32? {
        guard let next = text.flatMap(LoomHSV.packed) else { return nil }
        state = loom_picker_show(state, next)
        return state.result == .max ? nil : next
    }

    public mutating func show(_ text: String?) { _ = receive(text) }

    public mutating func show(_ text: String?, reading components: (UInt32) -> LoomHSV) {
        if let next = receive(text) { state.color = .init(components(next)) }
    }

    public mutating func press(at point: CGPoint, in size: CGSize, shownPointer: CGRect? = nil) -> String {
        state = loom_picker_press(state, point.x, point.y, size.width, size.height, shownPointer != nil, .init(shownPointer ?? .zero))
        return report ?? color.hex
    }

    public mutating func drag(to point: CGPoint, in size: CGSize) -> String? {
        state = loom_picker_drag(state, point.x, point.y, size.width, size.height)
        return report
    }

    public mutating func release() -> String? {
        state = loom_picker_end(state, false)
        return report
    }

    public mutating func cancel() { state = loom_picker_end(state, true) }
}
