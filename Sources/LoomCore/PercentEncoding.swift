import Foundation

enum LoomPercentEncoding {
    private static let digits = Array("0123456789ABCDEF".utf8)
    private static let kept: [String: [Bool]] = Dictionary(uniqueKeysWithValues: ["path", "segment", "query", "fragment", "unreserved"].map { name in
        let allowed = VM.percentAllowed(.string(name))
        return (name, (0 ..< 256).map { byte in
            byte < 128 && (allowed?.contains(Unicode.Scalar(UInt8(byte))) == true || byte == 0x3B && name != "unreserved")
        })
    })

    static func encoded(_ text: String, _ mode: Value) -> String? {
        let name = mode == .null ? "path" : mode.asString ?? ""
        guard let kept = kept[name], name != "path" || !text.utf8.contains(0x3A) else { return nil }
        guard text.utf8.contains(where: { !kept[Int($0)] }) else { return text }
        var bytes: [UInt8] = []
        bytes.reserveCapacity(text.utf8.count * 3)
        for byte in text.utf8 {
            if kept[Int(byte)] {
                bytes.append(byte)
            } else {
                bytes.append(UInt8(ascii: "%"))
                bytes.append(digits[Int(byte >> 4)])
                bytes.append(digits[Int(byte & 15)])
            }
        }
        return String(decoding: bytes, as: UTF8.self)
    }
}

extension VM {
    private static let unreserved = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
    private static let pathSegment = CharacterSet.urlPathAllowed.subtracting(CharacterSet(charactersIn: "/?#%"))

    static func percentAllowed(_ name: Value) -> CharacterSet? {
        switch name {
        case .null, .string("path"): return .urlPathAllowed
        case .string("segment"): return pathSegment
        case .string("query"): return .urlQueryAllowed
        case .string("fragment"): return .urlFragmentAllowed
        case .string("host"): return .urlHostAllowed
        case .string("unreserved"): return unreserved
        default: return nil
        }
    }
}
