@testable import LoomCore
import XCTest
@testable import LoomCompiler

final class ConstantLintTests: XCTestCase {
    private func warnings(_ source: String) throws -> [CompileError] {
        var found: [CompileError] = []
        _ = try LoomCompiler.compile("state wide = true\nstate name = \"a\"\n" + source, warnings: { found.append($0) })
        return found
    }

    func testNamesThatNobodyKnowsAreReported() throws {
        let curves = "linear, easeIn, easeOut, easeInOut, default"
        let weights = "ultraLight, thin, light, regular, medium, semibold, bold, heavy, black"
        let cases = [
            (".keyframes(opacity: [0, 1], duration: 1, curve: \"easeInEaseOut\")", 51, ".keyframes doesn't know the curve \"easeInEaseOut\" and runs with \"linear\" (did you mean easeInOut?)"),
            (".keyframes(x: [0, 1], duration: 1, xCurve: .spring)", 45, ".keyframes doesn't know the curve \"spring\" and runs with \"linear\"; it knows \(curves)"),
            (".animation(duration: 0.3, curve: \"ease-in-out\")", 36, ".animation doesn't know the curve \"ease-in-out\" and runs with \"default\" (did you mean easeInOut?)"),
            (".animation(.easeOutt, delay: 1)", 21, ".animation doesn't know the curve \"easeOutt\" and runs with \"default\" (did you mean easeOut?)"),
            (".animation(\"easeInOt\")", 21, ".animation doesn't know the curve \"easeInOt\", so nothing animates (did you mean easeInOut?)"),
            (".colorAnimation(duration: 0.3, curve: wide ? \"snapy\" : \"linear\")", 41, ".colorAnimation doesn't know the curve \"snapy\" and runs with \"default\" (did you mean snappy?)"),
            (".colorAnimation(duration: 0.3, curve: wide ? \"linear\" : \"snapy\")", 41, ".colorAnimation doesn't know the curve \"snapy\" and runs with \"default\" (did you mean snappy?)"),
            (".font(size: 12, weight: .italic)", 26, ".font doesn't know the weight \"italic\" and shows regular text; write Text { Span(text).italic() }"),
            (".font(size: 12, weight: 700)", 26, ".font doesn't know the weight \"700\" and shows regular text (did you mean bold?)"),
            (".fontWeight(\"Bold\")", 22, ".fontWeight doesn't know the weight \"Bold\" and shows regular text (did you mean bold?)"),
            (".font(size: 12, weight: \"extraordinary\")", 26, ".font doesn't know the weight \"extraordinary\" and shows regular text; it knows \(weights)"),
            (".textAlign(\"right\")", 21, ".textAlign doesn't know the alignment \"right\" and aligns to the leading edge (did you mean trailing?)"),
            (".textAlign(.justified)", 21, ".textAlign doesn't know the alignment \"justified\" and aligns to the leading edge; it knows leading, center, trailing, natural"),
        ]
        for (modifier, column, message) in cases {
            let found = try warnings("Text(\"a\")" + modifier)
            XCTAssertEqual(found.map(\.description), ["3:\(column): \(message)"], modifier)
            XCTAssertFalse(found.contains(where: \.strict), modifier)
        }
    }

    func testNamesThatWorkAndChangingOnesAreNotReported() throws {
        for modifier in [
            ".animation(0.3)", ".animation(1, delay: 2)", ".animation(\"0.3\")", ".animation(true)", ".animation(\"none\")", ".animation(wide ? .bouncy : nil)", ".animation(.spring(response: 0.4))",
            ".animation(0.3, curve: \"cubic-bezier(0.1, 0.2, 0.3, 1)\")", ".animation(duration: 0.3, curve: [0.42, 0, 0.58, 1])", ".animation(duration: 0.3, curve: name)",
            ".keyframes(opacity: [0, 1], duration: 1, curve: [0.42, 0, 0.58, 1])", ".keyframes(opacity: [0, 1], opacityCurve: \"easeIn\", duration: 1, curve: \"\\(name)\")", ".keyframes(maskWidth: [1, 2], maskCurve: \"continuous\", duration: 1)",
            ".font(size: 12, weight: wide ? .black : nil)", ".font(size: 12, weight: name)", ".fontWeight(.regular)", ".textAlign(.natural)", ".textAlign(\"end\")", ".textAlign(name)",
        ] {
            XCTAssertEqual(try warnings("Text(\"a\")" + modifier).map(\.message), [], modifier)
        }
        XCTAssertEqual(try warnings("let curve = \"easeInEaseOut\"\nText(\"a\").animation(0.3, curve: curve).onTap { curve = \"linear\" }").map(\.message), [])
        XCTAssertEqual(try warnings("component Label(weight) { Text(\"a\").fontWeight(weight) }\nLabel(weight: \"italic\")").map(\.message), [])
    }

    func testTheRuleAgreesWithWhatRuns() throws {
        func style(_ modifier: String) throws -> Style {
            LoomTestPage(document: try LoomCompiler.compile("Text(\"a\")" + modifier), environment: DefaultEnvironment(strings: [:]), trust: .app).root.style.snapshot
        }
        let unknown = "nobody knows this"
        let words = ["linear", "easeIn", "easeOut", "easeInOut", "default", "spring", "smooth", "bouncy", "snappy", "interactive", "easeInEaseOut", "ease-in-out", "Linear", "cubic-bezier(0.1, 0.2, 0.3, 1)", "cubic-bezier(1)", "circular", "ease"]
        for word in words {
            let timed = try style(".animation(duration: 0.3, curve: \"\(word)\")").animationCurve
            let fallback = try style(".animation(duration: 0.3, curve: \"\(unknown)\")").animationCurve
            XCTAssertEqual(try warnings("Text(\"a\").animation(duration: 0.3, curve: \"\(word)\")").isEmpty, timed != fallback || word == "default", word)
            XCTAssertEqual(try warnings("Text(\"a\").animation(\"\(word)\")").isEmpty, try style(".animation(\"\(word)\")").animationCurve != nil, word)
            let moving = try style(".keyframes(x: [0, 1], duration: 1, curve: \"\(word)\")").keyframes
            let steady = try style(".keyframes(x: [0, 1], duration: 1, curve: \"\(unknown)\")").keyframes
            XCTAssertEqual(try warnings("Text(\"a\").keyframes(x: [0, 1], duration: 1, curve: \"\(word)\")").isEmpty, moving != steady || word == "linear", word)
        }
        for word in ["leading", "top", "start", "center", "middle", "trailing", "bottom", "end", "stretch", "fill", "left", "right", "centre", "justified"] {
            let aligned = try style(".textAlign(\"\(word)\")").textAlign
            XCTAssertEqual(try warnings("Text(\"a\").textAlign(\"\(word)\")").isEmpty, aligned != .start || ["leading", "top", "start"].contains(word), word)
        }
    }
}
