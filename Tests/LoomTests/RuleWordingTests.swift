import XCTest
import LoomCompiler
@testable import LoomCore

final class RuleWordingTests: XCTestCase {
    private final class Wording: LoomEnvironment {
        func localized(_ key: String) -> String { key == "item_other" ? "%d items" : "View Votes ()" }
        func formatted(_ key: String, _ args: [Value]) -> String? { args.first?.asInt.flatMap { $0 == 87 ? "\(key) \($0)" : nil } }
    }

    func testARuleGetsTheTextThatTheHostWordsFromTheArguments() throws {
        let document = try LoomCompiler.compile("""
        state output = nil
        on one(n) { output = l10n("votes", n ?? 0) }
        on many(n) { output = l10nPlural("item", n) }
        Spacer()
        """)
        let rules = LoomDocumentEvaluator(id: "wording", document: document, environment: { Wording() }, trust: .app)
        XCTAssertEqual(rules.value("one", [.int(87)], slot: "output"), .string("votes 87"))
        XCTAssertEqual(rules.value("many", [.int(87)], slot: "output"), .string("item_other 87"))
        XCTAssertEqual(rules.value("many", [.int(3)], slot: "output"), .string("3 items"))
    }
}
