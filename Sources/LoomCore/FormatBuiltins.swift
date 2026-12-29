import Foundation

extension Builtin {
    var isFormatBuiltin: Bool {
        switch self {
        case .dateParts, .shortTime, .uses12HourClock, .datePattern, .formatPercent, .currencyName, .formatUnits, .formatCompactNumber, .formatDatePattern: return true
        default: return false
        }
    }
}

public enum LoomLocaleFormatters {
    private static let lock = NSLock()

    #if canImport(ObjectiveC)
    private static let currentUsesFahrenheit = usesFahrenheit(Locale.current)
    #endif

    static func usesFahrenheit(_ locale: Locale) -> Bool {
        #if canImport(ObjectiveC)
        let formatter = MeasurementFormatter()
        formatter.locale = locale
        return formatter.string(from: Measurement(value: 0, unit: UnitTemperature.fahrenheit)).contains("F")
        #else
        switch NSLocale.components(fromLocaleIdentifier: locale.identifier)["mu"]?.lowercased() {
        case "celsius": return false
        case "fahrenhe": return true
        default: break
        }
        switch Locale.Components(identifier: locale.identifier).measurementSystem {
        case .us: return true
        case .metric: return false
        default:
            let region = locale.region ?? Locale.Language(identifier: locale.language.maximalIdentifier).region
            return region == .unitedStates
        }
        #endif
    }

    public static func temperature(_ celsius: Double) -> String {
        #if canImport(ObjectiveC)
        return temperature(celsius, locale: Locale.current, fahrenheit: currentUsesFahrenheit)
        #else
        let locale = LoomEnvironmentDefaults.locale
        return temperature(celsius, locale: locale, fahrenheit: usesFahrenheit(locale))
        #endif
    }

    static func temperature(_ celsius: Double, locale: Locale, fahrenheit: Bool) -> String {
        let degrees = (fahrenheit ? celsius * 9 / 5 + 32 : celsius).rounded(.toNearestOrEven) + 0
        lock.lock()
        defer { lock.unlock() }
        let formatter = temperatureFormatters.value(for: locale) {
            let f = NumberFormatter()
            f.locale = locale
            f.maximumFractionDigits = 0
            return f
        }
        let number = formatter.string(from: NSNumber(value: degrees)) ?? String(format: "%.0f", degrees)
        return number + (fahrenheit ? "°F" : "°C")
    }

    private struct ZoneLocaleKey: Hashable {
        let locale: Locale
        let timeZone: TimeZone
        let pattern: String
    }

    private struct PatternKey: Hashable {
        let locale: Locale
        let timeZone: TimeZone
        let pattern: String
        let currentCalendar: Bool
        let template: Bool
    }

    private static var patternFormatters = LoomFormatters.BoundedCache<PatternKey, DateFormatter>()
    private static var patterns = LoomFormatters.BoundedCache<ZoneLocaleKey, String>()
    private static var percentFormatters = LoomFormatters.BoundedCache<FormatterKey<Locale, Int?>, NumberFormatter>()
    private static var temperatureFormatters = LoomFormatters.BoundedCache<Locale, NumberFormatter>()
    private static var separators = LoomFormatters.BoundedCache<Locale, (decimal: String, grouping: String)>()
    private static var calendars = LoomFormatters.BoundedCache<TimeZone, Calendar>()
    #if os(Linux) || os(Android)
    private static var zoneFiles = LoomFormatters.BoundedCache<String, Bool>()
    #endif

    static func locale(_ value: Value?, fallback: Locale) -> Locale? {
        guard let value, !value.isNull else { return fallback }
        guard let name = value.asString, !name.isEmpty, name.utf8.count <= 40,
              name.utf8.allSatisfy({ (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || [45, 46, 61, 64, 95].contains($0) }) else { return nil }
        #if canImport(Darwin)
        let components = NSLocale.components(fromLocaleIdentifier: name)
        guard components["numbers"] != nil else { return Locale(identifier: name) }
        return Locale(identifier: NSLocale.localeIdentifier(fromComponents: components))
        #else
        guard isLocaleName(name) else { return Locale(identifier: "und") }
        guard let numbers = Locale.Components(identifier: name).numberingSystem?.identifier else {
            let namesDigits = name.lowercased().split { "-_@=".contains($0) }.contains { $0 == "nu" || $0 == "numbers" }
            return Locale(identifier: namesDigits ? "und" : name)
        }
        guard numberingSystems.contains(numbers) else { return nil }
        return Locale(identifier: Locale.identifier(.icu, from: name))
        #endif
    }

    #if !canImport(Darwin)
    private static func isLocaleName(_ name: String) -> Bool {
        func tags(_ text: Substring) -> [Substring] { text.split(omittingEmptySubsequences: false) { $0 == "-" || $0 == "_" } }
        func isPlain(_ tag: Substring) -> Bool { tag.utf8.count <= 8 && !tag.contains { "=.@".contains($0) } }
        let halves = name.split(separator: "@", maxSplits: 1, omittingEmptySubsequences: false)
        let base = halves[0].split(separator: ".", maxSplits: 1, omittingEmptySubsequences: false), names = tags(base[0])
        guard names[0].utf8.count >= 2, names.allSatisfy(isPlain) else { return false }
        guard base.count == 1 || !base[1].contains("_") && tags(base[1]).count <= 2 && tags(base[1]).allSatisfy({ !$0.isEmpty && isPlain($0) }) else { return false }
        guard halves.count > 1 else { return true }
        let keyword = halves[1].split(separator: "=", omittingEmptySubsequences: false)
        return keyword.count == 2 && keyword.allSatisfy { !$0.isEmpty && !$0.contains("@") && !$0.contains(".") }
    }

    private static let numberingSystems = Set(Locale.NumberingSystem.availableNumberingSystems.map(\.identifier)).union(["native", "traditional", "finance"])
    #endif

    static func timeZone(_ value: Value?, fallback: TimeZone) -> TimeZone? {
        guard let value, !value.isNull else { return fallback }
        return LoomDate.zone(value)
    }

    static func formatterZone(_ zone: TimeZone, at date: Date) -> TimeZone {
        #if os(Windows)
        return TimeZone(secondsFromGMT: zone.secondsFromGMT(for: date)) ?? LoomDate.utc
        #elseif os(Linux) || os(Android)
        return hasFile(zone) ? zone : TimeZone(secondsFromGMT: zone.secondsFromGMT(for: date)) ?? LoomDate.utc
        #else
        return zone
        #endif
    }

    #if os(Linux) || os(Android)
    private static func hasFile(_ zone: TimeZone) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return zoneFiles.value(for: zone.identifier) { FileManager.default.fileExists(atPath: "/usr/share/zoneinfo/" + zone.identifier) }
    }
    #endif

    static func calendar(in zone: TimeZone) -> Calendar {
        var calendar = Calendar.current
        calendar.timeZone = zone
        return calendar
    }

    static func namesZone(_ pattern: String) -> Bool { pattern.utf8.contains { "zvV".utf8.contains($0) } }

    static func zonePattern(_ pattern: String, in zone: TimeZone, at date: Date, locale: Locale) -> String {
        #if canImport(Darwin)
        return pattern
        #else
        guard namesZone(pattern), formatterZone(zone, at: date) != zone else { return pattern }
        return replacingFields(in: pattern) { zoneName($0, of: zone, at: date, locale: locale) }
        #endif
    }

    #if !canImport(Darwin)
    static func zoneName(_ field: String, of zone: TimeZone, at date: Date, locale: Locale) -> String? {
        let format: Date.FormatString
        switch field {
        case "z", "zz", "zzz": format = "\(timeZone: .specificName(.short))"
        case "v": format = "\(timeZone: .genericName(.short))"
        case "vvvv": format = "\(timeZone: .genericName(.long))"
        case "V": format = "\(timeZone: .identifier(.short))"
        case "VV": format = "\(timeZone: .identifier(.long))"
        case "VVV": format = "\(timeZone: .exemplarLocation)"
        case "VVVV": format = "\(timeZone: .genericLocation)"
        default:
            guard field.hasPrefix("z") else { return nil }
            format = "\(timeZone: .specificName(.long))"
        }
        return Date.VerbatimFormatStyle(format: format, locale: locale, timeZone: zone, calendar: Calendar(identifier: .gregorian)).format(date)
    }
    #endif

    static func replacingFields(in pattern: String, with value: (String) -> String?) -> String {
        var made = "", text = "", quoted = false, rest = pattern.unicodeScalars[...]
        func add(_ scalar: Unicode.Scalar) {
            text.unicodeScalars.append(scalar)
            if scalar == "'" { text.unicodeScalars.append(scalar) }
        }
        func endText() {
            made += text.unicodeScalars.allSatisfy { $0 == "'" } ? text : "'" + text + "'"
            text = ""
        }
        while let scalar = rest.first {
            if scalar == "'" {
                rest.removeFirst()
                if rest.first == "'" { add(rest.removeFirst()) } else { quoted.toggle() }
            } else if quoted || !("a"..."z" ~= scalar || "A"..."Z" ~= scalar) {
                add(rest.removeFirst())
            } else {
                let field = String(rest.prefix { $0 == scalar })
                rest = rest.dropFirst(field.unicodeScalars.count)
                if let shown = value(field) { shown.unicodeScalars.forEach(add) } else {
                    endText()
                    made += field
                }
            }
        }
        endText()
        return made
    }

    private static let templateLetters = Set("GyYuUQqMLwWdDFgEecabBhHKkjJmsSAzZOvVXx ',-./:".utf8)

    static func isTemplate(_ text: String) -> Bool {
        !text.isEmpty && text.utf8.count <= 48 && text.utf8.allSatisfy { templateLetters.contains($0) }
    }

    static func templatePattern(_ template: String, locale: Locale) -> String {
        lock.lock()
        defer { lock.unlock() }
        let key = ZoneLocaleKey(locale: locale, timeZone: .current, pattern: template)
        return patterns.value(for: key) {
            localizedPattern(template, locale: locale)
        }
    }

    private static func localizedPattern(_ template: String, locale: Locale) -> String {
        let template = template.contains("w") ? template : template.replacingOccurrences(of: "Y", with: "y")
        return DateFormatter.dateFormat(fromTemplate: template, options: 0, locale: locale) ?? template
    }

    static func formatTemplate(_ date: Date, template: String, locale: Locale, timeZone: TimeZone) -> String {
        if namesZone(template) {
            return formatPattern(date, pattern: templatePattern(template, locale: locale), locale: locale, timeZone: timeZone, currentCalendar: false)
        }
        return formatPattern(date, pattern: template, locale: locale, timeZone: timeZone, currentCalendar: false, template: true)
    }

    static func formatPattern(_ date: Date, pattern: String, locale: Locale, timeZone: TimeZone, currentCalendar: Bool, template: Bool = false) -> String {
        let pattern = template ? pattern : zonePattern(pattern, in: timeZone, at: date, locale: locale)
        let timeZone = formatterZone(timeZone, at: date)
        lock.lock()
        defer { lock.unlock() }
        let key = PatternKey(locale: locale, timeZone: timeZone, pattern: pattern, currentCalendar: currentCalendar, template: template)
        let formatter = patternFormatters.value(for: key) {
            let f = DateFormatter()
            f.locale = locale
            if currentCalendar { f.calendar = calendar(in: timeZone) }
            f.timeZone = timeZone
            f.dateFormat = template ? localizedPattern(pattern, locale: locale) : pattern
            return f
        }
        return formatter.string(from: date)
    }

    static func shortTime(hour: Int, minute: Int, locale: Locale) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(hour * 3600 + minute * 60))
        return LoomFormatters.formatDate(date, locale: locale, timeZone: LoomDate.utc, style: .time)
    }

    static func percent(_ fraction: Double, maxFractionDigits: Int?, locale: Locale) -> String? {
        lock.lock()
        defer { lock.unlock() }
        let formatter = percentFormatters.value(for: FormatterKey(context: locale, option: maxFractionDigits)) {
            let f = NumberFormatter()
            f.locale = locale
            f.numberStyle = .percent
            if let maxFractionDigits { f.maximumFractionDigits = maxFractionDigits }
            applyGrouping(to: f, locale: locale)
            return f
        }
        return formatter.string(from: NSNumber(value: fraction))
    }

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

    static func numberSeparators(locale: Locale) -> (decimal: String, grouping: String) {
        lock.lock()
        defer { lock.unlock() }
        return separators.value(for: locale) {
            let f = NumberFormatter()
            f.locale = locale
            f.numberStyle = .decimal
            return (decimal: f.decimalSeparator ?? ".", grouping: f.groupingSeparator ?? ",")
        }
    }

    static func parts(of date: Date, timeZone: TimeZone) -> LoomDate.Parts {
        let offset = timeZone.secondsFromGMT(for: date)
        if let parts = LoomDate.parts(date, offset: offset) { return parts }
        lock.lock()
        let calendar = calendars.value(for: timeZone) {
            var made = Calendar(identifier: .gregorian)
            made.timeZone = timeZone
            return made
        }
        lock.unlock()
        let c = calendar.dateComponents([.year, .month, .day, .hour, .minute, .second, .weekday], from: date)
        let dayOfYear = calendar.ordinality(of: .day, in: .year, for: date) ?? 1
        return LoomDate.Parts(year: c.year ?? 1970, month: c.month ?? 1, day: c.day ?? 1, dayOfYear: dayOfYear,
                              hour: c.hour ?? 0, minute: c.minute ?? 0, second: c.second ?? 0, weekday: c.weekday ?? 1, offset: offset)
    }

    static let unitsDigitLimit = 80

    private static func foundationText(_ fn: Builtin, _ args: ValueBuffer, _ env: LoomEnvironment?) -> Value {
        let environmentLocale = env?.loomLocale ?? LoomEnvironmentDefaults.locale
        let environmentZone = env?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone
        func argument(_ index: Int) -> Value? { index < args.count ? args[index] : nil }
        switch fn {
        case .shortTime:
            guard let hour = argument(0)?.asInt, let minute = argument(1)?.asInt, (0...23).contains(hour), (0...59).contains(minute),
                  let locale = Self.locale(argument(2), fallback: environmentLocale) else { return .null }
            return VM.string(Self.shortTime(hour: hour, minute: minute, locale: locale))
        case .datePattern:
            guard let template = argument(0)?.asString, Self.isTemplate(template),
                  let locale = Self.locale(argument(1), fallback: environmentLocale) else { return .null }
            return VM.string(Self.templatePattern(template, locale: locale))
        case .formatPercent:
            guard let fraction = argument(0)?.asDouble, fraction.isFinite,
                  let locale = Self.locale(argument(2), fallback: environmentLocale) else { return .null }
            let option = argument(1) ?? .null
            guard option.isNull || option.asInt != nil else { return .null }
            let digits = option.asInt.map { max(0, min($0, 12)) }
            return Self.percent(fraction, maxFractionDigits: digits, locale: locale).map(VM.string) ?? .null
        case .formatDatePattern:
            guard let seconds = argument(0)?.asDouble, seconds.isFinite, seconds.magnitude <= 253_402_300_799,
                  let pattern = argument(1)?.asString, !pattern.isEmpty, pattern.utf8.count <= 64,
                  let locale = Self.locale(argument(2), fallback: environmentLocale),
                  let zone = Self.timeZone(argument(3), fallback: environmentZone) else { return .null }
            let calendar = argument(4)
            guard calendar == nil || calendar == .null || calendar?.asString == "current" || calendar?.asString == "locale" else { return .null }
            return VM.string(Self.formatPattern(Date(timeIntervalSince1970: seconds), pattern: pattern, locale: locale, timeZone: zone, currentCalendar: calendar?.asString == "current"))
        default: return .null
        }
    }

    public static func nativeFields(_ fn: Builtin, arguments: [Value], environment: LoomEnvironment? = nil) -> [Value]? {
        guard arguments.count <= 255 else { return nil }
        func arg(_ i: Int) -> Value { i < arguments.count ? arguments[i] : .null }
        let locale = environment?.loomLocale ?? LoomEnvironmentDefaults.locale
        let first = arg(0)
        switch fn {
        case .oklch:
            return cubeRoots(first)
        case .formatNumber, .formatCurrency:
            guard let n = first.asFiniteDouble else { return [.null] }
            let code = fn == .formatCurrency ? arg(1).asString : nil
            let digits = fn == .formatNumber ? arg(1).asInt.map { max(0, min($0, 12)) } : nil
            let number: NSNumber
            if case let .int(i) = first { number = LoomFormatters.exactNumber(Int64(i)) } else { number = NSNumber(value: n) }
            return [LoomFormatters.formatNumber(number, locale: locale, currencyCode: code, maxFractionDigits: digits).map(Value.string) ?? .null]
        case .formatDate, .relativeDate:
            guard let n = first.asFiniteDouble else { return [.null] }
            return [LoomFormatters.dateLabel(fn, value: n, args: ValueBuffer(arguments), locale: locale, timeZone: environment?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone)]
        case .formatPercent, .shortTime, .datePattern, .formatDatePattern:
            return [foundationText(fn, ValueBuffer(arguments), environment)]
        case .formatFileSize:
            guard let n = first.asFiniteDouble, n >= 0 else { return [.null] }
            let (count, exponent) = LoomFormatters.scaledFileSize(n)
            let label: String?
            if #available(macOS 10.15, *) {
                label = LoomFormatters.formatFileSize(n, locale: locale)
            } else {
                label = ByteCountFormatter.string(fromByteCount: first.asInt.map(Int64.init) ?? Int64.max, countStyle: .file)
            }
            return [.double(count), .int(exponent), label.map(VM.string) ?? .null]
        case .formatDuration:
            guard let n = first.asFiniteDouble, (0...253_402_300_799).contains(n) else { return [.null] }
            if arg(1).asString == "full" { return [LoomFormatters.formatFullDuration(n, locale: locale).map(Value.string) ?? .null] }
            let label = LoomFormatters.durationLabel(n, locale: locale)
            if n >= 86370 { return [label] }
            var whole = Int(n)
            if whole >= 3600 && whole % 3600 >= 60 { whole = (whole + 30) / 60 * 60 }
            return [.int(whole), label]
        case .formatCompactNumber, .uses12HourClock, .currencyName:
            guard let lang = self.locale(arg(fn == .uses12HourClock ? 0 : 1), fallback: locale) else { return [.null] }
            if fn == .formatCompactNumber { return [.string(lang.decimalSeparator ?? ".")] }
            if fn == .uses12HourClock { return [.string(DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: lang) ?? "H")] }
            guard let code = first.asString?.uppercased() else { return [.null] }
            return [lang, Locale(identifier: "en")].map { $0.localizedString(forCurrencyCode: code).map(Value.string) ?? .null }
        case .formatUnits:
            let separators = numberSeparators(locale: locale)
            return [.string(separators.decimal), .string(separators.grouping)]
        case .dateParts:
            guard let n = first.asFiniteDouble, abs(n) <= 253_402_300_799,
                  let zone = timeZone(arg(1), fallback: environment?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone) else { return [.null] }
            let p = parts(of: Date(timeIntervalSince1970: n), timeZone: zone)
            return [p.offset,p.year,p.month,p.day,p.dayOfYear,p.weekday,p.hour,p.minute,p.second].map(Value.int)
        case .dateFormat, .dateDayRange:
            guard let date = LoomDate.instant(first), let zone = LoomDate.zone(arg(1)) else { return [.null] }
            if fn == .dateFormat { return [LoomDate.format(date, in: zone)] }
            var iso = Calendar(identifier: .iso8601)
            iso.timeZone = zone
            guard let range = iso.dateInterval(of: .day, for: date) else { return [.null] }
            return [.double(range.start.timeIntervalSince1970), .double(range.end.timeIntervalSince1970)]
        default: return nil
        }
    }

    private static func cubeRoots(_ value: Value) -> [Value]? {
        guard let items = value.asList, items.count == 3 else { return nil }
        let rgb = items.compactMap(\.asFiniteDouble)
        guard rgb.count == 3 else { return nil }
        let linear = rgb.map { value -> Double in
            let c = Swift.min(Swift.max(value, 0), 1)
            return c <= 0.04045 ? c / 12.92 : Foundation.pow((c + 0.055) / 1.055, 2.4)
        }
        let x = 0.4122214708 * linear[0] + 0.5363325363 * linear[1] + 0.0514459929 * linear[2]
        let y = 0.2119034982 * linear[0] + 0.6806995451 * linear[1] + 0.1073969566 * linear[2]
        let z = 0.0883024619 * linear[0] + 0.2817188376 * linear[1] + 0.6299787005 * linear[2]
        return [x, y, z, cbrt(x), cbrt(y), cbrt(z)].map(Value.double)
    }
}
