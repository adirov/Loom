import LoomCore
import XCTest
@testable import LoomUI

final class CounterRollPlanTests: XCTestCase {
    private func glyphs(_ text: String, animates: Bool = false) -> [LoomCounterRoll.Plan.Glyph] {
        LoomCounterText.segments(text, count: text).enumerated().map { .init(segment: $1, position: CGPoint(x: CGFloat($0) * 8, y: 10), animates: animates) }
    }

    private func plan(_ old: [LoomCounterRoll.Plan.Glyph], _ next: String, leaving: [LoomCounterRoll.Plan.Glyph] = [], animated: Bool = true, reversed: Bool = false) -> LoomCounterRoll.Plan {
        LoomCounterRoll.Plan(from: old, leaving: leaving, to: glyphs(next), animated: animated, reversed: reversed)
    }

    func testOnlyTheChangedDigitRolls() {
        let up = plan(glyphs("18"), "19")
        XCTAssertEqual(up.steps, [.keep(0), .enter(replacing: 1)])
        XCTAssertEqual(up.direction, 1)
        XCTAssertEqual(plan(glyphs("19"), "18").direction, -1)
        XCTAssertEqual(plan(glyphs("19"), "18", reversed: true).direction, 1)
        let shorter = plan(glyphs("100"), "99")
        XCTAssertEqual(shorter.removed, [0])
        XCTAssertEqual(shorter.steps, [.enter(replacing: 1), .enter(replacing: 2)])
        XCTAssertEqual(plan(glyphs("99"), "100").steps, [.enter(replacing: nil), .enter(replacing: 0), .enter(replacing: 1)])
    }

    func testARollingDigitTakesTheNextTextInPlace() {
        XCTAssertEqual(plan(glyphs("18", animates: true), "19").steps, [.keep(0), .keep(1)])
        XCTAssertEqual(plan(glyphs("18", animates: true), "19", animated: false).steps, [.keep(0), .enter(replacing: 1)])
    }

    func testADigitThatStillLeavesComesBackAtItsPlace() {
        let old = glyphs("19", animates: true)
        let eight = glyphs("18", animates: true)[1]
        XCTAssertEqual(plan(old, "18", leaving: [glyphs("7", animates: true)[0], eight]).steps, [.keep(0), .revive(1, replacing: 1)])
        var gone = eight
        gone.animates = false
        XCTAssertEqual(plan(old, "18", leaving: [gone]).steps, [.keep(0), .keep(1)])
        var moved = eight
        moved.position.x += 0.005
        XCTAssertEqual(plan(old, "18", leaving: [moved]).steps, [.keep(0), .revive(0, replacing: 1)])
        moved.position.x += 1
        XCTAssertEqual(plan(old, "18", leaving: [moved]).steps, [.keep(0), .keep(1)])
        var lower = eight
        lower.position.y += 0.5
        XCTAssertEqual(plan(old, "18", leaving: [lower]).steps, [.keep(0), .keep(1)])
        XCTAssertEqual(plan(old, "18", leaving: [eight], animated: false).steps, [.keep(0), .enter(replacing: 1)])
    }

    func testOnlySingleDigitsSwapInPlace() {
        func swapped(_ old: String, _ next: String) -> [Int]? { LoomCounterRuntimePlan.swappedDigits(from: glyphs(old).map(\.segment), to: glyphs(next).map(\.segment)) }
        XCTAssertEqual(swapped("1,234", "1,335"), [2, 4])
        XCTAssertNil(swapped("12", "12"))
        XCTAssertNil(swapped("99", "100"))
        XCTAssertNil(swapped("1,2", "1.2"))
        XCTAssertNil(swapped("1", "\u{0661}"))
    }

    func testTheNumberSlidesNoFurtherThanItIsWide() {
        XCTAssertEqual(LoomCounterRoll.slide(from: 5, to: 2, widest: 3), 3)
        XCTAssertNil(LoomCounterRoll.slide(from: 6, to: 2, widest: 3))
        XCTAssertNil(LoomCounterRoll.slide(from: 2, to: 2, widest: 3))
    }
}
