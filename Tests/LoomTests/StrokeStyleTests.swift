import LoomCompiler
@testable import LoomCore
import XCTest

final class StrokeStyleTests: XCTestCase {
    private func change(_ modifiers: String) throws -> LoomStrokeOverride? {
        LoomStrokeOverride(try LoomTestPage(document: LoomCompiler.compile("Svg(\"\"\"<svg viewBox=\"0 0 4 4\"></svg>\"\"\")\(modifiers)")).root.style)
    }

    func testDashesComeFromAListOrARecord() {
        XCTAssertNil(LoomStrokeDash(.null))
        XCTAssertNil(LoomStrokeDash(.int(4)))
        XCTAssertNil(LoomStrokeDash(.list([])))
        XCTAssertNil(LoomStrokeDash(.record(["phase": .int(7)])))
        XCTAssertEqual(LoomStrokeDash(.list([.int(4), .int(1)])), LoomStrokeDash(pattern: [4, 1], phase: 0))
        XCTAssertEqual(LoomStrokeDash(.record(["pattern": .list([.int(-1), .null, .double(2.5)])])), LoomStrokeDash(pattern: [0, 0, 2.5], phase: 0))
        XCTAssertEqual(LoomStrokeDash(.record(["value": .list([.int(3)]), "phase": .double(1.5)])), LoomStrokeDash(pattern: [3], phase: 1.5))
    }

    func testADrawingKeepsItsStrokesWithoutAModifier() throws {
        XCTAssertNil(try change(""))
        XCTAssertNil(try change(".opacity(0.5)"))
    }

    func testEachModifierChangesOnlyItsPartOfAStroke() throws {
        let trimmed = try XCTUnwrap(change(".stroke(start: 0.25, end: 0.5)"))
        XCTAssertEqual(trimmed.trim, StrokeTrim(start: 0.25, end: 0.5))
        XCTAssertNil(trimmed.dash)
        XCTAssertEqual([trimmed.cap, trimmed.join], ["", ""])
        let dashed = try XCTUnwrap(change(".dash([2, 1]).lineCap(\"round\").lineJoin(\"bevel\")"))
        XCTAssertEqual(dashed.trim, StrokeTrim(start: 0, end: 1))
        XCTAssertEqual(dashed.dash, LoomStrokeDash(pattern: [2, 1], phase: 0))
        XCTAssertEqual([dashed.cap, dashed.join], ["round", "bevel"])
    }
}
