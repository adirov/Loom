import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class StringBuiltinTests: XCTestCase {
    static let corpus: [String] = [
        "", "a", "A", "z", "Z", "@", "[", "`", "{", "abc", "ABC", "Hello, World", "hello world", "Anna Ivanova 12", "anna", "chen", "chen 1", "CHEN 12",
        "Bring the slides", "bring", "the s", "  padded  ", " ", "\t", "\t\n x \r\n", "\r\n", "\r", "\n", "a\r\nb", "\r\nb", "a\r", "line\rbreak", "\u{0}", "x\u{0}y",
        "\u{7F}", "\u{1C}x\u{1F}", "\u{B}\u{C}", "ÀÉÎ", "àéî", "straße", "STRASSE", "ß", "İstanbul", "ISTANBUL", "istanbul", "ıi", "Iı", "i\u{307}", "e\u{301}", "é", "É",
        "E\u{301}", "café", "cafe\u{301}", "cafe", "e", "\u{301}", "a\u{301}\u{316}", "a\u{316}\u{301}", "Кот", "кот", "КОТ", "ПРИВЕТ мир", "привет",
        "مرحبا بالعالم", "بالعالم", "שלום עולם", "עולם", "abc שלום", "👨‍👩‍👧‍👦 family", "👨", "👩‍👧", "🇺🇦", "🇺", "a👍🏽b", "👍", "\u{212A}elvin", "\u{212A}",
        "K", "k", ";", "\u{37E}", "x;y", "x\u{37E}y", "\u{1FEF}", "ΟΔΟΣ", "οδος", "Σ", "ǅ", "ǆ", "ﬁ", "FI", "x\u{85}", "\u{85}x\u{85}", "\u{A0}nbsp\u{A0}",
        "\u{2028}", "\u{3000}wide\u{3000}", "\u{200B}zw\u{200B}", "\u{FEFF}bom", "한국어", "\u{1100}\u{1161}\u{11A8}", "日本語テキスト", "Ǆ", "ŉ", "ΐ",
    ]

    func bytes(_ value: Value) -> [UInt8]? {
        if case let .string(text) = value { return Array(text.utf8) }
        return nil
    }

    func assertSame(_ got: Value, _ expected: Value, _ message: @autoclosure () -> String, line: UInt = #line) {
        if let a = bytes(got), let b = bytes(expected) {
            XCTAssertEqual(a, b, message(), line: line)
        } else {
            XCTAssertEqual(got, expected, message(), line: line)
        }
    }

    func call(_ fn: Builtin, _ args: Value...) -> Value {
        VM.call(fn, args, nil)
    }

    static func randomTexts() -> [String] {
        let alphabet: [String] = ["a", "b", "A", "B", " ", "\r", "\n", "\t", "é", "e\u{301}", "\u{301}", "ab", "Ab", "\u{212A}", "k", "😀", "ש"]
        var seed: UInt64 = 0x9E37_79B9_7F4A_7C15
        var out: [String] = []
        for _ in 0..<400 {
            seed = seed &* 6364136223846793005 &+ 1442695040888963407
            let length = Int(seed >> 59)
            var text = ""
            for _ in 0..<length {
                seed = seed &* 6364136223846793005 &+ 1442695040888963407
                text += alphabet[Int(seed >> 33) % (seed >> 62 == 0 ? alphabet.count : 7)]
            }
            out.append(text)
        }
        return out
    }

    func testLowerAndUpperMatchTheStandardLibraryByteForByte() {
        for text in Self.corpus + Self.randomTexts() {
            assertSame(call(.lower, .string(text)), VM.string(text.lowercased()), "lower \(text.debugDescription)")
            assertSame(call(.upper, .string(text)), VM.string(text.uppercased()), "upper \(text.debugDescription)")
        }
        for value: Value in [.int(42), .double(-1.5), .bool(true), .null, .list([.string("A")]), .record(["K": .string("V")])] {
            assertSame(call(.lower, value), VM.string(value.text.lowercased()), "lower \(value)")
            assertSame(call(.upper, value), VM.string(value.text.uppercased()), "upper \(value)")
        }
        XCTAssertEqual(call(.lower, .string("İ")), .string("i\u{307}"))
        XCTAssertEqual(Array(call(.lower, .string("İ")).text.utf8), [0x69, 0xCC, 0x87])
        XCTAssertEqual(call(.upper, .string("ı")), .string("I"))
        XCTAssertEqual(call(.upper, .string("ß")), .string("SS"))
        XCTAssertEqual(Array(call(.lower, .string("\u{212A}")).text.utf8), [0x6B])
    }

    static func holds(_ text: String, _ part: String) -> Bool {
        let text = Array(text), part = Array(part)
        guard part.count <= text.count else { return false }
        return (0 ... text.count - part.count).contains { start in part.indices.allSatisfy { text[start + $0] == part[$0] } }
    }

    func testContainsAndIndexOfAgreeOnWholeCharacters() {
        for (text, part, index) in [
            ("👨\u{200D}👩\u{200D}👧", "👩", -1), ("👨\u{200D}👩\u{200D}👧 👩", "👩", 2), ("👩\u{200D}💻 dev", "💻", -1), ("👩\u{200D}💻 dev", "👩\u{200D}💻", 0),
            ("🏳\u{FE0F}\u{200D}🌈", "🌈", -1), ("🇩🇪🇫🇷", "🇪🇫", -1), ("🇩🇪🇫🇷", "🇫🇷", 1), ("कि", "क", -1), ("कि क", "क", 2), ("cafe\u{301}", "\u{301}", -1),
            ("a\r\nb", "\n", -1), ("a\r\nb", "\r", -1), ("a\r\nb", "\r\n", 1), ("a\r\nb\nc", "\n", 3), ("x\u{200D}yx", "x", 2),
        ] {
            XCTAssertEqual(call(.indexOf, .string(text), .string(part)), .int(index), "\(text.debugDescription) \(part.debugDescription)")
            XCTAssertEqual(call(.contains, .string(text), .string(part)), .bool(index >= 0), "\(text.debugDescription) \(part.debugDescription)")
        }
    }

    func testContainsFindsWholeCharacters() {
        let texts = Self.corpus + Self.randomTexts()
        let parts = Self.corpus + Array(Self.randomTexts().prefix(120))
        for text in texts {
            for part in parts {
                let expected = Value.bool(Self.holds(text, part))
                XCTAssertEqual(call(.contains, .string(text), .string(part)), expected, "\(text.debugDescription) contains \(part.debugDescription)")
            }
        }
        XCTAssertEqual(call(.contains, .string("cafe\u{301}"), .string("cafe")), .bool(false))
        XCTAssertEqual(call(.contains, .string("café"), .string("cafe\u{301}")), .bool(true))
        XCTAssertEqual(call(.contains, .string("Kelvin"), .string("\u{212A}")), .bool(true))
        XCTAssertEqual(call(.contains, .string("a\r\nb"), .string("\n")), .bool(false))
        XCTAssertEqual(call(.contains, .int(12345), .string("234")), .bool(false))
        XCTAssertEqual(call(.contains, .string("12345"), .int(234)), .bool(true))
        XCTAssertEqual(call(.contains, .string("abc"), .null), .bool(true))
    }

    func testPlainByteSearchFindsEveryOffset() {
        let text = "abcabcabd xyz"
        for start in 0...text.utf8.count {
            for end in start...text.utf8.count {
                let part = String(decoding: Array(text.utf8)[start..<end], as: UTF8.self)
                XCTAssertEqual(VM.call(.contains, [.string(text), .string(part)], nil), .bool(true), part)
            }
        }
        for part in ["abd ", "abcabcabd xyz!", "zz", "abca bc", "xyz ", "d xy z", "ABC"] {
            XCTAssertEqual(VM.call(.contains, [.string(text), .string(part)], nil), .bool(text.contains(part)), part)
        }
        XCTAssertEqual(VM.call(.contains, [.string(""), .string("")], nil), .bool(true))
        XCTAssertEqual(VM.call(.contains, [.string(""), .string("a")], nil), .bool(false))
    }

    func testPlainByteSearchMatchesHitsAndMisses() {
        let cases: [(String, String, Bool)] = [
            (String(repeating: "a", count: 2_000), String(repeating: "a", count: 1_000) + "b", false),
            (String(repeating: "a", count: 2_000) + "b", String(repeating: "a", count: 1_000) + "b", true),
            (String(repeating: "ab", count: 1_000) + "ac", String(repeating: "ab", count: 400) + "ac", true),
            (String(repeating: "ab", count: 1_000) + "ad", String(repeating: "ab", count: 400) + "ac", false),
            (String(repeating: "a", count: 1_200), String(repeating: "a", count: 1_200), true),
            (String(repeating: "a", count: 1_200), String(repeating: "a", count: 1_201), false),
            (String(repeating: "aab", count: 600), String(repeating: "aab", count: 200) + "x", false),
            (String(repeating: "a", count: 500) + "b" + String(repeating: "a", count: 500), String(repeating: "a", count: 400) + "b" + String(repeating: "a", count: 400), true),
        ]
        for (text, part, expected) in cases {
            XCTAssertEqual(VM.call(.contains, [.string(text), .string(part)], nil), .bool(expected))
        }
        var state: UInt64 = 0x5EED_CAFE_BABE_0003
        func next(_ bound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(bound))
        }
        let alphabet = ["a", "b"]
        for _ in 0..<200 {
            let text = (0..<(50 + next(300))).map { _ in alphabet[next(2)] }.joined()
            let part = (0..<(10 + next(60))).map { _ in alphabet[next(2)] }.joined()
            let expected = text.contains(part)
            XCTAssertEqual(VM.call(.contains, [.string(text), .string(part)], nil), .bool(expected))
        }
    }

    func testIdenticalComparesUTF8() {
        for a in Self.corpus {
            for b in Self.corpus {
                XCTAssertEqual(LoomText.identical(a, b), Array(a.utf8) == Array(b.utf8), "\(a.debugDescription) \(b.debugDescription)")
            }
        }
    }

    func testTrimMatchesCharacterWhitespace() {
        func expectedTrim(_ text: String) -> String {
            var slice = text[...]
            while slice.first?.isWhitespace == true { slice = slice.dropFirst() }
            while slice.last?.isWhitespace == true { slice = slice.dropLast() }
            return String(slice)
        }
        var texts = Self.corpus + Self.randomTexts()
        for byte in 0..<128 {
            let c = String(UnicodeScalar(UInt8(byte)))
            let around: [String] = [c, "\(c)x\(c)", "x\(c)y", "\(c)\(c)ab\(c)", " \(c)", "\(c) x"]
            texts += around
        }
        for scalar in [0x85, 0xA0, 0x1680, 0x2000, 0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000, 0x200B, 0xFEFF, 0x180E] {
            let c = String(UnicodeScalar(scalar)!)
            let around: [String] = ["\(c)x\(c)", "x\(c)", c]
            texts += around
        }
        for text in texts {
            assertSame(call(.trim, .string(text)), VM.string(expectedTrim(text)), "trim \(text.debugDescription)")
        }
        assertSame(call(.trim, .string("\u{200B}x\u{200B}")), .string("\u{200B}x\u{200B}"), "zero-width space")
        assertSame(call(.trim, .string(" \u{301}x \u{301}")), .string("x"), "whitespace clusters")
        assertSame(call(.trim, .int(7)), .string("7"), "int")
    }

    func testTrimCutsNonASCIIClustersAtTheEdges() {
        for (text, expected) in [
            ("  \nКот\t ", "Кот"), (" Кот", "Кот"), ("Кот ", "Кот"), ("Кот", "Кот"),
            ("\u{A0}Кот\u{3000}", "Кот"), ("😀 ", "😀"), (" 😀", "😀"), (" 👩\u{200D}💻 ", "👩\u{200D}💻"),
            (" \u{1F3FB}", ""), ("\u{1F3FB} ", "\u{1F3FB}"), (" \u{301}", ""), (" \u{301} ", ""),
            (" \u{0903}x", "x"), ("x \u{0903}", "x"), ("\u{0600} ", "\u{0600} "), ("a\u{301} \u{301}b", "a\u{301} \u{301}b"),
        ] {
            assertSame(call(.trim, .string(text)), VM.string(expected), "trim \(text.debugDescription)")
        }
    }

    func testLowercaseScanContinuesPastUnchangedScripts() {
        let prefix = "meeting привет عندما 日本語 テスト 👍🏽"
        for code in 0x80...0xFF {
            let text = prefix + String(Unicode.Scalar(UInt8(code)))
            let lowered = text.lowercased()
            assertSame(call(.lower, .string(text)), VM.string(lowered), text)
        }
        for suffix in ["A", "Я", "Ё", "İ", "Σ", "É", "ẞ"] {
            let text = prefix + suffix
            assertSame(call(.lower, .string(text)), VM.string(text.lowercased()), text)
        }
    }

    func testLowercaseMatchesTheStandardLibraryOnCorpus() {
        for text in Self.corpus {
            assertSame(call(.lower, .string(text)), .string(text.lowercased()), text)
        }
    }

    func testContainsSurvivesAPartThatEndsInNUL() throws {
        for letter in ["й", "é", "日", "👍", "ß", "a"] {
            for tail in ["\0", "\0\0", "\0a"] {
                XCTAssertEqual(VM.call(.contains, [.string(letter), .string(letter + tail)], nil), .bool(false), letter)
                XCTAssertEqual(VM.call(.contains, [.string("5 " + letter), .string(letter + tail)], nil), .bool(false), letter)
                XCTAssertEqual(VM.call(.contains, [.string("5 " + letter + tail + "!"), .string(letter + tail)], nil), .bool(true), letter)
            }
        }
        XCTAssertEqual(VM.call(.contains, [.string("a\0й"), .string("\0")], nil), .bool(true))
        let source = "state result = nil\non go() { result = contains(\"й\", jsonParse(\"\\\"й\\\\u0000\\\"\")) }\nText(\"\")"
        let runtime = LoomRustSession(document: try LoomCompiler.compile(source, trust: .untrusted), trust: .untrusted)
        _ = runtime.handle("go")
        XCTAssertEqual(runtime.value(of: "result"), .bool(false))
    }

    func testDetectedTextLinksSingleCharTailAndDisabledFlags() {
        XCTAssertEqual(detectedTextLinks(in: "@a", mentions: true).map(\.text), ["@a"])
        XCTAssertEqual(detectedTextLinks(in: "hi @a", mentions: true).map(\.text), ["@a"])
        XCTAssertEqual(detectedTextLinks(in: "#a", hashtags: true).map(\.text), ["#a"])
        XCTAssertEqual(detectedTextLinks(in: "@alice #tag", mentions: false, hashtags: true).map(\.text), ["#tag"])
        XCTAssertEqual(detectedTextLinks(in: "@alice #tag", mentions: true, hashtags: false).map(\.text), ["@alice"])
        XCTAssertEqual(detectedTextLinks(in: "#tag /cmd", mentions: true, hashtags: false, commands: true).map(\.text), ["/cmd"])
    }

    func testEmailValidationMatchesTheWholeAddress() {
        for valid in ["mail@example.com", "First.Last+tag@sub.example-domain.com", "A-Z0-9._%+-@example.io"] {
            XCTAssertTrue(LoomText.isValidEmail(valid), valid)
        }
        for invalid in ["", "example.com", "mail@", "@example.com", "x mail@example.com", "mail@example.com x", "mail@example.com,", "mail@example.com\n"] {
            XCTAssertFalse(LoomText.isValidEmail(invalid), invalid)
        }
    }
}
