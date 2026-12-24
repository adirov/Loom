import Foundation
enum Old {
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
        let key = NumberKey(locale: locale, currencyCode: currencyCode, maxFractionDigits: maxFractionDigits)
        lock.lock()
        defer { lock.unlock() }
        let formatter = numberCache.value(for: key) {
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
        return formatter.string(from: number)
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
    static func formatFileSize(_ value: Double, locale: Locale) -> String {
        let scaled = scaledFileSize(value)
        let measurement = Measurement(value: scaled.count, unit: Modern.units[scaled.exponent])
        lock.lock()
        defer { lock.unlock() }
        let formatter = Modern.fileSizeCache.value(for: locale) {
            let f = MeasurementFormatter()
            f.locale = locale
            f.unitOptions = .providedUnit
            f.numberFormatter.maximumFractionDigits = 1
            return f
        }
        formatter.unitStyle = scaled.exponent == 0 ? .long : .medium
        return formatter.string(from: measurement)
    }

    static func formatDuration(_ seconds: Double, locale: Locale) -> String? {
        lock.lock()
        defer { lock.unlock() }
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

    static func formatFileSize(_ value: Double, locale: Locale) -> String? {
        guard value.isFinite, value >= 0 else { return nil }
        let units: [ByteCountFormatStyle.Units] = [.bytes, .kb, .mb, .gb, .tb, .pb]
        let scaled = scaledFileSize(value)
        let sampleCount = Int64(min(scaled.count.rounded(), 999))
        let style = ByteCountFormatStyle(style: .decimal, allowedUnits: units[scaled.exponent], spellsOutZero: false, includesActualByteCount: false, locale: locale)
        let sample = style.format(sampleCount * fileSizePowers[scaled.exponent])
        guard let sampleNumber = formatNumber(NSNumber(value: sampleCount), locale: locale, currencyCode: nil, maxFractionDigits: 1),
              let number = formatNumber(NSNumber(value: scaled.count), locale: locale, currencyCode: nil, maxFractionDigits: 1),
              let range = sample.range(of: sampleNumber) else { return nil }
        return sample.replacingCharacters(in: range, with: number)
    }

    static func formatFullDuration(_ seconds: Double, locale: Locale) -> String? {
        Duration.seconds(Int64(seconds)).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide).locale(locale))
    }

    static func formatDuration(_ seconds: Double, locale: Locale) -> String? {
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
