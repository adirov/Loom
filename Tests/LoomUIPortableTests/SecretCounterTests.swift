import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class SecretCounterTests: XCTestCase {
    private func counter(_ source: String, _ check: (LoomTestPage, Element, TextSystem) throws -> Void) throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app)
        try withExtendedLifetime(runtime) { try check(runtime, XCTUnwrap(runtime.root), TextSystem(theme: .light)) }
    }

    private func shown(_ e: Element, _ system: TextSystem) -> String { system.counterBox(e).segments.map(\.text).joined() }

    func testACounterShowsTheTextOfTheHost() throws {
        try counter(#"Text("own").secretText("code", format: "No. %@").counter()"#) { _, e, system in
            XCTAssertEqual(shown(e, system), "")
            XCTAssertTrue(system.setSecretText("1234", for: "code"))
            let first = system.counterBox(e)
            XCTAssertEqual(shown(e, system), "No. 1234")
            XCTAssertGreaterThan(system.measureText(e, maxWidth: 400).width, 0)
            XCTAssertTrue(system.setSecretText("1734", for: "code"))
            XCTAssertEqual(shown(e, system), "No. 1734")
            XCTAssertFalse(system.counterBox(e) === first)
            XCTAssertTrue(system.setSecretText(nil, for: "code"))
            XCTAssertEqual(shown(e, system), "")
        }
    }

    func testOnlyTheDigitsOfASecretAreMarkedAsSecret() throws {
        try counter(#"Text("1234").secretText("code").counter()"#) { _, e, system in
            XCTAssertTrue(system.setSecretText("1234", for: "code"))
            XCTAssertTrue(system.counterBox(e).boxes.allSatisfy(\.key.secret))
        }
        try counter(#"Text("1234").counter()"#) { _, e, system in
            XCTAssertEqual(shown(e, system), "1234")
            XCTAssertFalse(system.counterBox(e).boxes.contains(where: \.key.secret))
        }
    }

    func testTheDigitsOfASecretStayOutOfTheSharedCache() throws {
        for slot in ["code", ""] {
            try counter("Text(\"1234\").secretText(\"\(slot)\").counter()") { _, e, system in
                XCTAssertTrue(system.setSecretText("1234", for: "code"))
                let digits = system.counterBox(e).boxes.map(\.key)
                var whole = try XCTUnwrap(digits.first)
                whole.text = "1234"
                for key in digits + [whole] { XCTAssertEqual(system.isCached(key, width: .infinity), slot.isEmpty, key.text) }
            }
        }
    }

    func testACounterThatTurnsIntoASecretAndBackDoesNotReuseItsDigits() throws {
        for secret in ["1234", "1734"] {
            try counter("state slot = \"\"\nText(\"1234\").secretText(slot).counter()") { runtime, e, system in
                XCTAssertTrue(system.setSecretText(secret, for: "code"))
                for slot in ["", "code", ""] {
                    runtime.set("slot", .string(slot))
                    runtime.flush()
                    XCTAssertEqual(shown(e, system), slot.isEmpty ? "1234" : secret)
                    XCTAssertTrue(system.counterBox(e).boxes.allSatisfy { $0.key.secret != slot.isEmpty }, slot)
                }
            }
        }
    }
}
