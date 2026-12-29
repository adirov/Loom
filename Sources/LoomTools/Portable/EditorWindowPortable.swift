import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

extension Value {
    var literal: String { renderLiteral(.max) }

    func literalPrefix(_ limit: Int) -> String {
        guard limit > 0 else { return "" }
        var nodes = limit
        return packetPrefix(&nodes).renderLiteral(limit)
    }

    private func packetPrefix(_ nodes: inout Int) -> Value {
        nodes -= 1
        switch self {
        case let .list(items):
            var values: [Value] = []
            for item in items {
                if nodes == 0 { break }
                values.append(item.packetPrefix(&nodes))
            }
            return .list(values)
        case let .record(record):
            var fields: [(String, Value)] = []
            for (key, value) in record.sorted(by: { $0.key < $1.key }) {
                if nodes == 0 { break }
                fields.append((key, value.packetPrefix(&nodes)))
            }
            return .record(LoomRecord(pairs: fields))
        default: return self
        }
    }

    private func renderLiteral(_ limit: Int) -> String {
        let input = LoomRustPacket(self).bytes
        let bytes = try? loom_code_literal(UInt64(limit), input, input.count).bytes()
        return String(decoding: bytes ?? [], as: UTF8.self)
    }
}

public enum EditorDesignPalette {
    public struct ColorValue: Equatable, Sendable, Decodable {
        public let hex: UInt32
        public let alpha: Double

        public init(_ hex: UInt32, alpha: Double = 1) {
            self.hex = hex
            self.alpha = alpha
        }
    }

    private static let day = loom_code_palette(false)
    private static let night = loom_code_palette(true)
    private static let dayChrome = chrome(false)
    private static let nightChrome = chrome(true)

    private static func chrome(_ dark: Bool) -> [String: ColorValue] {
        guard let bytes = try? loom_code_chrome(dark).bytes() else { return [:] }
        return (try? JSONDecoder().decode([String: ColorValue].self, from: Data(bytes))) ?? [:]
    }

    private static func color(_ value: LoomCodeColor) -> ColorValue { ColorValue(value.hex, alpha: value.alpha) }

    public static func chromeBackground(dark: Bool) -> ColorValue { color(dark ? night.chrome_background : day.chrome_background) }
    public static func sidebarBackground(dark: Bool) -> ColorValue { color(dark ? night.sidebar_background : day.sidebar_background) }
    public static func editorBackground(dark: Bool) -> ColorValue { color(dark ? night.editor_background : day.editor_background) }
    public static func gutterBackground(dark: Bool) -> ColorValue { color(dark ? night.gutter_background : day.gutter_background) }
    public static func canvasBackground(dark: Bool) -> ColorValue { color(dark ? night.canvas_background : day.canvas_background) }
    public static func surface(dark: Bool) -> ColorValue { color(dark ? night.surface : day.surface) }
    public static func surfaceStrong(dark: Bool) -> ColorValue { color(dark ? night.surface_strong : day.surface_strong) }
    public static func card(dark: Bool) -> ColorValue { color(dark ? night.card : day.card) }
    public static func separator(dark: Bool) -> ColorValue { color(dark ? night.separator : day.separator) }
    public static func accent(dark: Bool) -> ColorValue { color(dark ? night.accent : day.accent) }
    public static func listSelection(dark: Bool) -> ColorValue { color(dark ? night.list_selection : day.list_selection) }
    public static func listSelectionText(dark: Bool) -> ColorValue { color(dark ? night.list_selection_text : day.list_selection_text) }
    public static func sectionHeader(dark: Bool) -> ColorValue { color(dark ? night.section_header : day.section_header) }
    public static func text(dark: Bool) -> ColorValue { color(dark ? night.text : day.text) }
    public static func secondary(dark: Bool) -> ColorValue { color(dark ? night.secondary : day.secondary) }
    public static func muted(dark: Bool) -> ColorValue { color(dark ? night.muted : day.muted) }
    public static func currentLine(dark: Bool) -> ColorValue { color(dark ? night.current_line : day.current_line) }
    public static func bracketFill(dark: Bool) -> ColorValue { color(dark ? night.bracket_fill : day.bracket_fill) }
    public static func bracketBorder(dark: Bool) -> ColorValue { color(dark ? night.bracket_border : day.bracket_border) }
    public static func error(dark: Bool) -> ColorValue { color(dark ? night.error : day.error) }
    public static func warning(dark: Bool) -> ColorValue { color(dark ? night.warning : day.warning) }
    public static func success(dark: Bool) -> ColorValue { color(dark ? night.success : day.success) }

    public static func chromeColors(dark: Bool) -> [String: ColorValue] { dark ? nightChrome : dayChrome }

    public static func parseHex(_ string: String) -> ColorValue? {
        let value = loom_code_hex(string, string.utf8.count)
        return value.alpha < 0 ? nil : color(value)
    }

    public static func formatHex(red: Double, green: Double, blue: Double, alpha: Double = 1) -> String {
        let bytes = try? loom_code_format_hex(red, green, blue, alpha).bytes()
        return String(decoding: bytes ?? [], as: UTF8.self)
    }
}
