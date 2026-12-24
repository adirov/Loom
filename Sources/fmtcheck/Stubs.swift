import Foundation
enum Value: Equatable { case null, int(Int), double(Double), string(String) }
struct LoomRecord { func allSatisfy(_ f: ((String, Value)) -> Bool) -> Bool { true }; subscript(_ k: String) -> Value? { nil } }
enum LoomDate { static let utc = TimeZone(secondsFromGMT: 0)! }
func oldNumber(_ v: Value, _ l: Locale, _ digits: Int?) -> String? {
    switch v {
    case let .int(i): return Old.LoomFormatters.formatNumber(Old.LoomFormatters.exactNumber(Int64(i)), locale: l, currencyCode: nil, maxFractionDigits: digits)
    case let .double(d): return Old.LoomFormatters.formatNumber(NSNumber(value: d), locale: l, currencyCode: nil, maxFractionDigits: digits)
    default: return nil
    }
}
func newNumber(_ v: Value, _ l: Locale, _ digits: Int?) -> String? {
    if let w = New.LoomFormatters.wholeNumber(v), let t = New.LoomFormatters.formatInteger(w, locale: l) { return t }
    switch v {
    case let .int(i): return New.LoomFormatters.formatNumber(New.LoomFormatters.exactNumber(Int64(i)), locale: l, currencyCode: nil, maxFractionDigits: digits)
    case let .double(d): return New.LoomFormatters.formatNumber(NSNumber(value: d), locale: l, currencyCode: nil, maxFractionDigits: digits)
    default: return nil
    }
}
