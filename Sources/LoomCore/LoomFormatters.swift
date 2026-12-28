import Foundation

extension VM {
    static func localizedFormat(_ fn: Builtin, _ args: ValueBuffer, _ env: LoomEnvironment?) -> Value {
        guard let input = args.first, let value = input.asDouble, value.isFinite else { return .null }
        let option = args.count > 1 ? args[1] : .null
        let locale = env?.loomLocale ?? LoomEnvironmentDefaults.locale
        let timeZone = env?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone
        switch fn {
        case .formatNumber, .formatCurrency:
            let currencyCode = fn == .formatCurrency ? option.asString : nil
            if fn == .formatCurrency {
                guard let code = currencyCode, code.utf8.count == 3, code.utf8.allSatisfy({ (65...90).contains($0) }) else { return .null }
            }
            let maxFractionDigits = currencyCode == nil ? option.asInt.map { max(0, min($0, 12)) } : nil
            if currencyCode == nil, let whole = LoomFormatters.wholeNumber(input),
               let text = LoomFormatters.formatInteger(whole, locale: locale) { return string(text) }
            let number: NSNumber
            if case let .int(integer) = input { number = LoomFormatters.exactNumber(Int64(integer)) } else { number = NSNumber(value: value) }
            return LoomFormatters.formatNumber(number, locale: locale, currencyCode: currencyCode, maxFractionDigits: maxFractionDigits).map(string) ?? .null
        case .formatDate, .relativeDate:
            return LoomFormatters.dateLabel(fn, value: value, args: args, locale: locale, timeZone: timeZone)
        case .formatFileSize:
            guard value >= 0 else { return .null }
            if #available(macOS 10.15, *) {
                return LoomFormatters.formatFileSize(value, locale: locale).map(string) ?? .null
            }
            return string(ByteCountFormatter.string(fromByteCount: input.asInt.map(Int64.init) ?? Int64.max, countStyle: .file))
        case .formatDuration:
            if option.asString == "full" {
                guard value >= 0, value <= 253_402_300_799 else { return .null }
                return LoomFormatters.formatFullDuration(value, locale: locale).map(string) ?? .null
            }
            return LoomFormatters.durationLabel(value, locale: locale)
        default: return .null
        }
    }
}

struct FormatterKey<Context: Hashable, Option: Hashable>: Hashable {
    let context: Context
    let option: Option
}

enum LoomFormatters {
    static func dateLabel(_ fn: Builtin, value: Double, args: ValueBuffer, locale: Locale, timeZone: TimeZone) -> Value {
        let option = args.count > 1 ? args[1] : .null
        switch fn {
        case .formatDate:
            guard value.magnitude <= 253_402_300_799,
                  let zoned = LoomLocaleFormatters.locale(args.count > 2 ? args[2] : nil, fallback: locale),
                  let zone = LoomLocaleFormatters.timeZone(args.count > 3 ? args[3] : nil, fallback: timeZone) else { return .null }
            if case let .record(format) = option {
                guard let fixed = LoomFormatters.FixedDate(format) else { return .null }
                return VM.string(LoomFormatters.formatDate(Date(timeIntervalSince1970: value), locale: zoned, timeZone: zone, fixed: fixed))
            }
            let name = option.isNull ? "medium" : option.asString ?? ""
            if let style = LoomFormatters.DateStyle(rawValue: name) {
                return VM.string(LoomFormatters.formatDate(Date(timeIntervalSince1970: value), locale: zoned, timeZone: zone, style: style))
            }
            guard LoomLocaleFormatters.isTemplate(name) else { return .null }
            return VM.string(LoomLocaleFormatters.formatTemplate(Date(timeIntervalSince1970: value), template: name, locale: zoned, timeZone: zone))
        case .relativeDate:
            guard let reference = option.asDouble, reference.isFinite,
                  reference.magnitude <= 253_402_300_799, value.magnitude <= 253_402_300_799 else { return .null }
            if #available(macOS 10.15, *) {
                return VM.string(LoomFormatters.formatRelativeDate(Date(timeIntervalSince1970: value), relativeTo: Date(timeIntervalSince1970: reference), locale: locale, timeZone: timeZone))
            }
            return durationLabel(abs(value - reference), locale: locale)
        default: return .null
        }
    }

    static func durationLabel(_ seconds: Double, locale: Locale) -> Value {
        guard seconds >= 0, seconds <= 253_402_300_799 else { return .null }
        return formatDuration(seconds, locale: locale).map(VM.string) ?? .null
    }

    enum DateStyle: String {
        case short, medium, long, full, time, dateTime, shortDateTime, longDateTime, mediumDateTime, dateTimeSeconds
    }

    struct FixedDate: Hashable {
        var pattern: String?
        let style: DateStyle
        let gregorian: Bool

        init(style: DateStyle) {
            self.style = style
            self.gregorian = false
        }

        init?(_ record: LoomRecord) {
            guard record.allSatisfy({ ["pattern", "style", "calendar"].contains($0.0) }) else { return nil }
            let calendar = record["calendar"] ?? .null
            guard calendar.isNull || calendar == .string("gregorian") else { return nil }
            gregorian = !calendar.isNull
            let format = record["pattern"] ?? .null, named = record["style"] ?? .null
            guard format.isNull || (named.isNull && format.asString.map { !$0.isEmpty && $0.utf8.count <= 64 } == true),
                  let style = named.isNull ? DateStyle.medium : named.asString.flatMap(DateStyle.init(rawValue:)) else { return nil }
            self.pattern = format.asString
            self.style = style
        }
    }

    private struct FixedDateKey: Hashable {
        let locale: Locale
        let timeZone: TimeZone
        let format: FixedDate
    }

    struct BoundedCache<Key: Hashable, Entry> {
        private var entries: [Key: Entry] = [:]
        mutating func value(for key: Key, make: () -> Entry) -> Entry {
            update(for: key, make: make) { $0 }
        }

        mutating func update<Result>(for key: Key, make: () -> Entry, _ body: (inout Entry) -> Result) -> Result {
            if entries[key] == nil, entries.count >= 64 { entries.removeAll(keepingCapacity: true) }
            return body(&entries[key, default: make()])
        }
    }

    private struct NumberKey: Hashable {
        let locale: Locale
        let currencyCode: String?
        let maxFractionDigits: Int?
    }

    private static let lock = NSLock()
    private static var numberCache = BoundedCache<NumberKey, NumberFormatter>()
    private static var integerTexts = BoundedCache<Locale, LocaleIntegerText?>()
    private static var durationTexts = BoundedCache<Locale, LocaleDurationText>()
    private static var fileSizeTexts = BoundedCache<Locale, LocaleFileSizeText>()
    private static var fixedDateCache = BoundedCache<FixedDateKey, DateFormatter>()
    #if canImport(Darwin)
    private static var durationCache = BoundedCache<Locale, DateComponentsFormatter>()
    #endif
    private static var isoCache = BoundedCache<FormatterKey<TimeZone, Bool>, ISO8601DateFormatter>()

    #if canImport(Darwin)
    @available(macOS 10.15, *)
    private enum Modern {
        static let units: [UnitInformationStorage] = [.bytes, .kilobytes, .megabytes, .gigabytes, .terabytes, .petabytes]
        static var relativeCache = BoundedCache<FormatterKey<Locale, TimeZone>, RelativeDateTimeFormatter>()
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
        formatDate(date, locale: locale, timeZone: timeZone, fixed: FixedDate(style: style))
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

    static func scaledFileSize(_ value: Double) -> (count: Double, exponent: Int) {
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
        let key = FormatterKey(context: locale, option: timeZone)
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

    private static var fullDurationCache = BoundedCache<FormatterKey<Locale, Bool>, DateComponentsFormatter>()

    static func formatFullDuration(_ seconds: Double, locale: Locale) -> String? {
        let key = FormatterKey(context: locale, option: seconds >= 3_600)
        lock.lock()
        defer { lock.unlock() }
        let formatter = fullDurationCache.value(for: key) {
            let f = DateComponentsFormatter()
            var calendar = Calendar.current
            calendar.locale = locale
            f.calendar = calendar
            f.allowedUnits = (seconds >= 3_600) ? [.hour, .minute, .second] : [.minute, .second]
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
        let key = FormatterKey(context: zone, option: fractionalSeconds)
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
