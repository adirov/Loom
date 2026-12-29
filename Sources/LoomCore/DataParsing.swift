import Foundation

public enum LoomJSON {
    static let byteLimit = 65_536
    static let depthLimit = 24
    static let nodeLimit = 8_192

    package static func parse(_ text: String) -> Value? {
        guard text.utf8.count <= byteLimit else { return nil }
        var reader = LoomJSONReader(Array(text.utf8), nodes: nodeLimit)
        return reader.read(depth: depthLimit)
    }

    public static func decodeUTF8(_ bytes: Data, maxBytes: Int, maxNodes: Int, maxDepth: Int = 24, uniqueKeys: Bool = false, strict: Bool = false) -> Value? {
        guard bytes.count <= maxBytes, (1...2_000_000).contains(maxNodes), (1...48).contains(maxDepth) else { return nil }
        var reader = LoomJSONReader([UInt8](bytes), nodes: maxNodes, uniqueKeys: uniqueKeys || strict, strict: strict)
        return reader.read(depth: maxDepth)
    }

    package static func fixtureReply(_ value: Value) -> [UInt8]? {
        var budget = LoomJSONBudget(bytes: byteLimit, nodes: nodeLimit)
        return budget.admits(value, depth: depthLimit) ? LoomRustPacket(value).bytes : nil
    }

    package static func encode(_ value: Value) -> String? {
        var budget = LoomJSONBudget(bytes: byteLimit, nodes: nodeLimit)
        guard budget.admits(value, depth: depthLimit) else { return nil }
        guard budget.slack <= byteLimit, let orders = LoomJSONKeyOrder.of(budget.shapes) else { return encodeWithFoundation(value) }
        var writer = LoomJSONWriter(limit: byteLimit, orders: orders)
        if writer.write(value), writer.bytes.count + budget.slack <= byteLimit { return String(decoding: writer.bytes, as: UTF8.self) }
        return writer.needsFoundation || budget.slack > 0 ? encodeWithFoundation(value) : nil
    }

    package static func encodeWithFoundation(_ value: Value) -> String? {
        guard let data = try? JSONSerialization.data(withJSONObject: [object(value)], options: [.sortedKeys]), data.count <= byteLimit + 2 else { return nil }
        #if canImport(Darwin)
        return shortestDoubles(data.dropFirst().dropLast())
        #else
        return String(decoding: data.dropFirst().dropLast(), as: UTF8.self)
        #endif
    }

    #if canImport(Darwin)
    private static func shortestDoubles(_ json: Data) -> String {
        let bytes = [UInt8](json)
        let digits = UInt8(ascii: "0")...UInt8(ascii: "9")
        var result: [UInt8] = []
        var copied = 0
        var index = 0
        var quoted = false
        while index < bytes.count {
            let byte = bytes[index]
            index += 1
            if quoted {
                if byte == UInt8(ascii: "\\") { index += 1 } else if byte == UInt8(ascii: "\"") { quoted = false }
                continue
            }
            if byte == UInt8(ascii: "\"") { quoted = true }
            guard byte == UInt8(ascii: "-") || digits.contains(byte) else { continue }
            let start = index - 1
            var fractional = false
            while index < bytes.count {
                let next = bytes[index]
                if next == UInt8(ascii: ".") || next == UInt8(ascii: "e") || next == UInt8(ascii: "E") {
                    fractional = true
                } else if next != UInt8(ascii: "+") && next != UInt8(ascii: "-") && !digits.contains(next) {
                    break
                }
                index += 1
            }
            guard fractional, let number = Double(String(decoding: bytes[start..<index], as: UTF8.self)) else { continue }
            var shortest = number.description
            if shortest.hasSuffix(".0") { shortest.removeLast(2) }
            if result.isEmpty { result.reserveCapacity(bytes.count) }
            result += bytes[copied..<start]
            result += shortest.utf8
            copied = index
        }
        if copied == 0 { return String(decoding: bytes, as: UTF8.self) }
        result += bytes[copied...]
        return String(decoding: result, as: UTF8.self)
    }
    #endif

    public static func boundedObject(_ value: Value) -> Any? {
        var budget = LoomJSONBudget(bytes: 256 * 1024, nodes: 32768)
        return budget.admits(value, depth: depthLimit) ? object(value) : nil
    }

    private static func object(_ value: Value) -> Any {
        switch value {
        case .null, .spans: return NSNull()
        case let .bool(value): return value
        case let .int(value): return value
        case let .double(value): return value
        case let .string(value): return value
        case let .list(items): return items.map(object)
        case let .record(fields):
            var result: [String: Any] = [:]
            for (key, item) in fields { result[key] = object(item) }
            return result
        }
    }

    static func matches(_ value: Value, schema: Value, depth: Int = depthLimit) -> Bool {
        guard depth >= 0 else { return false }
        if let name = schema.asString {
            switch (name, value) {
            case ("any", _), ("value", _), ("int", .int), ("double", .double), ("number", .int), ("number", .double),
                 ("double", .int), ("string", .string), ("bool", .bool), ("record", .record): return true
            case ("date", .record): return LoomDate.instant(value) != nil
            default: return false
            }
        }
        guard let parts = schema.asList, parts.count == 2, let kind = parts[0].asString else { return false }
        let member = parts[1]
        switch kind {
        case "optional":
            return value.isNull || matches(value, schema: member, depth: depth - 1)
        case "list":
            return value.asList?.allSatisfy { matches($0, schema: member, depth: depth - 1) } ?? false
        case "dictionary":
            return value.jsonRecord?.values.allSatisfy { matches($0, schema: member, depth: depth - 1) } ?? false
        case "enum":
            guard let definition = member.jsonRecord else { return false }
            if value.asString != nil { return definition["bare"]?.asList?.contains(value) ?? false }
            guard let record = value.jsonRecord, record.count == 3, record["$enum"] == definition["name"],
                  let tag = record["$case"]?.asString, let payload = record["$payload"],
                  let type = definition["payloads"]?.jsonRecord?[tag] else { return false }
            return matches(payload, schema: type, depth: depth - 1)
        case "record":
            guard let fields = member.jsonRecord, let values = value.jsonRecord else { return false }
            if values.shape === fields.shape {
                for i in fields.values.indices {
                    guard matches(values.values[i], schema: fields.values[i], depth: depth - 1) else { return false }
                }
                return true
            }
            guard values.keys.allSatisfy({ fields[$0] != nil }) else { return false }
            return fields.allSatisfy { key, type in
                guard let value = values[key] else { return type.asList?.first?.asString == "optional" }
                return matches(value, schema: type, depth: depth - 1)
            }
        default: return false
        }
    }
}

package enum LoomDate {
    static let firstSecond: Double = -62_135_596_800
    static let lastSecond: Double = 253_402_300_799.999
    static let utc = TimeZone(secondsFromGMT: 0) ?? .current
    private static let parsingCalendar: Calendar = {
        var calendar = Calendar(identifier: .iso8601)
        calendar.timeZone = utc
        return calendar
    }()

    static func instant(_ value: Value) -> Date? {
        guard let record = value.jsonRecord, record.count == 1, let timestamp = record["seconds"] else { return nil }
        let seconds: Double
        switch timestamp {
        case let .int(value): seconds = Double(value)
        case let .double(value): seconds = value
        default: return nil
        }
        guard seconds >= firstSecond, seconds <= lastSecond else { return nil }
        return Date(timeIntervalSince1970: seconds)
    }

    static func value(_ date: Date) -> Value {
        let seconds = date.timeIntervalSince1970
        guard seconds >= firstSecond, seconds <= lastSecond else { return .null }
        return .record(["seconds": .double(seconds)])
    }

    static func zone(_ value: Value) -> TimeZone? {
        if value.isNull { return utc }
        guard let name = value.asString, name.utf8.count <= 64,
              name.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || [43, 45, 47, 95].contains($0) }) else { return nil }
        guard let zone = TimeZone(identifier: name), abs(zone.secondsFromGMT()) < 54_000 else { return nil }
        return zone
    }

    private static let commonYearMonthOffsets = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365]

    private static func leapYears(before year: Int) -> Int {
        let last = year - 1
        return last / 4 - last / 100 + last / 400
    }

    private static func isLeap(_ year: Int) -> Bool {
        year.isMultiple(of: 4) && (!year.isMultiple(of: 100) || year.isMultiple(of: 400))
    }

    private static func daysBefore(year: Int) -> Int {
        (year - 1970) * 365 + leapYears(before: year) - leapYears(before: 1970)
    }

    private static func daysBefore(month: Int, leap: Bool) -> Int {
        commonYearMonthOffsets[month - 1] + (leap && month > 2 ? 1 : 0)
    }

    struct Parts {
        let year, month, day, dayOfYear, hour, minute, second, weekday, offset: Int
    }

    private static let firstSecondOf1583: Double = -12_212_553_600

    static func parts(_ date: Date, offset: Int) -> Parts? {
        let local = date.timeIntervalSinceReferenceDate.rounded(.down) + Date.timeIntervalBetween1970AndReferenceDate + Double(offset)
        guard local >= firstSecondOf1583, local <= lastSecond + 86_400 else { return nil }
        let days = Int((local / 86_400).rounded(.down))
        let second = Int(local) - days * 86_400
        var year = 1970 + Int((Double(days) / 365.2425).rounded(.down))
        if days < daysBefore(year: year) { year -= 1 } else if days >= daysBefore(year: year + 1) { year += 1 }
        let leap = isLeap(year)
        let dayOfYear = days - daysBefore(year: year) + 1
        let month = (1...12).last { daysBefore(month: $0, leap: leap) < dayOfYear } ?? 1
        return Parts(year: year, month: month, day: dayOfYear - daysBefore(month: month, leap: leap), dayOfYear: dayOfYear,
                     hour: second / 3600, minute: second / 60 % 60, second: second % 60, weekday: ((days + 4) % 7 + 7) % 7 + 1, offset: offset)
    }

    static func gregorianDays(year: Int, month: Int, day: Int) -> Int? {
        let leap = isLeap(year), before = daysBefore(month: month, leap: leap)
        guard day <= daysBefore(month: month + 1, leap: leap) - before else { return nil }
        return daysBefore(year: year) + before + day - 1
    }

    package static func parse(_ text: String) -> Value {
        guard (20...29).contains(text.utf8.count) else { return .null }
        let bytes = Array(text.utf8)
        guard bytes[4] == 45, bytes[7] == 45, bytes[10] == 84, bytes[13] == 58, bytes[16] == 58 else { return .null }
        func number(_ start: Int, _ count: Int) -> Int? {
            var value = 0
            for byte in bytes[start..<(start + count)] {
                guard (48...57).contains(byte) else { return nil }
                value = value * 10 + Int(byte - 48)
            }
            return value
        }
        guard let year = number(0, 4), year >= 1, let month = number(5, 2), (1...12).contains(month),
              let day = number(8, 2), (1...31).contains(day), let hour = number(11, 2), hour < 24,
              let minute = number(14, 2), minute < 60, let second = number(17, 2), second < 60 else { return .null }
        var zoneStart = 19
        var fraction = 0.0
        if bytes[zoneStart] == 46 {
            zoneStart += 1
            let start = zoneStart
            while zoneStart < bytes.count, (48...57).contains(bytes[zoneStart]) { zoneStart += 1 }
            let digits = zoneStart - start
            guard (1...3).contains(digits), let value = number(start, digits) else { return .null }
            let scale: Double = digits == 1 ? 10 : digits == 2 ? 100 : 1000
            fraction = Double(value) / scale
        }
        guard zoneStart < bytes.count else { return .null }
        var offset = 0
        if bytes.count == zoneStart + 1 {
            guard bytes[zoneStart] == 90 else { return .null }
        } else {
            guard bytes.count == zoneStart + 6, [43, 45].contains(bytes[zoneStart]), bytes[zoneStart + 3] == 58,
                  let hours = number(zoneStart + 1, 2), hours < 24, let minutes = number(zoneStart + 4, 2), minutes < 60 else { return .null }
            offset = (hours * 3600 + minutes * 60) * (bytes[zoneStart] == 45 ? -1 : 1)
        }
        let date: Date
        if year > 1582 {
            guard let days = gregorianDays(year: year, month: month, day: day) else { return .null }
            let seconds = Double(days) * 86400 + Double(hour * 3600 + minute * 60 + second)
            date = Date(timeIntervalSince1970: seconds)
        } else {
            let calendar = parsingCalendar
            let parts = DateComponents(year: year, month: month, day: day, hour: hour, minute: minute, second: second)
            guard let parsed = calendar.date(from: parts) else { return .null }
            if (year == 1582 || day > 28) && calendar.component(.day, from: parsed) != day { return .null }
            date = parsed
        }
        return value(date.addingTimeInterval(fraction - Double(offset)))
    }

    static func format(_ date: Date, in zone: TimeZone) -> Value {
        let fractional = date.timeIntervalSince1970.rounded(.towardZero) != date.timeIntervalSince1970
        return .string(LoomFormatters.formatISO8601(date, in: zone, fractionalSeconds: fractional))
    }

    static func dayRange(_ date: Date, in zone: TimeZone) -> Value {
        var calendar = Calendar(identifier: .iso8601)
        calendar.timeZone = zone
        guard let interval = calendar.dateInterval(of: .day, for: date) else { return .null }
        let start = value(interval.start), end = value(interval.end)
        guard !start.isNull, !end.isNull else { return .null }
        return .list([start, end])
    }
}

private extension Value {
    var jsonRecord: LoomRecord? {
        if case let .record(record) = self { return record }
        return nil
    }
}
