import Foundation
import XCTest

struct RecordedEvent {
    let at: Double
    let kind: String
    fileprivate let line: String
    fileprivate let values: [String: Any]

    func value(_ name: String) -> Any? { values[name] }
    func text(_ name: String) -> String? { values[name] as? String }
    func number(_ name: String) -> Double? { (values[name] as? NSNumber)?.doubleValue }
    func texts(_ name: String) -> [String] { values[name] as? [String] ?? [] }
    func numbers(_ name: String) -> [Double] { (values[name] as? [NSNumber] ?? []).map(\.doubleValue) }
}

struct RecordedState {
    var happened: [String] = []
    var values: [(key: String, value: String)] = []
    var measured: [(key: String, value: String)] = []
    var late = false
}

enum EventRecording {
    private static let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../Tests/Fixtures/events").standardized

    static func quoted(_ text: String) -> String {
        text.unicodeScalars.reduce(into: "\"") { result, scalar in
            switch scalar.value {
            case 0x22, 0x5C: result += "\\" + String(scalar)
            case 0x0A: result += "\\n"
            case 0x0D: result += "\\r"
            case 0x09: result += "\\t"
            case 0...0x1F, 0x7F...0xA0, 0xAD, 0x300...0x36F, 0x61C, 0x200B...0x200F, 0x20D0...0x20FF, 0x2028...0x202F, 0x2060...0x206F, 0xFE00...0xFE0F, 0xFEFF, 0x1F3FB...0x1F3FF:
                result += "\\u{" + String(scalar.value, radix: 16) + "}"
            default: result.unicodeScalars.append(scalar)
            }
        } + "\""
    }

    static func number(_ value: Double) -> String { value == value.rounded() && abs(value) < 1e15 ? String(Int(value)) : "\(value)" }

    private static func events(_ name: String) throws -> [RecordedEvent] {
        let data = try Data(contentsOf: folder.appendingPathComponent(name + ".json"))
        let file = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any]), page = try XCTUnwrap(file["page"] as? [String: Any])
        let lines = String(decoding: data, as: UTF8.self).split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: CharacterSet(charactersIn: " ,")) }.filter { $0.hasPrefix("{\"at\"") }
        let events = try XCTUnwrap(file["events"] as? [[String: Any]])
        XCTAssertEqual(events.count, lines.count, "an event stands in a line of its own")
        return try zip(events, lines).map { values, line in
            let kind = try XCTUnwrap(values["kind"] as? String), at = try XCTUnwrap(values["at"] as? NSNumber).doubleValue
            return RecordedEvent(at: at, kind: kind, line: line, values: kind == "open" ? page.merging(values) { $1 } : values)
        }
    }

    private static func play(_ events: [RecordedEvent], _ perform: (RecordedEvent) throws -> RecordedState) throws -> (lines: [String], late: Bool) {
        var played = ["== " + (events.first?.text("about") ?? "")], shown: [String: String] = [:], late = false
        for event in events {
            played.append("> " + event.line)
            let state = try perform(event)
            played += state.happened.map { "  ! " + $0 }
            late = late || state.late
            var values: [String: String] = [:]
            for (prefix, entries) in [("", state.values), ("? ", state.measured)] {
                for (key, value) in entries where values.updateValue(value, forKey: prefix + key) == nil {
                    if shown[prefix + key].map({ $0.utf8.elementsEqual(value.utf8) }) != true { played.append("  \(prefix)\(key) \(value)") }
                }
            }
            played += shown.keys.filter { values[$0] == nil }.sorted().map { "  \($0) -" }
            shown = values
        }
        return (played + [""], late)
    }

    static func replay(_ name: String, attempts: Int = 1, file: StaticString = #filePath, line: UInt = #line, _ perform: (RecordedEvent) throws -> RecordedState) throws {
        let environment = ProcessInfo.processInfo.environment, records = environment["LOOM_RECORD_EVENTS"] == "1"
        guard !records || environment["TG_RUST_UI"] == "0" else { return XCTFail("record with TG_RUST_UI=0, so that Swift's own rules answer", file: file, line: line) }
        let url = folder.appendingPathComponent(name + ".txt"), events = try events(name)
        let recorded = records ? [] : try String(contentsOf: url, encoding: .utf8).replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        let starts = events.indices.filter { events[$0].kind == "open" }
        var played: [String] = []
        for (start, end) in zip(starts, starts.dropFirst() + [events.count]) {
            let sequence = Array(events[start..<end]), expected = recorded.dropFirst(played.count)
            var answer = try play(sequence, perform)
            for attempt in 1..<attempts where answer.late && !records && !expected.prefix(answer.lines.count).elementsEqual(answer.lines, by: { $0.utf8.elementsEqual($1.utf8) }) {
                print("\(name).txt \(answer.lines[0]): differs and the computer was late, attempt \(attempt)")
                answer = try play(sequence, perform)
            }
            played += answer.lines
        }
        if records { return try Data(played.joined(separator: "\n").utf8).write(to: url) }
        guard let first = zip(recorded, played).enumerated().first(where: { !$1.0.utf8.elementsEqual($1.1.utf8) })?.offset ?? (recorded.count == played.count ? nil : min(recorded.count, played.count)) else { return }
        func shows(_ lines: [String]) -> String { lines[max(0, first - 6)..<min(lines.count, first + 6)].joined(separator: "\n") }
        XCTFail("\(name).txt line \(first + 1), recorded:\n\(shows(recorded))\nplayed:\n\(shows(played))", file: file, line: line)
    }
}
