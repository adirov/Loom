import CLoomBridge

enum LoomCodeInlineColor: Equatable {
    case token(String)
    case hex(String)
}

enum LoomCodeLineScanner {
    static func colorTokens(in line: String, limit: Int = 3) -> [LoomCodeInlineColor] {
        scan(line, limit, colors: true) { $0 == 1 ? .token($1) : .hex($1) }
    }

    static func imageCalls(in line: String, limit: Int = 2) -> [String] {
        scan(line, limit, colors: false) { _, name in name }
    }

    private static func scan<T>(_ line: String, _ limit: Int, colors: Bool, _ make: (UInt8, String) -> T) -> [T] {
        guard limit > 0, !line.isEmpty else { return [] }
        let read = colors ? loom_code_colors : loom_code_images
        let length = line.utf8.count
        var empty: UInt8 = 0
        if read(UInt64(limit), line, length, &empty, 1) == LOOM_BRIDGE_DONE { return [] }
        let count = length + 5 * min(limit, length / 4) + 1
        var output = [UInt8](repeating: 0, count: count)
        guard read(UInt64(limit), line, length, &output, count) == LOOM_BRIDGE_DONE else { return [] }
        var result: [T] = []
        var index = 0
        while output[index] != 0 {
            let tag = output[index]
            guard count - index > 5 else { return [] }
            let length = (1...4).reversed().reduce(0) { $0 << 8 | Int(output[index + $1]) }
            index += 5
            guard length < count - index else { return [] }
            result.append(make(tag, String(decoding: output[index..<(index + length)], as: UTF8.self)))
            index += length
        }
        return result
    }
}
