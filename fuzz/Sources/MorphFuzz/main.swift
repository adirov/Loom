import Foundation

setvbuf(stdout, nil, _IOLBF, 0)
nonisolated(unsafe) var stage = ""
nonisolated(unsafe) var textA: [UInt16] = [], textB: [UInt16] = []
func hex(_ u: [UInt16]) -> String { u.map { String($0, radix: 16) }.joined(separator: " ") }
func fail(_ what: String) -> Never {
    print("FAIL \(what) in \(stage)\n  a: \(hex(textA))\n  b: \(hex(textB))")
    exit(1)
}
for s in [SIGTRAP, SIGILL, SIGSEGV, SIGABRT] { signal(s) { n in fail("signal \(n)") } }

struct Random {
    var state: UInt64
    mutating func callAsFunction(_ n: Int) -> Int {
        state ^= state << 13
        state ^= state >> 7
        state ^= state << 17
        return Int((state &* 2685821657736338717) >> 33) % n
    }
}
func ns(_ u: [UInt16]) -> NSString { NSString(characters: u, length: u.count) }

func fuzz(seed: UInt64, seconds: Double) {
    var r = Random(state: seed &* 0x9E37_79B9_7F4A_7C15 | 1)
    let plain: [UInt16] = (0...0x2200).map { UInt16($0) }.filter(OldDiff.isPlain)
    let hard: [[UInt16]] = [[0x301], [0x200D], [0xFE0F], [0xD83D, 0xDC68, 0x200D, 0xD83D, 0xDC69, 0x200D, 0xD83D, 0xDC67], [0xD83C, 0xDDF7, 0xD83C, 0xDDFA], [0xD83C, 0xDDFA],
        [0xD83D, 0xDC4D, 0xD83C, 0xDFFD], [0xD83C, 0xDFFD], [0xD55C], [0x1100, 0x1161], [0x1112, 0x1161, 0x11AB], [0x11A8], [0xAC00], [0xAC01], [0x600], [0x903], [0x915, 0x94D, 0x937], [0xE33], [0xE01, 0xE31],
        [0x9CB], [0x9C7, 0x9BE], [0xB94], [0xB92, 0xBD7], [0xF73], [0xF71, 0xF72], [0xD804, 0xDC9A], [0xD804, 0xDC99, 0xD804, 0xDCBA], [0xD81B, 0xDD68], [0xD81B, 0xDD67], [0xD81B, 0xDD63], [0xD81B, 0xDD69],
        [0x200B], [0xAD], [0x7F], [0x85], [0x2028], [0x23, 0xFE0F, 0x20E3], [0x308], [0x0D, 0x0A], [0x0A], [0x00], [0xA9], [0x203C], [0x4E2D], [0x3099], [0x304B, 0x3099], [0x304C], [0xD83D], [0xDC4D],
        [0xF860], [0xF861], [0xF862], [0xF86B], [0xF86C], [0xD801, 0xDC00], [0x34F], [0x65, 0x301], [0xE9], [0x438, 0x306], [0x439], [0x415, 0x308], [0x401], [0x212A], [0x4B], [0x212B], [0xC5], [0x41, 0x30A],
        [0x37E], [0x3B], [0x374], [0x2B9], [0x387], [0xB7], [0x1FEF], [0x60], [0x1F71], [0x3AC], [0x3B1, 0x301], [0x226E], [0x3C, 0x338], [0xF900], [0x8C48], [0xD87E, 0xDC00], [0x4E3D], [0x323, 0x307, 0x73],
        [0x73, 0x307, 0x323], [0x73, 0x323, 0x307], [0x1E69], [0xFFFD], [0x2126], [0x3A9]]
    func piece(_ mode: Int) -> [UInt16] {
        if r(mode == 0 ? 2 : mode == 1 ? 6 : 40) == 0 { return hard[r(hard.count)] }
        if r(4) == 0 { return [0x20] }
        return [r(3) == 0 ? plain[r(plain.count)] : mode == 3 ? UInt16(97 + r(3)) : UInt16(r(127))]
    }
    func pieces(_ n: Int, _ mode: Int) -> [UInt16] { (0..<n).flatMap { _ in piece(mode) } }
    func check(_ x: NSString, _ y: NSString) {
        stage = "old pairs"; let p = OldDiff.pairs(x, y)
        stage = "new pairs"; let q = TextMorphDiff.pairs(x, y)
        if p != q { fail("pairs \(p) \(q)") }
        for expand in [false, true] {
            stage = "window"
            let u = OldDiff.window(x, y, expandToSpace: expand), v = TextMorphDiff.window(x, y, expandToSpace: expand)
            if u.a != v.a || u.b != v.b { fail("window \(expand) \(u) \(v)") }
        }
    }
    func checkLetters(_ s: String, _ units: Range<Int>, _ byte: Int) {
        stage = "old letters \(units)"; let o = OldLetters.letters(of: s, in: units, from: byte)
        stage = "new letters \(units)"; let n = NewLetters.letters(of: s, in: units, from: byte)
        if o.count != n.count || zip(o, n).contains(where: { $0.bytes != $1.bytes || $0.units != $1.units }) { fail("letters \(o) \(n)") }
    }
    var texts = 0, paired = 0
    let end = Date().addingTimeInterval(seconds)
    while Date() < end {
        let mode = r(4), size = r(20) == 0 ? 400 : r(4) == 0 ? 90 : 14
        var a = pieces(1 + r(size), mode), b = a
        for _ in 0..<(1 + r(5)) {
            let at = r(b.count + 1), n = min(r(6), b.count - at)
            b.replaceSubrange(at..<(at + n), with: pieces(r(6), mode))
        }
        if r(3) == 0 { b = Array((String(decoding: b, as: UTF16.self) as NSString).decomposedStringWithCanonicalMapping.utf16) }
        if r(10) == 0 { b = pieces(1 + r(size), mode) }
        if r(2) == 0 { swap(&a, &b) }
        if a.isEmpty { a = [97] }
        textA = a
        textB = b
        let x = ns(a), y = ns(b)
        check(x, y)
        let l1 = r(a.count), l2 = r(b.count + 1)
        let ra = NSRange(location: l1, length: r(a.count - l1 + 1)), rb = NSRange(location: l2, length: r(b.count - l2 + 1))
        var p: [Int: Int] = [:], q: [Int: Int] = [:]
        stage = "old range \(ra) \(rb)"; OldDiff.pairs(in: x, y, rangeA: ra, rangeB: rb, into: &p)
        stage = "new range \(ra) \(rb)"; TextMorphDiff.pairs(in: x, y, rangeA: ra, rangeB: rb, into: &q)
        if p != q { fail("range \(p) \(q)") }
        stage = "old graphemes \(ra)"; let old = OldDiff.graphemes(x, in: ra)
        stage = "new graphemes \(ra)"; let new = TextMorphDiff.Letters(x, in: ra)
        if old.count != new.graphemes.count { fail("graphemes") }
        for (k, o) in old.enumerated() {
            let n = new.graphemes[k]
            if o.location != n.location || o.text.utf16.count != n.length || "\(o.kind)" != "\(n.kind)" || o.text != new.text(new.graphemes[k...k]) { fail("grapheme \(k)") }
        }
        let s = String(decoding: a, as: UTF16.self), count = s.utf16.count, lo = r(count + 1), hi = lo + r(count - lo + 1)
        textA = Array(s.utf16)
        checkLetters(s, 0..<count, 0)
        checkLetters(s, lo..<hi, r(1000))
        texts += 1
        paired += p.isEmpty ? 0 : 1
    }
    print("seed \(seed): \(texts) texts equal, \(paired) with pairs in the range, \(splitWords) equal words with different letter counts")
}

func scan() {
    var parts = Set<UInt32>()
    for u in (0...0x2200).map({ UInt16($0) }).filter(OldDiff.isPlain) { for p in String(Character(Unicode.Scalar(u)!)).decomposedStringWithCanonicalMapping.unicodeScalars { parts.insert(p.value) } }
    var bad = 0
    for v in UInt32(0x2200)...0x10FFFF {
        guard let u = Unicode.Scalar(v) else { continue }
        if String(Character(u)).decomposedStringWithCanonicalMapping.unicodeScalars.allSatisfy({ parts.contains($0.value) }) { bad += 1 }
    }
    print("scalars from U+2200 on that plain text could spell: \(bad)")
    if bad > 0 { exit(1) }
}

func cost() -> Int {
    #if canImport(Darwin)
    var i = rusage_info_v4()
    _ = withUnsafeMutablePointer(to: &i) { $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0) } }
    return Int(i.ri_instructions)
    #else
    var t = timespec()
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t)
    return t.tv_sec * 1_000_000_000 + t.tv_nsec
    #endif
}

func bench() {
    let en = "Hey, are we still on for tonight? I booked a table at 7:30, the place is right next to the station so you can walk. Let me know if Anna is coming too, I would need to call them and ask for one more chair."
    let ru = "Привет! Мы ещё встречаемся сегодня вечером? Я забронировал столик на 19:30, это место прямо рядом со станцией, можно дойти пешком. Напиши, если Аня тоже придёт, тогда я позвоню и попрошу ещё один стул."
    let cases: [(String, String, String)] = [
        ("edit one word, English", en, en.replacingOccurrences(of: "7:30", with: "8:00")),
        ("edit one word, Russian", ru, ru.replacingOccurrences(of: "19:30", with: "20:00")),
        ("edit two places, Russian", ru, ru.replacingOccurrences(of: "ещё встречаемся", with: "точно видимся").replacingOccurrences(of: "один стул", with: "два стула")),
        ("translate English to Russian", en, ru), ("transcript grows, Russian", String(ru.prefix(120)), ru),
        ("emoji", "ok 👍🏽 see you 🇷🇺 at five 😀 then", "ok 👍 see you 🇷🇺 at six 😀 then"),
        ("Chinese", "你好，我们今天晚上七点半见面吧，我已经订好了位子。", "你好，我们明天晚上八点见面吧，我已经订好了位子。"),
        ("status", "last seen recently", "online"), ("counter", "2 selected", "3 selected"), ("timer", "1:07 / 3:42", "1:08 / 3:42"),
    ]
    var sink = 0
    func measure(_ f: () -> Int) -> Int {
        for _ in 0..<20 { sink += f() }
        return (0..<5).map { _ in
            let t = cost()
            for _ in 0..<200 { sink += f() }
            return (cost() - t) / 200
        }.min()!
    }
    #if canImport(Darwin)
    print("instructions per call: old, new")
    #else
    print("CPU nanoseconds per call: old, new")
    #endif
    for (name, a, b) in cases {
        let x = NSMutableString(string: a), y = NSMutableString(string: b)
        let o = measure { OldDiff.pairs(x, y).count }, n = measure { TextMorphDiff.pairs(x, y).count }
        let lo = measure { OldLetters.letters(of: a).count }, ln = measure { NewLetters.letters(of: a).count }
        print("\(name): pairs \(o) \(n) (-\(100 - n * 100 / o) %), letters \(lo) \(ln) (-\(100 - ln * 100 / lo) %)")
    }
    if sink == 0 { exit(1) }
}

let arguments = CommandLine.arguments
if arguments.count > 1, arguments[1] == "bench" {
    scan()
    bench()
} else {
    fuzz(seed: arguments.count > 1 ? UInt64(arguments[1])! : 1, seconds: arguments.count > 2 ? Double(arguments[2])! : 30)
}
