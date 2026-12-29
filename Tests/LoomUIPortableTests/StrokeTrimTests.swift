import LoomCompiler
import LoomCore
import XCTest

final class StrokeTrimTests: XCTestCase {
    private func check(_ stroke: Value, _ start: Double, _ end: Double, line: UInt = #line) {
        let trim = StrokeTrim(stroke)
        XCTAssertEqual(trim.start, start, line: line)
        XCTAssertEqual(trim.end, end, line: line)
    }

    func testANumberIsTheEndOfTheStroke() {
        check(.double(0.4), 0, 0.4)
        check(.int(0), 0, 0)
        check(.string("0.25"), 0, 0.25)
        check(.null, 0, 1)
        check(.string("half"), 0, 1)
    }

    func testARecordNamesBothEnds() {
        check(.record(["start": .double(0.2), "end": .double(0.7)]), 0.2, 0.7)
        check(.record(["start": .double(0.2)]), 0.2, 1)
        check(.record(["value": .double(0.6)]), 0, 0.6)
        check(.record(["value": .double(0.6), "end": .double(0.3)]), 0, 0.3)
        check(.record(["value": .double(0.6), "end": .null]), 0, 0.6)
        check(.record([:]), 0, 1)
    }

    func testBothEndsStayOnTheStroke() {
        check(.double(1.5), 0, 1)
        check(.double(-0.5), 0, 0)
        check(.record(["start": .double(-1), "end": .double(3)]), 0, 1)
        check(.record(["start": .double(2), "end": .double(-2)]), 1, 0)
    }

    func testTheStrokeModifierIsRead() throws {
        let svg = "Svg(\"\"\"<svg viewBox=\"0 0 4 4\"></svg>\"\"\")"
        func style(_ modifier: String) throws -> Value {
            try LoomTestPage(document: LoomCompiler.compile(svg + modifier)).root.style.stroke
        }
        check(try style(".stroke(0.25)"), 0, 0.25)
        check(try style(".stroke(start: 0.25, end: 0.75)"), 0.25, 0.75)
        check(try style(".stroke(end: 0.5)"), 0, 0.5)
        check(try style(""), 0, 1)
    }
}
