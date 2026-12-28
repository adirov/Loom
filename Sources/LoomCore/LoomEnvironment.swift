import Foundation

package protocol LoomSeedObserver: AnyObject {
    func seed(_ value: Int)
}

public protocol LoomEnvironment: AnyObject {
    var loomLocale: Locale { get }
    var loomTimeZone: TimeZone { get }
    func localized(_ key: String) -> String
    func formatted(_ key: String, _ args: [Value]) -> String?
    func host(_ index: Int32, _ args: [Value]) -> Value
    func imageSize(_ name: String) -> CGSize?
    func drawsSymbol(_ name: String) -> Bool?
}

public enum LoomEnvironmentDefaults {
    struct Overrides {
        let locale: Locale?
        let timeZone: TimeZone?

        init(_ environment: [String: String] = ProcessInfo.processInfo.environment) {
            func value(_ name: String) -> String? { environment[name].flatMap { $0.isEmpty ? nil : $0 } }
            locale = value("LOOM_LOCALE").map(Locale.init(identifier:))
            timeZone = value("LOOM_TIMEZONE").flatMap(TimeZone.init(identifier:))
        }
    }

    static var overrides = Overrides()

    public static var locale: Locale { overrides.locale ?? SystemLocale.dates }
    static var numberLocale: Locale { overrides.locale ?? SystemLocale.numbers }
    public static var timeZone: TimeZone { overrides.timeZone ?? .current }
}

extension LoomEnvironment {
    public var loomLocale: Locale { LoomEnvironmentDefaults.locale }
    public var loomTimeZone: TimeZone { LoomEnvironmentDefaults.timeZone }
    public func formatted(_ key: String, _ args: [Value]) -> String? { nil }
    public func host(_ index: Int32, _ args: [Value]) -> Value { .null }
    public func imageSize(_ name: String) -> CGSize? { nil }
    public func drawsSymbol(_ name: String) -> Bool? { nil }
}

public final class DefaultEnvironment: LoomEnvironment {
    public var strings: [String: String]
    public init(strings: [String: String] = [:]) { self.strings = strings }
    public func localized(_ key: String) -> String { strings[key] ?? key }
}

extension VM {
    static func imageSizeValue(_ size: CGSize?) -> Value {
        guard let size, size.width.isFinite, size.height.isFinite, size.width >= 0, size.height >= 0 else { return .null }
        func number(_ x: CGFloat) -> Value { x.rounded() == x && x < 1e9 ? .int(Int(x)) : .double(Double(x)) }
        return .list([number(size.width), number(size.height)])
    }

    static func hostValue(_ fn: Builtin, _ args: ValueBuffer, _ env: LoomEnvironment?) -> Value {
        let first = args.first ?? .null, second = args.at(1) ?? .null
        switch fn {
        case .l10n:
            if args.count > 1, let s = env?.formatted(first.text, Array(args.dropFirst())) { return string(s) }
            let format = env?.localized(first.text) ?? first.text
            if args.count == 1 { return string(format) }
            let values = args.dropFirst().map { $0.text }
            return fill(format, values).map(Value.string) ?? .null
        case .jsonEncode:
            return LoomJSON.encode(first).map(Value.string) ?? .null
        case .dateParse:
            return first.asString.map(LoomDate.parse) ?? .null
        case .dateFormat, .dateDayRange:
            guard let instant = LoomDate.instant(first), let zone = LoomDate.zone(second) else { return .null }
            return fn == .dateFormat ? LoomDate.format(instant, in: zone) : LoomDate.dayRange(instant, in: zone)
        case .oklch:
            return oklch(first).map(Value.list) ?? .null
        case .l10nPlural:
            guard let key = first.asString, let count = second.asInt else { return .null }
            let pluralKey = key.hasSuffix("_other") ? key : key + "_other"
            let values = [.int(count)] + Array(args.dropFirst(2))
            if let translated = env?.formatted(pluralKey, values) { return string(translated) }
            let singularKey = String(pluralKey.dropLast(6)) + "_one"
            let fallback = count.magnitude == 1 ? singularKey : pluralKey
            var template = env?.localized(fallback) ?? fallback
            if template == fallback, fallback != pluralKey { template = env?.localized(pluralKey) ?? pluralKey }
            return fill(template, values.map(\.text)).map(Value.string) ?? .null
        case .formatNumber, .formatCurrency, .formatDate, .relativeDate, .formatFileSize, .formatDuration:
            return localizedFormat(fn, args, env)
        case .symbolAvailable:
            guard let name = first.asString else { return .bool(false) }
            return .bool(LoomSymbolAvailability.isAvailable(name, host: env))
        case .imageSize:
            guard let name = first.asString, !name.isEmpty else { return .null }
            return imageSizeValue(env?.imageSize(name))
        case .dateParts, .shortTime, .uses12HourClock, .datePattern, .formatPercent, .currencyName, .formatUnits, .formatCompactNumber, .formatDatePattern:
            return formatBuiltin(fn, args, env)
        case .keyLabel: return first.asString.map { VM.string(LoomKeyNames.label($0)) } ?? .null
        default: return .null
        }
    }
}
