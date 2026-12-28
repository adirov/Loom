import Foundation
import LoomWireBytes

extension VM {
    static func standardCall(_ fn: Builtin, _ args: ValueBuffer, _ env: LoomEnvironment?) -> Value {
        let first = args.first ?? .null
        let second = args.count > 1 ? args[1] : .null
        switch fn {
        case .jsonParse:
            return first.asString.flatMap(LoomJSON.parse) ?? .null
        case .jsonEncode:
            return LoomJSON.encode(first).map(Value.string) ?? .null
        case .jsonDecode:
            guard let text = first.asString, let value = LoomJSON.parse(text), LoomJSON.matches(value, schema: second) else { return .null }
            return value
        case .dateParse:
            return first.asString.map(LoomDate.parse) ?? .null
        case .dateFormat, .dateDayRange:
            guard let instant = LoomDate.instant(first), let zone = LoomDate.zone(second) else { return .null }
            return fn == .dateFormat ? LoomDate.format(instant, in: zone) : LoomDate.dayRange(instant, in: zone)
        case .unique:
            guard let items = first.asList, LoomRuntimeLimits.admits(first) else { return .null }
            var seen = Set<Value>()
            return .list(items.filter { item in
                if case let .double(number) = item, let integer = Int(exactly: number) {
                    return seen.insert(.int(integer)).inserted
                }
                return seen.insert(item).inserted
            })
        case .zip:
            guard let left = first.asList, let right = second.asList,
                  left.count <= collectionLimit, right.count <= collectionLimit else { return .null }
            return admitted(.list(Swift.zip(left, right).map { .list([$0, $1]) }))
        case .chunk:
            guard let items = first.asList, items.count <= collectionLimit, let size = second.asInt, size > 0 else { return .null }
            return admitted(.list(stride(from: 0, to: items.count, by: min(size, collectionLimit)).map { start in
                .list(Array(items[start..<(start + min(size, items.count - start))]))
            }))
        case .split:
            guard let text = first.asString, let separator = second.asString, !separator.isEmpty,
                  text.utf8.count <= stringLimit, separator.utf8.count <= stringLimit else { return .null }
            if separator.utf8.count == 1, let delimiter = separator.utf8.first {
                let bytes = text.utf8
                var parts: [Value] = []
                var start = bytes.startIndex
                if #available(macOS 26, *) {
                    let span = bytes.span
                    var count = 0
                    for i in span.indices where span[i] == delimiter {
                        count += 1
                        if count >= collectionLimit { return .null }
                    }
                    if count == 0 { return .list([first]) }
                    parts.reserveCapacity(count + 1)
                    for offset in span.indices where span[offset] == delimiter {
                        let index = bytes.index(bytes.startIndex, offsetBy: offset)
                        parts.append(.string(start == index ? "" : String(decoding: bytes[start..<index], as: UTF8.self)))
                        start = bytes.index(after: index)
                    }
                } else {
                    for index in bytes.indices where bytes[index] == delimiter {
                        guard parts.count < collectionLimit - 1 else { return .null }
                        parts.append(.string(String(decoding: bytes[start..<index], as: UTF8.self)))
                        start = bytes.index(after: index)
                    }
                }
                if start == bytes.startIndex { return .list([first]) }
                parts.append(.string(String(decoding: bytes[start...], as: UTF8.self)))
                return .list(parts)
            }
            if separator == "\r\n" {
                let bytes = text.utf8
                var parts: [Value] = []
                var start = bytes.startIndex
                var search = start
                while let newline = bytes[search...].firstIndex(of: 10) {
                    search = bytes.index(after: newline)
                    guard newline > start else { continue }
                    let carriageReturn = bytes.index(before: newline)
                    guard bytes[carriageReturn] == 13 else { continue }
                    guard parts.count < collectionLimit - 1 else { return .null }
                    parts.append(.string(String(decoding: bytes[start..<carriageReturn], as: UTF8.self)))
                    start = search
                }
                if parts.isEmpty { return .list([first]) }
                parts.append(.string(String(decoding: bytes[start...], as: UTF8.self)))
                return .list(parts)
            }
            var parts: [Value] = []
            var start = text.startIndex
            if #available(macOS 26, *), let matches = LoomText.literalMatches(of: separator, in: text) {
                guard matches.count < collectionLimit else { return .null }
                guard !matches.isEmpty else { return .list([first]) }
                parts.reserveCapacity(matches.count + 1)
                for offset in matches {
                    let match = text.utf8.index(text.startIndex, offsetBy: offset)
                    parts.append(.string(String(text[start..<match])))
                    start = text.utf8.index(match, offsetBy: separator.utf8.count)
                }
                parts.append(.string(String(text[start...])))
                return .list(parts)
            }
            while let match = text.range(of: separator, options: .literal, range: start..<text.endIndex) {
                guard parts.count < collectionLimit - 1 else { return .null }
                parts.append(.string(String(text[start..<match.lowerBound])))
                start = match.upperBound
            }
            parts.append(.string(String(text[start...])))
            return .list(parts)
        case .replace:
            guard let text = first.asString, let needle = second.asString, let replacement = args.count == 3 ? args[2].asString : nil,
                  text.utf8.count <= stringLimit, needle.utf8.count <= stringLimit, replacement.utf8.count <= stringLimit else { return .null }
            if text.utf8.count >= 128, needle.utf8.count == 1, let delimiter = needle.utf8.first,
               (32...126).contains(delimiter), let result = replaceASCII(first, text, delimiter: delimiter, replacement: replacement) {
                return result
            }
            if #available(macOS 26, *), let matches = LoomText.literalMatches(of: needle, in: text) {
                return replace(matches, of: needle, in: text, with: replacement) ?? first
            }
            guard !needle.isEmpty, let firstMatch = text.range(of: needle, options: .literal) else { return first }
            var out = ""
            var size = 0
            var start = text.startIndex
            var next: Range<String.Index>? = firstMatch
            while let match = next {
                let prefix = text[start..<match.lowerBound]
                size += prefix.utf8.count + replacement.utf8.count
                guard size <= stringLimit else { return .null }
                out.append(contentsOf: prefix)
                out.append(replacement)
                start = match.upperBound
                next = text.range(of: needle, options: .literal, range: start..<text.endIndex)
            }
            let tail = text[start...]
            guard size + tail.utf8.count <= stringLimit else { return .null }
            out.append(contentsOf: tail)
            return .string(out)
        case .startsWith, .endsWith:
            guard let text = first.asString, let part = second.asString else { return .null }
            return .bool(fn == .startsWith ? text.hasPrefix(part) : text.hasSuffix(part))
        case .format:
            guard let template = first.asString, let result = fill(template, args.dropFirst().map(\.text)) else { return .null }
            return .string(result)
        case .clamp:
            return args.count == 3 ? clamp(first, second, args[2]) : .null
        case .regexMatches:
            guard let text = first.asString, let pattern = second.asString,
                  let result = LoomRegex.matches(text, pattern: pattern, cache: (env as? HostEnvironment)?.regexPrograms) else { return .null }
            return .bool(result)
        case .regexExtract:
            guard let text = first.asString, let pattern = second.asString else { return .null }
            let group = args.count > 2 ? (args[2].asInt ?? 0) : 0
            return LoomRegex.extract(text, pattern: pattern, group: group, cache: (env as? HostEnvironment)?.regexPrograms).map(Value.string) ?? .null
        case .regexFindAll:
            guard let text = first.asString, let pattern = second.asString else { return .null }
            let limit = args.count > 2 ? (args[2].asInt ?? 32) : 32
            let group = args.count > 3 ? (args[3].asInt ?? 0) : 0
            guard let items = LoomRegex.findAll(text, pattern: pattern, limit: limit, group: group, cache: (env as? HostEnvironment)?.regexPrograms) else { return .null }
            return .list(items.map(Value.string))
        case .parseInt:
            switch first {
            case let .int(n): return .int(n)
            case let .double(d): return Int(exactly: d.rounded(.towardZero)).map(Value.int) ?? .null
            case let .string(s):
                guard let text = numericText(s, limit: 32), let n = Int(text) else { return .null }
                return .int(n)
            default: return .null
            }
        case .parseDouble:
            switch first {
            case let .int(n): return .double(Double(n))
            case let .double(d): return d.isFinite ? .double(d) : .null
            case let .string(s):
                guard let text = numericText(s, limit: 64), let d = Double(text), d.isFinite else { return .null }
                return .double(d)
            default: return .null
            }
        case .oklch:
            return oklch(first).map(Value.list) ?? .null
        case .oklchToRGB:
            guard let lch = colorComponents(first) else { return .null }
            let steps = args.count > 1 ? Swift.min(Swift.max(args[1].asInt ?? -1, -1), 64) : 40
            let factor = args.count > 2 ? args[2].asDouble ?? -1 : 0.95
            guard steps >= 0, factor > 0, factor < 1 else { return .null }
            return .list(oklchToSRGB(lch, steps: steps, factor: factor).map(Value.double))
        case .darker, .lighter:
            let amount = args.count > 1 ? second.asDouble : ColorRef.shadeAmount
            guard let base = ColorRef.operand(first), let amount,
                  let made = ColorRef.shaded(base, fn == .darker ? 1 - amount : 1 + amount) else { return .null }
            return colorString(made)
        case .mix:
            let amount = args.count > 2 ? args[2].asDouble : 0.5
            guard let a = ColorRef.operand(first), let b = ColorRef.operand(second), let amount,
                  let made = ColorRef.mixed(a, b, amount) else { return .null }
            return colorString(made)
        case .luma:
            if let rgb = colorComponents(first) { return luma(rgb) }
            guard case let .rgba(packed)? = ColorRef.operand(first) else { return .null }
            let rgb = ColorRef.components(packed)
            return luma([rgb.x, rgb.y, rgb.z])
        case .log:
            guard let value = first.asDouble, value > 0 else { return .null }
            guard args.count > 1 else { return .double(Foundation.log(value)) }
            guard let base = second.asDouble, base > 0, base != 1 else { return .null }
            let result: Double
            switch base {
            case 2: result = Foundation.log2(value)
            case 10: result = Foundation.log10(value)
            default: result = Foundation.log(value) / Foundation.log(base)
            }
            return result.isFinite ? .double(result) : .null
        case .indexOf:
            let start = args.count > 2 ? Swift.max(0, args[2].asInt ?? 0) : 0
            switch first {
            case let .list(items):
                guard start < items.count else { return .int(-1) }
                for i in start..<items.count where equal(items[i], second) { return .int(i) }
                return .int(-1)
            case let .string(text):
                guard let part = second.asString, text.utf8.count <= stringLimit, part.utf8.count <= stringLimit else { return .null }
                return .int(characterIndex(of: part, in: text, from: start))
            default: return .null
            }
        case .textRuns:
            guard let text = first.asString, text.utf8.count <= stringLimit, let marks = second.asList else { return .null }
            let base: LoomRecord?
            switch args.count > 2 ? args[2] : .null {
            case .null: base = nil
            case let .record(r): base = r
            default: return .null
            }
            return admitted(textRuns(text, marks: marks, base: base))
        case .removeAt:
            guard case var .list(items) = first, let i = second.asInt, i >= 0, i < items.count else { return first }
            items.remove(at: i)
            return .list(items)
        case .entries:
            return VM.entries(first)
        case .mergeRecord:
            let fieldLimit = 256
            if args.count == 2, case let .record(base) = first, case let .record(patch) = second,
               base.count <= fieldLimit {
                if base.shape.hasSameKeys(as: patch.shape) { return admitted(second) }
                if patch.count == 1, let index = base.shape.index(of: patch.shape.keys[0]) {
                    var values = base.values
                    values[index] = patch.values[0]
                    return admitted(.record(LoomRecord(shape: base.shape, values: values)))
                }
                if patch.count <= base.count {
                    var indices: [Int] = []
                    indices.reserveCapacity(patch.count)
                    for key in patch.shape.keys {
                        guard let index = base.shape.index(of: key) else { break }
                        indices.append(index)
                    }
                    if indices.count == patch.count {
                        var values = base.values
                        for (index, replacement) in zip(indices, patch.values) { values[index] = replacement }
                        return admitted(.record(LoomRecord(shape: base.shape, values: values)))
                    }
                }
            }
            var keys: [String] = []
            var values: [Value] = []
            var room = 0
            for case let .record(r) in args { room += r.count }
            keys.reserveCapacity(min(room, fieldLimit))
            values.reserveCapacity(min(room, fieldLimit))
            for arg in args {
                switch arg {
                case .null: continue
                case let .record(r):
                    guard r.count <= fieldLimit else { return .null }
                    r.merge(into: &keys, &values)
                    guard keys.count <= fieldLimit else { return .null }
                default: return .null
                }
            }
            return admitted(.record(LoomRecord(shape: LoomShape.of(sorted: keys), values: values)))
        case .sha256, .uuid:
            guard let text = first.asString, text.utf8.count <= stringLimit else { return .null }
            var digest = sha256(text)
            if fn == .sha256 { return .string(hexadecimal(digest)) }
            digest[6] = (digest[6] & 0x0f) | 0x80
            digest[8] = (digest[8] & 0x3f) | 0x80
            return .string(formattedUUID(digest))
        case .base64:
            guard let text = first.asString, text.utf8.count <= (stringLimit / 4) * 3 else { return .null }
            return .string(Data(text.utf8).base64EncodedString())
        case .base64Decode:
            guard let text = first.asString, text.utf8.count <= stringLimit, let bytes = LoomBase64.decode(text),
                  let decoded = String(data: bytes, encoding: .utf8) else { return .null }
            return .string(decoded)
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
        case .capitalize:
            let text = first.text
            return string(LoomText.capitalized(text) ?? text.capitalized)
        case .percentEncode:
            let text = first.text
            if let encoded = LoomPercentEncoding.encoded(text, second) { return string(encoded) }
            guard let allowed = percentAllowed(second), let encoded = text.addingPercentEncoding(withAllowedCharacters: allowed) else { return .null }
            return string(second == .string("unreserved") ? encoded : encoded.replacingOccurrences(of: "%3B", with: ";"))
        case .placeDisc:
            return LoomDiscPlacement.call(first)
        case .symbolAvailable:
            guard let name = first.asString else { return .bool(false) }
            return .bool(LoomSymbolAvailability.isAvailable(name, host: env))
        case .imageSize:
            guard let name = first.asString, !name.isEmpty else { return .null }
            return imageSizeValue(env?.imageSize(name))
        case .mixColors:
            guard args.count == 3 || args.count == 4, let from = ColorRef.operand(first), let to = ColorRef.operand(second), let fraction = args[2].asDouble, fraction.isFinite else { return .null }
            let hsb = args.count == 4 && args[3] == .string("hsb")
            let text = ColorRef.mixedGenericRGB(from, to, fraction, hsb: hsb).string
            return text.utf8.count <= ColorRef.maxMixedLength ? .string(text) : .null
        case .dateParts, .shortTime, .uses12HourClock, .datePattern, .formatPercent, .currencyName, .formatUnits, .formatCompactNumber, .formatDatePattern:
            return formatBuiltin(fn, args, env)
        case .bitAnd, .bitOr, .bitXor, .shiftLeft, .shiftRight, .wrapMul, .hash32:
            return integerBits(fn, args)
        case .keyLabel: return first.asString.map { VM.string(LoomKeyNames.label($0)) } ?? .null
        case .splitWhitespace, .codepoints, .fromCodepoints, .emojiStripSkinTone, .emojiWithSkinTone, .emojiNormalize:
            return LoomUnicode.call(fn, args)
        default: return .null
        }
    }

    static func hash32(_ a: Int, _ salt: Int) -> UInt32 {
        var x = UInt32(truncatingIfNeeded: (a &* 73_856_093) ^ (salt &* 19_349_663))
        x ^= x >> 13
        x = x &* 0x5bd1_e995
        x ^= x >> 15
        return x
    }

    static func integerBits(_ fn: Builtin, _ args: ValueBuffer) -> Value {
        guard args.count == 2, let a = exactInt(args[0]), let b = exactInt(args[1]) else { return .null }
        switch fn {
        case .bitAnd: return .int(a & b)
        case .bitOr: return .int(a | b)
        case .bitXor: return .int(a ^ b)
        case .shiftLeft: return .int(a << b)
        case .shiftRight: return .int(a >> b)
        case .wrapMul: return .int(a &* b)
        case .hash32: return .int(Int(hash32(a, b)))
        default: return .null
        }
    }

    private static func replace(_ matches: [Int], of needle: String, in text: String, with replacement: String) -> Value? {
        guard !matches.isEmpty else { return nil }
        let size = text.utf8.count + matches.count * (replacement.utf8.count - needle.utf8.count)
        guard size <= stringLimit else { return .null }
        var out = ""
        out.reserveCapacity(size)
        var start = text.startIndex
        for offset in matches {
            let match = text.utf8.index(text.startIndex, offsetBy: offset)
            out.append(contentsOf: text[start..<match])
            out.append(replacement)
            start = text.utf8.index(match, offsetBy: needle.utf8.count)
        }
        out.append(contentsOf: text[start...])
        return .string(out)
    }

    private static func replaceASCII(_ value: Value, _ text: String, delimiter: UInt8, replacement: String) -> Value? {
        let input = text.utf8
        var matches = 0
        for byte in input {
            guard byte < 128 else { return nil }
            if byte == delimiter { matches += 1 }
        }
        guard matches > 0 else { return value }
        let kept = input.count - matches
        let inserted = replacement.utf8.count
        guard inserted == 0 || matches <= (stringLimit - kept) / inserted else { return .null }
        let replacementBytes = Array(replacement.utf8)
        var output: [UInt8] = []
        output.reserveCapacity(kept + matches * inserted)
        for byte in input {
            if byte == delimiter { output.append(contentsOf: replacementBytes) }
            else { output.append(byte) }
        }
        return .string(String(decoding: output, as: UTF8.self))
    }

    private static func numericText(_ text: String, limit: Int) -> String? {
        let bytes = text.utf8
        if let first = bytes.first, (33...126).contains(first),
           let last = bytes.last, (33...126).contains(last) {
            return bytes.count <= limit ? text : nil
        }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return !trimmed.isEmpty && trimmed.utf8.count <= limit ? trimmed : nil
    }

    private static let hexDigits: [UInt8] = Array("0123456789abcdef".utf8)

    private static func colorString(_ c: ColorRef) -> Value {
        let text = c.string
        return text.utf8.count <= ColorRef.maxLength ? .string(text) : .null
    }

    private static func luma(_ rgb: [Double]) -> Value {
        let c = rgb.map { Swift.min(Swift.max($0, 0), 1) }
        return .double(0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2])
    }

    private static func oklabLinear(_ lightness: Double, _ chroma: Double, _ hue: Double) -> [Double] {
        let a = chroma * cos(hue), b = chroma * sin(hue)
        let l = lightness + 0.3963377774 * a + 0.2158037573 * b
        let m = lightness - 0.1055613458 * a - 0.0638541728 * b
        let s = lightness - 0.0894841775 * a - 1.2914855480 * b
        let l3 = l * l * l, m3 = m * m * m, s3 = s * s * s
        return [4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
                -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
                -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3]
    }

    private static func oklchToSRGB(_ lch: [Double], steps: Int, factor: Double) -> [Double] {
        var chroma = lch[1]
        var linear = oklabLinear(lch[0], chroma, lch[2])
        var tries = 0
        while linear.contains(where: { $0 < -0.001 || $0 > 1.001 }), tries < steps {
            chroma *= factor
            linear = oklabLinear(lch[0], chroma, lch[2])
            tries += 1
        }
        return linear.map { value -> Double in
            let y = Swift.min(Swift.max(value, 0), 1)
            return y <= 0.0031308 ? 12.92 * y : 1.055 * Foundation.pow(y, 1 / 2.4) - 0.055
        }
    }

    private static func sha256(_ text: String) -> [UInt8] {
        LoomSHA256.digest(Array(text.utf8))
    }

    private static func hexadecimal(_ bytes: [UInt8]) -> String {
        var out = [UInt8](repeating: 0, count: bytes.count * 2)
        for index in bytes.indices {
            let byte = bytes[index]
            out[index * 2] = hexDigits[Int(byte >> 4)]
            out[index * 2 + 1] = hexDigits[Int(byte & 0x0f)]
        }
        return String(decoding: out, as: UTF8.self)
    }

    private static func formattedUUID(_ digest: [UInt8]) -> String {
        var out = [UInt8](repeating: 45, count: 36)
        var cursor = 0
        for index in 0 ..< 16 {
            if index == 4 || index == 6 || index == 8 || index == 10 { cursor += 1 }
            let byte = digest[index]
            out[cursor] = hexDigits[Int(byte >> 4)]
            out[cursor + 1] = hexDigits[Int(byte & 0x0f)]
            cursor += 2
        }
        return String(decoding: out, as: UTF8.self)
    }
}
