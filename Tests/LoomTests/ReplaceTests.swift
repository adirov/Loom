import XCTest
import LoomCompiler
@testable import LoomCore

final class ReplaceTests: XCTestCase {
    private var source: String {
        #"""
        state output = ""
        on run(body, delimiter, replacement) { output = replace(body, delimiter, replacement) }
        Text("x")
        """#
    }

    private func replace(_ input: Value, _ delimiter: Value, _ replacement: Value) throws -> Value? {
        let runtime = LoomRustSession(document: try LoomCompiler.compile(source), trust: .app)
        XCTAssertTrue(runtime.handle("run", [input, delimiter, replacement]))
        return runtime.value(of: "output")
    }

    func testASCIIReplacementPreservesCaseAndLineEndings() throws {
        let text = String(repeating: "rain,Rain,RAIN\r\n", count: 16) + "rain,Rain\n"
        let expected = String(repeating: "xain,Rain,RAIN\r\n", count: 16) + "xain,Rain\n"
        XCTAssertEqual(try replace(.string(text), "r", "x"), .string(expected))
        let removed = String(repeating: "rainRainRAIN\r\n", count: 16) + "rainRain\n"
        XCTAssertEqual(try replace(.string(text), ",", ""), .string(removed))
        let expanded = String(repeating: "rain🌧️Rain🌧️RAIN\r\n", count: 16) + "rain🌧️Rain\n"
        XCTAssertEqual(try replace(.string(text), ",", "🌧️"), .string(expanded))
    }

    func testUnicodeInputAndMultipleByteNeedlesStayLiteral() throws {
        let prefix = String(repeating: "data,", count: 33)
        let text = prefix + "cafe\u{301},Café,é\r\n"
        let expected = prefix + "cafe\u{301},CafX,X\r\n"
        let unicodeResult = try replace(.string(text), "é", "X")?.asString
        XCTAssertEqual(unicodeResult.map { Data($0.utf8) }, Data(expected.utf8))
        let base = String(repeating: "data\t", count: 33) + "cafe\u{301}\tCafé\té\r\n"
        let commaResult = try replace(.string(text), ",", "\t")?.asString
        XCTAssertEqual(commaResult.map { Data($0.utf8) }, Data(base.utf8))
        XCTAssertEqual(try replace(.string(text), "", "ignored"), .string(text))
        XCTAssertEqual(try replace(.string(text), "does not occur", "ignored"), .string(text))
        XCTAssertEqual(try replace(.string(text), .int(1), "ignored"), .null)
    }

    private func call(_ name: String, _ arguments: [Value]) throws -> [String]? {
        let names = ["a", "b", "c"].prefix(arguments.count).joined(separator: ", ")
        let runtime = LoomRustSession(document: try LoomCompiler.compile("state output = nil\non run(\(names)) { output = \(name)(\(names)) }\nText(\"x\")"), trust: .app)
        XCTAssertTrue(runtime.handle("run", arguments))
        guard let output = runtime.value(of: "output") else { return nil }
        return output.asList.map { $0.compactMap(\.asString) } ?? output.asString.map { [$0] }
    }

    func testRussianTextIsReplacedSplitAndRaised() throws {
        let text = Value.string("Привет, мир! Мир и чат, привет.\u{0A}Ёлка\u{0D}\u{0A}ещё")
        XCTAssertEqual(try call("replace", [text, "мир", "дом"]), ["Привет, дом! Мир и чат, привет.\u{0A}Ёлка\u{0D}\u{0A}ещё"])
        XCTAssertEqual(try call("replace", [text, " ", "_"]), ["Привет,_мир!_Мир_и_чат,_привет.\u{0A}Ёлка\u{0D}\u{0A}ещё"])
        XCTAssertEqual(try call("split", [text, ", "]), ["Привет", "мир! Мир и чат", "привет.\u{0A}Ёлка\u{0D}\u{0A}ещё"])
        XCTAssertEqual(try call("splitWhitespace", [text]), ["Привет,", "мир!", "Мир", "и", "чат,", "привет.", "Ёлка", "ещё"])
        XCTAssertEqual(try call("upper", [text]), ["ПРИВЕТ, МИР! МИР И ЧАТ, ПРИВЕТ.\u{0A}ЁЛКА\u{0D}\u{0A}ЕЩЁ"])
        XCTAssertEqual(try call("upper", ["straße µ ÿ é÷ ђџ ѡ"]), ["STRASSE \u{39C} Ÿ É÷ ЂЏ Ѡ"])
    }

    func testDashesBulletsEmojiAndEmptyLinesAreFoundLiterally() throws {
        func bytes(_ texts: [String]?) -> [Data]? { texts?.map { Data($0.utf8) } }
        let cases: [(String, String)] = [
            ("да — нет — да", "—"), ("да нет", "—"), ("• a • b", "•"), ("а\n\nб\n\n\nв", "\n\n"), ("苹果、香蕉", "、"), ("😀😀 ok 😀", "😀"),
            ("a\r\nb", "\n"), ("a\r\n\nb", "\n\n"), ("👍 👍🏽", "👍"), ("👩\u{200D}👧", "👧"), ("a—\u{301}b—c", "—"), ("a•\u{200D}b•c", "•"),
        ]
        for (text, needle) in cases {
            var parts: [String] = [], start = text.startIndex
            while let match = text.range(of: needle, options: .literal, range: start..<text.endIndex) {
                parts.append(String(text[start..<match.lowerBound]))
                start = match.upperBound
            }
            parts.append(String(text[start...]))
            XCTAssertEqual(bytes(try call("split", [.string(text), .string(needle)])), bytes(parts), "\(text.unicodeScalars) \(needle.unicodeScalars)")
            XCTAssertEqual(bytes(try call("replace", [.string(text), .string(needle), "#"])), bytes([parts.joined(separator: "#")]), "\(text.unicodeScalars) \(needle.unicodeScalars)")
        }
    }

    func testRandomTextGivesTheAnswersOfTheStandardLibrary() throws {
        let pieces = ["a", "B", " ", ",", "\n", "\r\n", "\r", "\t", "\u{85}", "\u{A0}", "\u{2003}", "\u{3000}", "—", "•", "、", "😀", "\n\n", "п", "р", "Я", "и\u{306}", "й", "ё", "џ", "ѡ", "\u{483}", "é", "e\u{301}", "\u{301}",
                      "ß", "µ", "ÿ", "\u{600}", "ش", "\u{70F}", "각", "\u{1100}", "\u{1161}", "日", "か\u{3099}", "👍", "\u{1F3FD}", "👨\u{200D}👩\u{200D}👧", "❤\u{FE0F}", "\u{200D}", "🇺🇿", "🇺", "ⓐ", "1\u{FE0F}\u{20E3}", "ა", "𐐨"]
        var state: UInt64 = 7
        func next(_ bound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(bound))
        }
        func text(_ count: Int) -> String { (0..<count).map { _ in pieces[next(pieces.count)] }.joined() }
        for _ in 0..<400 {
            let body = text(next(30)), replacement = text(next(3))
            let scalars = Array(body.unicodeScalars), from = next(scalars.count + 1)
            let taken = String(String.UnicodeScalarView(scalars[from..<min(scalars.count, from + 1 + next(3))]))
            let needle = taken.isEmpty ? "п" : taken
            var replaced = "", parts: [String] = [], start = body.startIndex
            while let match = body.range(of: needle, options: .literal, range: start..<body.endIndex) {
                parts.append(String(body[start..<match.lowerBound]))
                replaced += parts[parts.count - 1] + replacement
                start = match.upperBound
            }
            parts.append(String(body[start...]))
            func bytes(_ texts: [String]?) -> [Data]? { texts?.map { Data($0.utf8) } }
            XCTAssertEqual(bytes(try call("replace", [.string(body), .string(needle), .string(replacement)])), bytes([replaced + parts[parts.count - 1]]), "\(scalars) \(needle.unicodeScalars)")
            if needle.utf8.count > 1, needle != "\r\n" {
                XCTAssertEqual(bytes(try call("split", [.string(body), .string(needle)])), bytes(parts), "\(scalars) \(needle.unicodeScalars)")
            }
            XCTAssertEqual(bytes(try call("upper", [.string(body)])), bytes([body.uppercased()]), "\(scalars)")
            XCTAssertEqual(bytes(try call("splitWhitespace", [.string(body)])), bytes(body.split(whereSeparator: \.isWhitespace).map { String($0) }), "\(scalars)")
        }
    }

    func testOutputByteLimitIsExactForExpansionAndDeletion() throws {
        let prefix = String(repeating: "a", count: 128)
        let text = prefix + ","
        let replacement = String(repeating: "b", count: VM.stringLimit - prefix.utf8.count)
        XCTAssertEqual(try replace(.string(text), ",", .string(replacement)), .string(prefix + replacement))
        XCTAssertEqual(try replace(.string(text), ",", .string(replacement + "b")), .null)
        let nearLimit = String(repeating: "a", count: VM.stringLimit - 1) + ","
        XCTAssertEqual(try replace(.string(nearLimit), ",", ""), .string(String(nearLimit.dropLast())))
        XCTAssertEqual(try replace(.string(nearLimit + ","), ",", ""), .null)
    }
}
