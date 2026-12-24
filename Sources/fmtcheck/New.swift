import Foundation
enum New {
enum LoomLocaleFormatters {
 static func formatterZone(_ z: TimeZone, at d: Date) -> TimeZone { z }
 static func zonePattern(_ p: String, in z: TimeZone, at d: Date, locale: Locale) -> String { p }
    static func applyGrouping(to formatter: NumberFormatter, locale: Locale) {
        #if !canImport(ObjectiveC)
        let sample: String
        switch formatter.numberStyle {
        case .percent: sample = 1_000_000.formatted(.percent.locale(locale))
        case .currency: sample = 1_000_000.formatted(.currency(code: formatter.currencyCode ?? "USD").precision(.fractionLength(0)).locale(locale))
        default: sample = 1_000_000.formatted(.number.locale(locale))
        }
        let groups = sample.split { !$0.isNumber }
        if groups.count > 2, groups[groups.count - 2].count != 3 { formatter.secondaryGroupingSize = groups[groups.count - 2].count }
        #endif
    }

}


struct LocaleIntegerText {
    static let largest = 1 << 53

    private let digits: [UInt8]
    private let width: Int
    private let minus: [UInt8]
    private let separator: [UInt8]
    private let firstGroup: Int
    private let nextGroup: Int
    private let groupedCount: Int

    init?(_ formatter: NumberFormatter) {
        func system(_ value: Int) -> String { formatter.string(from: NSNumber(value: Int64(value))) ?? "" }
        let shown = (0...9).map(system), negative = system(-1)
        guard shown.allSatisfy({ $0.count == 1 && $0.utf8.count == shown[0].utf8.count }), negative.hasSuffix(shown[1]) else { return nil }
        digits = Array(shown.joined().utf8)
        width = shown[0].utf8.count
        minus = Array(negative.dropLast().utf8)
        let group = formatter.groupingSize, further = formatter.secondaryGroupingSize
        firstGroup = group
        nextGroup = further > 0 ? further : group
        let samples = [1_000, 10_000, 100_000, 1_000_000]
        let mark = formatter.groupingSeparator ?? ""
        let grouped = group > 0 && !mark.isEmpty ? samples.first { system($0).contains(mark) } : nil
        separator = Array(mark.utf8)
        groupedCount = grouped.map { String($0).utf8.count } ?? .max
        let checks = samples + [12, 999, 1_234, 98_765, 123_456, 7_654_321, 12_345_678_901, Self.largest]
        guard checks.allSatisfy({ text($0) == system($0) && text(-$0) == system(-$0) }) else { return nil }
    }

    func text(_ value: Int) -> String {
        var rest = value.magnitude, count = 1
        while rest >= 10 {
            rest /= 10
            count += 1
        }
        let isGrouped = count >= groupedCount
        var bytes = [UInt8](repeating: 0, count: (value < 0 ? minus.count : 0) + count * width + (isGrouped ? (1 + (count - 1 - firstGroup) / nextGroup) * separator.count : 0))
        var end = bytes.count
        rest = value.magnitude
        for place in 0..<count {
            if isGrouped, place >= firstGroup, (place - firstGroup) % nextGroup == 0 {
                end -= separator.count
                for index in separator.indices { bytes[end + index] = separator[index] }
            }
            end -= width
            let digit = Int(rest % 10) * width
            for index in 0..<width { bytes[end + index] = digits[digit + index] }
            rest /= 10
        }
        for index in 0..<end { bytes[index] = minus[index] }
        return String(decoding: bytes, as: UTF8.self)
    }
}

struct LocaleDurationText {
    private typealias Part = (unit: Int, count: Int)

    private static let lengths = [3_600, 60, 1]
    private var pieces = [String?](repeating: nil, count: 180)
    private let joiners: [String?]

    init(_ system: (Double) -> String?) {
        joiners = [(0, 1), (0, 2), (1, 2)].map { large, small in
            let long = Double(Self.lengths[large]), short = Double(Self.lengths[small])
            guard let first = system(long), let last = system(short), let both = system(long + short),
                  both.count >= first.count + last.count, both.hasPrefix(first), both.hasSuffix(last) else { return nil }
            return String(both.dropFirst(first.count).dropLast(last.count))
        }
    }

    mutating func text(_ seconds: Double, _ system: (Double) -> String?) -> String? {
        guard seconds >= 0, seconds < 86_370 else { return system(seconds) }
        var whole = Int(seconds)
        if whole >= 3_600, whole % 3_600 >= 60 { whole = (whole + 30) / 60 * 60 }
        let hours = Part(0, whole / 3_600), minutes = Part(1, whole / 60 % 60), rest = Part(2, whole % 60)
        guard hours.count > 0 else { return minutes.count > 0 ? joined(minutes, rest, system) : piece(rest, system) }
        return joined(hours, minutes.count > 0 ? minutes : rest, system)
    }

    private mutating func joined(_ large: Part, _ small: Part, _ system: (Double) -> String?) -> String? {
        guard small.count > 0 else { return piece(large, system) }
        guard let joiner = joiners[large.unit + small.unit - 1] else {
            return system(Double(large.count * Self.lengths[large.unit] + small.count * Self.lengths[small.unit]))
        }
        guard let first = piece(large, system), let last = piece(small, system) else { return nil }
        return first + joiner + last
    }

    private mutating func piece(_ part: Part, _ system: (Double) -> String?) -> String? {
        let place = part.unit * 60 + part.count
        if let known = pieces[place] { return known }
        let made = system(Double(part.count * Self.lengths[part.unit]))
        pieces[place] = made
        return made
    }
}

struct LocaleFileSizeText {
    private struct Key: Hashable {
        let exponent: Int
        let whole: Int
        let tenths: Int
    }

    private static let limit = 512
    private var known: [Key: String] = [:]

    mutating func text(_ count: Double, exponent: Int, _ system: () -> String?) -> String? {
        let tenths = count * 10, nearest = tenths.rounded()
        guard abs(tenths - nearest) < 0.499_999, nearest < 1e9 else { return system() }
        let key = Key(exponent: exponent, whole: Int(count.rounded()), tenths: Int(nearest))
        if let text = known[key] { return text }
        guard let made = system() else { return nil }
        if known.count >= Self.limit { known.removeAll(keepingCapacity: true) }
        known[key] = made
        return made
    }
}
enum LoomFormatters {
    enum DateStyle: Hashable {
        case short, medium, long, full, time, dateTime, shortDateTime, longDateTime, mediumDateTime, dateTimeSeconds

        init?(_ raw: String) {
            switch raw {
            case "short": self = .short
            case "medium": self = .medium
            case "long": self = .long
            case "full": self = .full
            case "time": self = .time
            case "dateTime": self = .dateTime
            case "shortDateTime": self = .shortDateTime
            case "longDateTime": self = .longDateTime
            case "mediumDateTime": self = .mediumDateTime
            case "dateTimeSeconds": self = .dateTimeSeconds
            default: return nil
            }
        }
    }

    struct FixedDate: Hashable {
        var pattern: String?
        let style: DateStyle
        let gregorian: Bool

        init?(_ record: LoomRecord) {
            guard record.allSatisfy({ ["pattern", "style", "calendar"].contains($0.0) }) else { return nil }
            switch record["calendar"] ?? .null {
            case .null: gregorian = false
            case .string("gregorian"): gregorian = true
            default: return nil
            }
            switch (record["pattern"] ?? .null, record["style"] ?? .null) {
            case let (.string(text), .null) where !text.isEmpty && text.utf8.count <= 64:
                pattern = text
                style = .medium
            case (.null, .null):
                pattern = nil
                style = .medium
            case let (.null, .string(name)):
                guard let named = DateStyle(name) else { return nil }
                pattern = nil
                style = named
            default: return nil
            }
        }
    }

    private struct FixedDateKey: Hashable {
        let locale: Locale
        let timeZone: TimeZone
        let format: FixedDate
    }

    private struct BoundedCache<Key: Hashable, Entry> {
        private var entries: [Key: Entry] = [:]
        private let limit: Int

        init(limit: Int = 64) {
            self.limit = limit
        }

        mutating func value(for key: Key, make: () -> Entry) -> Entry {
            if let existing = entries[key] { return existing }
            if entries.count >= limit { entries.removeAll(keepingCapacity: true) }
            let created = make()
            entries[key] = created
            return created
        }

        mutating func update<Result>(for key: Key, make: () -> Entry, _ body: (inout Entry) -> Result) -> Result {
            if entries[key] == nil, entries.count >= limit { entries.removeAll(keepingCapacity: true) }
            return body(&entries[key, default: make()])
        }
    }

    private struct NumberKey: Hashable {
        let locale: Locale
        let currencyCode: String?
        let maxFractionDigits: Int?
    }

    private struct DateKey: Hashable {
        let locale: Locale
        let timeZone: TimeZone
        let style: DateStyle
    }

    private struct LocaleZoneKey: Hashable {
        let locale: Locale
        let timeZone: TimeZone
    }

    private struct ISOKey: Hashable {
        let timeZone: TimeZone
        let fractionalSeconds: Bool
    }

    private static let lock = NSLock()
    private static var numberCache = BoundedCache<NumberKey, NumberFormatter>()
    private static var integerTexts = BoundedCache<Locale, LocaleIntegerText?>()
    private static var durationTexts = BoundedCache<Locale, LocaleDurationText>()
    private static var fileSizeTexts = BoundedCache<Locale, LocaleFileSizeText>()
    private static var dateCache = BoundedCache<DateKey, DateFormatter>()
    private static var fixedDateCache = BoundedCache<FixedDateKey, DateFormatter>()
    #if canImport(Darwin)
    private static var durationCache = BoundedCache<Locale, DateComponentsFormatter>()
    #endif
    private static var isoCache = BoundedCache<ISOKey, ISO8601DateFormatter>()

    #if canImport(Darwin)
    @available(macOS 10.15, *)
    private enum Modern {
        static let units: [UnitInformationStorage] = [.bytes, .kilobytes, .megabytes, .gigabytes, .terabytes, .petabytes]
        static var relativeCache = BoundedCache<LocaleZoneKey, RelativeDateTimeFormatter>()
        static var fileSizeCache = BoundedCache<Locale, MeasurementFormatter>()
    }
    #endif

    static func exactNumber(_ value: Int64) -> NSNumber {
        #if canImport(Darwin)
        if value.magnitude > 1 << 53 { return NSDecimalNumber(value: value) }
        #endif
        return NSNumber(value: value)
    }

    static func formatNumber(_ number: NSNumber, locale: Locale, currencyCode: String?, maxFractionDigits: Int?) -> String? {
        lock.lock()
        defer { lock.unlock() }
        return numberFormatter(locale: locale, currencyCode: currencyCode, maxFractionDigits: maxFractionDigits).string(from: number)
    }

    static func wholeNumber(_ value: Value) -> Int? {
        switch value {
        case let .int(integer):
            return integer.magnitude <= LocaleIntegerText.largest ? integer : nil
        case let .double(number):
            guard number.magnitude <= Double(LocaleIntegerText.largest), number.rounded() == number,
                  number != 0 || number.sign == .plus else { return nil }
            return Int(number)
        default: return nil
        }
    }

    static func formatInteger(_ value: Int, locale: Locale) -> String? {
        lock.lock()
        defer { lock.unlock() }
        return integerTexts.value(for: locale) {
            LocaleIntegerText(numberFormatter(locale: locale, currencyCode: nil, maxFractionDigits: nil))
        }?.text(value)
    }

    private static func numberFormatter(locale: Locale, currencyCode: String?, maxFractionDigits: Int?) -> NumberFormatter {
        let key = NumberKey(locale: locale, currencyCode: currencyCode, maxFractionDigits: maxFractionDigits)
        return numberCache.value(for: key) {
            let f = NumberFormatter()
            f.locale = locale
            if let currencyCode {
                f.numberStyle = .currency
                f.currencyCode = currencyCode
            } else {
                f.numberStyle = .decimal
                if let maxFractionDigits { f.maximumFractionDigits = maxFractionDigits }
            }
            LoomLocaleFormatters.applyGrouping(to: f, locale: locale)
            return f
        }
    }

    static func formatDate(_ date: Date, locale: Locale, timeZone: TimeZone, style: DateStyle) -> String {
        let timeZone = LoomLocaleFormatters.formatterZone(timeZone, at: date)
        let key = DateKey(locale: locale, timeZone: timeZone, style: style)
        lock.lock()
        defer { lock.unlock() }
        let formatter = dateCache.value(for: key) {
            let f = DateFormatter()
            f.locale = locale
            f.timeZone = timeZone
            set(style, on: f)
            return f
        }
        return formatter.string(from: date)
    }

    private static func set(_ style: DateStyle, on f: DateFormatter) {
        switch style {
        case .short: f.dateStyle = .short
        case .medium: f.dateStyle = .medium
        case .long: f.dateStyle = .long
        case .full: f.dateStyle = .full
        case .time: f.timeStyle = .short
        case .dateTime: f.dateStyle = .medium; f.timeStyle = .short
        case .shortDateTime: f.dateStyle = .short; f.timeStyle = .short
        case .longDateTime: f.dateStyle = .long; f.timeStyle = .short
        case .mediumDateTime, .dateTimeSeconds: f.dateStyle = .medium; f.timeStyle = .medium
        }
    }

    static func formatDate(_ date: Date, locale: Locale, timeZone: TimeZone, fixed: FixedDate) -> String {
        var fixed = fixed
        if let pattern = fixed.pattern { fixed.pattern = LoomLocaleFormatters.zonePattern(pattern, in: timeZone, at: date, locale: locale) }
        let timeZone = LoomLocaleFormatters.formatterZone(timeZone, at: date)
        let key = FixedDateKey(locale: locale, timeZone: timeZone, format: fixed)
        lock.lock()
        defer { lock.unlock() }
        let formatter = fixedDateCache.value(for: key) {
            let f = DateFormatter()
            f.locale = locale
            if fixed.gregorian {
                var calendar = Calendar(identifier: .gregorian)
                calendar.timeZone = timeZone
                f.calendar = calendar
            }
            f.timeZone = timeZone
            if let pattern = fixed.pattern { f.dateFormat = pattern } else { set(fixed.style, on: f) }
            return f
        }
        return formatter.string(from: date)
    }

    private static let fileSizePowers: [Int64] = [1, 1_000, 1_000_000, 1_000_000_000, 1_000_000_000_000, 1_000_000_000_000_000]

    private static func scaledFileSize(_ value: Double) -> (count: Double, exponent: Int) {
        guard value.isFinite, value >= 0 else { return (0, 0) }
        let largest = fileSizePowers.count - 1
        var exponent = value >= 1 ? Int(max(0, min(Double(largest), log10(value) / 3))) : 0
        if exponent < largest, (value / Double(fileSizePowers[exponent]) * 10).rounded(.toNearestOrEven) >= 10_000 { exponent += 1 }
        return (value / Double(fileSizePowers[exponent]), exponent)
    }

    @available(macOS 10.15, *)
    static func formatFileSize(_ value: Double, locale: Locale) -> String? {
        guard value.isFinite, value >= 0 else { return nil }
        let (count, exponent) = scaledFileSize(value)
        lock.lock()
        defer { lock.unlock() }
        return fileSizeTexts.update(for: locale, make: { LocaleFileSizeText() }) {
            $0.text(count, exponent: exponent) { systemFileSize(count, exponent: exponent, locale: locale) }
        }
    }

    static func formatDuration(_ seconds: Double, locale: Locale) -> String? {
        lock.lock()
        defer { lock.unlock() }
        let system = { systemDuration($0, locale: locale) }
        return durationTexts.update(for: locale, make: { LocaleDurationText(system) }) { $0.text(seconds, system) }
    }

    #if canImport(Darwin)
    @available(macOS 10.15, *)
    static func formatRelativeDate(_ date: Date, relativeTo reference: Date, locale: Locale, timeZone: TimeZone) -> String {
        let key = LocaleZoneKey(locale: locale, timeZone: timeZone)
        lock.lock()
        defer { lock.unlock() }
        let formatter = Modern.relativeCache.value(for: key) {
            let f = RelativeDateTimeFormatter()
            f.locale = locale
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = timeZone
            f.calendar = calendar
            return f
        }
        return formatter.localizedString(for: date, relativeTo: reference)
    }

    @available(macOS 10.15, *)
    static func systemFileSize(_ count: Double, exponent: Int, locale: Locale) -> String? {
        let measurement = Measurement(value: count, unit: Modern.units[exponent])
        let formatter = Modern.fileSizeCache.value(for: locale) {
            let f = MeasurementFormatter()
            f.locale = locale
            f.unitOptions = .providedUnit
            f.numberFormatter.maximumFractionDigits = 1
            return f
        }
        formatter.unitStyle = exponent == 0 ? .long : .medium
        return formatter.string(from: measurement)
    }

    static func systemDuration(_ seconds: Double, locale: Locale) -> String? {
        let formatter = durationCache.value(for: locale) {
            let f = DateComponentsFormatter()
            var calendar = Calendar(identifier: .gregorian)
            calendar.locale = locale
            f.calendar = calendar
            f.allowedUnits = [.day, .hour, .minute, .second]
            f.unitsStyle = .abbreviated
            f.maximumUnitCount = 2
            return f
        }
        return formatter.string(from: seconds)
    }

    private struct FullDurationKey: Hashable {
        let locale: Locale
        let hours: Bool
    }

    private static var fullDurationCache = BoundedCache<FullDurationKey, DateComponentsFormatter>()

    static func formatFullDuration(_ seconds: Double, locale: Locale) -> String? {
        let key = FullDurationKey(locale: locale, hours: seconds >= 3_600)
        lock.lock()
        defer { lock.unlock() }
        let formatter = fullDurationCache.value(for: key) {
            let f = DateComponentsFormatter()
            var calendar = Calendar.current
            calendar.locale = locale
            f.calendar = calendar
            f.allowedUnits = key.hours ? [.hour, .minute, .second] : [.minute, .second]
            f.unitsStyle = .full
            return f
        }
        return formatter.string(from: seconds)
    }
    #else
    static func formatRelativeDate(_ date: Date, relativeTo reference: Date, locale: Locale, timeZone: TimeZone) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        let elapsed = calendar.dateComponents([.year, .month, .weekOfMonth, .day, .hour, .minute, .second], from: reference, to: date)
        let units: [(component: Calendar.Component, field: Date.RelativeFormatStyle.Field)] = [
            (.year, .year), (.month, .month), (.weekOfMonth, .week), (.day, .day), (.hour, .hour), (.minute, .minute), (.second, .second),
        ]
        let largest = units.first { (elapsed.value(for: $0.component) ?? 0) != 0 } ?? (.second, .second)
        let count = elapsed.value(for: largest.component) ?? 0
        let start = Date(timeIntervalSinceReferenceDate: 0)
        calendar.timeZone = LoomDate.utc
        let end = calendar.date(byAdding: largest.component, value: abs(count), to: start) ?? start
        return Date.AnchoredRelativeFormatStyle(anchor: count < 0 ? start : end, allowedFields: [largest.field], presentation: .numeric, unitsStyle: .wide, locale: locale, calendar: calendar).format(count < 0 ? end : start)
    }

    static func systemFileSize(_ count: Double, exponent: Int, locale: Locale) -> String? {
        let units: [ByteCountFormatStyle.Units] = [.bytes, .kb, .mb, .gb, .tb, .pb]
        let sampleCount = Int64(min(count.rounded(), 999))
        let style = ByteCountFormatStyle(style: .decimal, allowedUnits: units[exponent], spellsOutZero: false, includesActualByteCount: false, locale: locale)
        let sample = style.format(sampleCount * fileSizePowers[exponent])
        let formatter = numberFormatter(locale: locale, currencyCode: nil, maxFractionDigits: 1)
        guard let sampleNumber = formatter.string(from: NSNumber(value: sampleCount)), let number = formatter.string(from: NSNumber(value: count)),
              let range = sample.range(of: sampleNumber) else { return nil }
        return sample.replacingCharacters(in: range, with: number)
    }

    static func formatFullDuration(_ seconds: Double, locale: Locale) -> String? {
        Duration.seconds(Int64(seconds)).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide).locale(locale))
    }

    static func systemDuration(_ seconds: Double, locale: Locale) -> String? {
        let total = Int64(seconds)
        var rest = total
        let shown = [86_400, 3_600, 60, 1].filter { (length: Int64) in
            defer { rest %= length }
            return rest >= length
        }
        let smallest = shown.prefix(2).last ?? 1
        let rounded = (total + smallest / 2) / smallest * smallest
        return Duration.seconds(rounded).formatted(.units(allowed: [.days, .hours, .minutes, .seconds], width: .narrow).locale(locale))
    }
    #endif

    static func formatISO8601(_ date: Date, in zone: TimeZone, fractionalSeconds: Bool) -> String {
        let zone = LoomLocaleFormatters.formatterZone(zone, at: date)
        let key = ISOKey(timeZone: zone, fractionalSeconds: fractionalSeconds)
        lock.lock()
        defer { lock.unlock() }
        let formatter = isoCache.value(for: key) {
            let f = ISO8601DateFormatter()
            f.timeZone = zone
            f.formatOptions = fractionalSeconds ? [.withInternetDateTime, .withFractionalSeconds] : [.withInternetDateTime]
            return f
        }
        return formatter.string(from: date)
    }
}

}
