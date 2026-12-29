import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class StringIndexTests: XCTestCase {
    private func values(_ expression: String, trust: LoomTrust = .app) throws -> Value? {
        let document = try LoomCompiler.compile("state out = []\non go() { out = \(expression) }\nText(\"x\")", trust: trust)
        let runtime = LoomTestPage(document: try Document(data: document.encoded()), trust: trust)
        XCTAssertTrue(runtime.handle("go"))
        return runtime.value(of: "out")
    }

    func testIndexOfCountsCharactersAndFindsListItems() throws {
        for trust in [LoomTrust.app, .user, .untrusted] {
            XCTAssertEqual(try values("""
            [indexOf("hello world", "o"), indexOf("hello world", "o", 5), indexOf("hello", "z"), indexOf("hello", ""), indexOf("hello", "", 9),
             indexOf("😀abc", "b"), indexOf(["a", "b", "c"], "c"), indexOf(["a"], "z"), indexOf("aaab", "aab"), "Sakura Foxes".indexOf("Fox"),
             indexOf("abcabc", "abc", 1), indexOf(nil, "a"), indexOf([1, 2, 1], 1, 1)]
            """, trust: trust), .list([
                .int(4), .int(7), .int(-1), .int(0), .int(-1),
                .int(2), .int(2), .int(-1), .int(1), .int(7),
                .int(3), .null, .int(2),
            ]), "\(trust)")
        }
    }

    func testIndexOfMatchesSubstringUnits() throws {
        XCTAssertEqual(try values("""
        [substring("Sakura 😀 Foxes", indexOf("Sakura 😀 Foxes", "Fox"), indexOf("Sakura 😀 Foxes", "Fox") + count("Fox"))]
        """), .list([.string("Fox")]))
    }

    func testIndexOfStreamsWholeCharactersFromTheRequestedOffset() throws {
        XCTAssertEqual(try values("""
        [indexOf("👩🏽‍💻e\u{301}é", "é", 1), indexOf("👩🏽‍💻e\u{301}é", "e\u{301}", 2),
         indexOf("👩🏽‍💻", "💻"), indexOf("a👩🏽‍💻b", "", 3), indexOf("a👩🏽‍💻b", "", 4),
         indexOf("a👩🏽‍💻b", "b", 3), indexOf("abababa", "ababa", 1),
         indexOf("a\r\nb", "b"), indexOf("a\r\nb", "\n"), indexOf("K", "K")]
        """), [.int(1), .int(2), .int(-1), .int(3), .int(-1), .int(-1), .int(2), .int(2), .int(-1), .int(0)])
    }

    func testSearchUsesWholeCharactersAndPreservesCanonicalMatches() {
        let cases = [
            ("e\u{301}e", "e", 1), ("\u{600}a a", "a", 2), ("и\u{306}й", "й", 0),
            ("👩🏽‍💻 привет", "при", 2), ("👍🏽e\u{301}", "e", -1), ("警報\r\nok", "ok", 3),
            ("xKK", "K", 1), ("🇯🇵\u{37E};", ";", 1), ("東京", "station", -1)
        ]
        for (text, query, expected) in cases {
            XCTAssertEqual(VM.call(.indexOf, [.string(text), .string(query), .int(0)], nil).asInt, expected, "\(text) / \(query)")
            XCTAssertEqual(VM.call(.contains, [.string(text), .string(query)], nil), .bool(expected >= 0), "\(text) / \(query)")
        }
    }

    func testSearchHighlightOffsetsAfterMultibytePrefixes() {
        for prefix in ["", "👩🏽‍💻", "東京\r\n", "a\u{301}🇯🇵", String(repeating: "я", count: 256)] {
            let text = prefix + "station привет"
            XCTAssertEqual(VM.call(.indexOf, [.string(text), .string("station"), .int(0)], nil).asInt, prefix.count)
            XCTAssertEqual(VM.call(.indexOf, [.string(text), .string("привет"), .int(0)], nil).asInt, prefix.count + 8)
            XCTAssertEqual(VM.call(.indexOf, [.string(text), .string("stations"), .int(0)], nil).asInt, -1)
        }
    }

    func testSearchAfterManyOverlappingPrefixes() {
        let text = "🎉" + String(repeating: "a", count: 2048) + "b"
        let query = String(repeating: "a", count: 128) + "b"
        XCTAssertEqual(VM.call(.indexOf, [.string(text), .string(query), .int(0)], nil).asInt, 1921)
        XCTAssertEqual(VM.call(.indexOf, [.string(text), .string(query), .int(1922)], nil).asInt, -1)
        XCTAssertEqual(VM.call(.contains, [.string(text), .string(query)], nil), .bool(true))
        XCTAssertEqual(VM.call(.contains, [.string(text), .string(query + "c")], nil), .bool(false))
    }

    func testContainsOfAnEmptyStringIsTrue() throws {
        XCTAssertEqual(try values("[contains(\"abc\", \"\"), contains(\"\", \"\"), contains(\"abc\", \"bc\"), contains(\"abc\", \"x\"), contains([1], 2)]"),
                       .list([.bool(true), .bool(true), .bool(true), .bool(false), .bool(false)]))
    }

    func testIndexOfArityIsChecked() {
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"\\(indexOf(\"a\"))\")")) { error in
            XCTAssertEqual((error as? CompileError)?.message, "indexOf takes a text or a list, the part to find and an optional start index")
        }
    }
}
