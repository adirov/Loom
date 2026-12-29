import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ColorLumaTests: XCTestCase {
    private func eval(_ expression: String, functions: String = "") throws -> Value {
        let doc = try LoomCompiler.compile("\(functions)\nstate out = nil\non run { out = \(expression) }\nText(\"\")")
        let runtime = LoomTestPage(document: doc, environment: nil)
        _ = runtime.handle("run")
        return runtime.value(of: "out") ?? .null
    }

    private func luma(_ expression: String) throws -> Double {
        try eval("luma(\(expression))").asDouble ?? .nan
    }

    func testLumaWeighsLiteralColoursAndListsWithRec709() throws {
        XCTAssertEqual(try luma("\"#ffffff\""), 1, accuracy: 1e-12)
        XCTAssertEqual(try luma("\"#000000\""), 0, accuracy: 1e-12)
        XCTAssertEqual(try luma("\"#ff0000\""), 0.2126, accuracy: 1e-12)
        XCTAssertEqual(try luma("\"#00ff00ff\""), 0.7152, accuracy: 1e-12)
        XCTAssertEqual(try luma("\"#00f\""), 0.0722, accuracy: 1e-12)
        XCTAssertEqual(try luma("\"#3390ec\""), (0.2126 * 0x33 + 0.7152 * 0x90 + 0.0722 * 0xec) / 255, accuracy: 1e-12)
        XCTAssertEqual(try luma("\"#ffffff00\""), 1, accuracy: 1e-12)
        XCTAssertEqual(try luma("[0.5, 0.5, 0.5]"), 0.5, accuracy: 1e-12)
        XCTAssertEqual(try luma("[2, -1, 0]"), 0.2126, accuracy: 1e-12)
        XCTAssertEqual(try luma(".clear"), 0, accuracy: 1e-12)
    }

    func testLumaPicksInkForAFill() throws {
        XCTAssertEqual(try eval("luma(\"#f5f5f5\") > 0.8 ? \"black\" : \"white\""), .string("black"))
        XCTAssertEqual(try eval("luma(\"#3390ec\") > 0.8 ? \"black\" : \"white\""), .string("white"))
    }

    func testLumaIsNilForTokensAndNonColours() throws {
        for invalid in ["luma(.accent)", "luma(\"accent\")", "luma(\"#zzzzzz\")", "luma(1)", "luma(nil)", "luma([1, 2])", "luma(\"accent|#ffffff\")"] {
            XCTAssertEqual(try eval(invalid), .null, invalid)
        }
    }

    func testLumaArityAndShadowing() throws {
        XCTAssertThrowsError(try LoomCompiler.compile("Text(str(luma()))"))
        XCTAssertThrowsError(try LoomCompiler.compile("Text(str(luma(\"#fff\", 1)))"))
        XCTAssertNoThrow(try LoomCompiler.compile("func luma(a, b) = a * b\nText(str(luma(3, 4)))"))
        XCTAssertEqual(try eval("luma(3, 4) + 1", functions: "func luma(a, b) = a * b"), .int(13))
        XCTAssertEqual(try eval("pick()[1]", functions: "func pick() {\n    let luma = [1, 2]\n    return luma\n}"), .int(2))
    }
}
