import Foundation
#if canImport(Glibc)
import Glibc
#endif
struct Random: RandomNumberGenerator { var s: UInt64 = 88172645463325252; mutating func next() -> UInt64 { s ^= s << 13; s ^= s >> 7; s ^= s << 17; return s } }
var random = Random()
let mode = CommandLine.arguments.dropFirst().first ?? "check"
func oldSize(_ v: Double, _ l: Locale) -> String? { Old.LoomFormatters.formatFileSize(v, locale: l) }
func newSize(_ v: Double, _ l: Locale) -> String? { New.LoomFormatters.formatFileSize(v, locale: l) }
func oldDuration(_ v: Double, _ l: Locale) -> String? { Old.LoomFormatters.formatDuration(v, locale: l) }
func newDuration(_ v: Double, _ l: Locale) -> String? { New.LoomFormatters.formatDuration(v, locale: l) }
if mode == "check" {
    let ids = (Set(Locale.availableIdentifiers).union(["ar@numbers=latn", "hi@numbers=deva", "th_TH@numbers=thai", "ar_EG@numbers=arab", "xx", "fa_IR", "en_US@calendar=buddhist"])).sorted()
    let scale = Int(CommandLine.arguments.dropFirst(2).first ?? "1") ?? 1
    var checked = [0, 0, 0], wrong = [0, 0, 0], fast = 0
    func same(_ kind: Int, _ a: String?, _ b: String?, _ note: @autoclosure () -> String) {
        checked[kind] += 1
        if a != b { wrong[kind] += 1; if wrong[kind] <= 20 { print("DIFF", note(), a ?? "nil", "|", b ?? "nil") } }
    }
    let edges: [Int] = [0, 1, 9, 10, 99, 100, 999, 1000, 1001, 9999, 10_000, 99_999, 100_000, 999_999, 1_000_000, 1 << 53, (1 << 53) + 1, .max, .min]
    for id in ids {
        if CommandLine.arguments.count > 3 { FileHandle.standardError.write(Data((id + "\n").utf8)) }
        let l = Locale(identifier: id)
        if New.LoomFormatters.formatInteger(1, locale: l) != nil { fast += 1 }
        for v in edges + edges.dropLast().map({ -$0 }) { for d in [nil, 0, 2] as [Int?] { same(0, oldNumber(.int(v), l, d), newNumber(.int(v), l, d), "\(id) int \(v)") } }
        for v in [0.0, -0.0, 1.0, -1.0, 1234.0, 0.5, -0.4, 1e15, 9_007_199_254_740_992, 1e16, 1e300, 1234.5678] { for d in [nil, 0, 2] as [Int?] { same(0, oldNumber(.double(v), l, d), newNumber(.double(v), l, d), "\(id) double \(v)") } }
        for _ in 0..<(100 * scale) {
            let v = Int(truncatingIfNeeded: random.next() >> UInt64.random(in: 0...63, using: &random)) * (Bool.random(using: &random) ? 1 : -1)
            same(0, oldNumber(.int(v), l, nil), newNumber(.int(v), l, nil), "\(id) int \(v)")
        }
        for v in [0, 1, 2, 999, 999.4, 999.5, 1000, 1049, 1050, 1051, 1150, 1250, 1350, 99_949, 99_950, 999_949, 999_950, 1e6, 1.05e6, 2.5e9, 7e12, 3e15, 9.5e18, 0.04, 0.05, 0.3, 1.46, 1.54, 1.46e6, 1.54e6, 1.46e9, 1.54e9, 1e300] as [Double] { for _ in 0..<2 { same(1, oldSize(v, l), newSize(v, l), "\(id) size \(v)") } }
        for _ in 0..<(150 * scale) {
            var v = pow(10, Double.random(in: 0...15.5, using: &random)); if Bool.random(using: &random) { v.round() }
            same(1, oldSize(v, l), newSize(v, l), "\(id) size \(v)")
        }
        for v in [0, 0.9, 1, 59, 59.99, 60, 61, 3599, 3600, 3601, 3629, 3630, 3659, 3660, 3689, 3690, 7199, 7200, 86_309, 86_310, 86_369, 86_370, 86_399, 86_400, 90_000, 172_800, 1e9] as [Double] { same(2, oldDuration(v, l), newDuration(v, l), "\(id) duration \(v)") }
        for _ in 0..<(150 * scale) {
            let v = Double.random(in: 0..<pow(10, Double.random(in: 1...5.2, using: &random)), using: &random)
            same(2, oldDuration(v, l), newDuration(v, l), "\(id) duration \(v)")
        }
    }
    for id in ["en_US", "ru_RU", "ar_EG", "ja_JP"] { let l = Locale(identifier: id); for s in 0...90_000 { same(2, oldDuration(Double(s), l), newDuration(Double(s), l), "\(id) duration \(s)") } }
    print("locales", ids.count, "with the short way for integers", fast, "| numbers, sizes, durations compared", checked, "different", wrong)
} else {
    let isNew = mode == "new", what = CommandLine.arguments[2], n = Int(CommandLine.arguments[3])!, l = Locale(identifier: CommandLine.arguments.count > 4 ? CommandLine.arguments[4] : "ru_RU")
    var sum = 0
    func run(_ f: (Int) -> String?) {
        for i in 0..<20 { sum += f(i)?.utf8.count ?? 0 }
        let start = DispatchTime.now().uptimeNanoseconds
        for i in 0..<n { sum &+= f(i)?.utf8.count ?? 0 }
        if n > 0 { print(mode, what, (DispatchTime.now().uptimeNanoseconds - start) / UInt64(n), "ns", sum) }
    }
    switch what {
    case "integer": run { isNew ? newNumber(.int($0 * 977), l, nil) : oldNumber(.int($0 * 977), l, nil) }
    case "fraction": run { isNew ? newNumber(.double(Double($0) + 0.37), l, 1) : oldNumber(.double(Double($0) + 0.37), l, 1) }
    case "size20": run { let v = Double($0 % 20 + 1) * 7_340_123; return isNew ? newSize(v, l) : oldSize(v, l) }
    case "sizeNew": run { let v = Double($0 + 1) * 104_857; return isNew ? newSize(v, l) : oldSize(v, l) }
    case "duration": run { let v = Double($0 * 37 % 7200); return isNew ? newDuration(v, l) : oldDuration(v, l) }
    case "hash": var d = [l: 1]; run { d[l]! += $0; return "" }
    case "durationWarm": for i in 0..<7200 { _ = isNew ? newDuration(Double(i), l) : nil }; run { let v = Double($0 * 37 % 7200); return isNew ? newDuration(v, l) : oldDuration(v, l) }
    default: fatalError()
    }
}
