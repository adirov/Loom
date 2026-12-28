public enum UnaryOp: UInt8 { case not, neg }

public enum BinaryOp: UInt8 {
    case add, sub, mul, div, mod, eq, ne, lt, le, gt, ge, and, or, coalesce

    public var shortCircuits: Bool { self == .and || self == .or || self == .coalesce }
}

public enum Builtin: UInt8, CaseIterable {
    case count, str, upper, lower, min, max, abs, round, floor, ceil, fixed, contains, join, l10n, plural, range, first, last, sum, sort, reverse, slice, filterEq, keys, trim, isEmpty, hex, compact, utf16, color, hsl, substring, padStart, padEnd, sin, cos, tan, atan2, pow, sqrt, random
    case unique, zip, chunk, split, replace, startsWith, endsWith, format, clamp, regexMatches
    case sha256, uuid, base64, base64Decode, formatNumber, formatCurrency, formatDate, relativeDate, formatFileSize, formatDuration, l10nPlural
    case jsonParse, jsonEncode, jsonDecode, dateParse, dateFormat, dateDayRange
    case mergeRecord, regexExtract, regexFindAll, parseInt, parseDouble
    case removeAt, indexOf, oklch, oklchToRGB, log
    case darker, lighter, mix
    case dateParts, shortTime, uses12HourClock, datePattern, formatPercent, currencyName, formatUnits
    case mixColors
    case bitAnd, bitOr, bitXor, shiftLeft, shiftRight, wrapMul, hash32
    case splitWhitespace, codepoints, fromCodepoints, emojiStripSkinTone, emojiWithSkinTone, emojiNormalize
    case formatCompactNumber
    case formatDatePattern
    case textRuns

    case capitalize, symbolAvailable, imageSize
    case percentEncode
    case placeDisc
    case luma
    case entries
    case keyLabel

    public var isInternal: Bool { self == .entries }

    private static let names = Dictionary(uniqueKeysWithValues: allCases.filter { !$0.isInternal }.map { (String(describing: $0), $0) })
        .merging([
            "len": .count, "string": .str, "tr": .l10n, "sorted": .sort, "reversed": .reverse, "where": .filterEq, "length": .utf16,
            "colour": .color, "hsla": .hsl, "substr": .substring, "$mergeRecord": .mergeRecord, "$removeAt": .removeAt, "$entries": .entries,
        ]) { $1 }

    public static func named(_ name: String) -> Builtin? { names[name] }
}

public enum EachOp: UInt8, CaseIterable {
    case map, filter, sum, sortBy, any, all, count, find, findIndex, minBy, maxBy, reduce, groupBy

    private static let names = Dictionary(uniqueKeysWithValues: allCases.map { (String(describing: $0), $0) })
        .merging(["len": .count, "first": .find]) { $1 }

    public static func named(_ name: String) -> EachOp? { names[name] }

    public var frame: Int { self == .reduce ? 3 : 2 }
}

public enum Instr: Hashable {
    case push(Value)
    case slot(Int32)
    case local(Int32)
    case field(LoomFieldSite)
    case index
    case unary(UnaryOp)
    case binary(BinaryOp)
    case jump(Int32)
    case jumpIfFalse(Int32)
    case shortCircuit(BinaryOp, Int32)
    case call(Builtin, UInt8)
    case concat(UInt16)
    case makeList(UInt16)
    case makeRecord(LoomRecordLiteral)
    case host(Int32, UInt8)
    case apply(Int32, UInt8)
    case each(EachOp, Int32, UInt8)
    case frame(UInt8)
    case store(UInt8)
    case localField(Int32, LoomFieldSite)
    case localIndex(Int32, Int32)

    public static func field(_ name: String) -> Instr { .field(LoomFieldSite.make(name)) }
    public static func makeRecord(_ keys: [String]) -> Instr { .makeRecord(LoomRecordLiteral(keys)) }

    var popCount: Int {
        switch self {
        case .push, .slot, .local, .localField, .localIndex, .jump, .frame: return 0
        case .field, .unary, .jumpIfFalse, .shortCircuit, .store: return 1
        case .index, .binary: return 2
        case let .call(_, n), let .host(_, n), let .apply(_, n): return Int(n)
        case let .concat(n), let .makeList(n): return Int(n)
        case let .makeRecord(literal): return literal.keys.count
        case let .each(op, _, _): return op == .reduce ? 2 : 1
        }
    }
}

extension Builtin {
    public var requiresEnvironment: Bool {
        switch self {
        case .l10n, .l10nPlural, .formatNumber, .formatCurrency, .formatDate, .relativeDate, .formatFileSize, .formatDuration, .symbolAvailable, .imageSize, .keyLabel: return true
        default: return isFormatBuiltin
        }
    }

    var dependsOnlyOnArguments: Bool { !requiresEnvironment && self != .plural && self != .random }

    var requiresVersion7: Bool { rawValue >= Builtin.unique.rawValue }
    var requiresVersion8: Bool { rawValue >= Builtin.jsonParse.rawValue }
}
