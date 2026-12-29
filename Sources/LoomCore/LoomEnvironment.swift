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
        let first = args.first ?? .null
        switch fn {
        case .jsonEncode:
            return LoomJSON.encode(first).map(Value.string) ?? .null
        case .dateParse:
            return first.asString.map(LoomDate.parse) ?? .null
        case .keyLabel: return first.asString.map { VM.string(LoomKeyNames.label($0)) } ?? .null
        default: return .null
        }
    }
}
