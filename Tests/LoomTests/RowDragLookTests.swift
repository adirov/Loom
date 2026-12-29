import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class RowDragLookTests: XCTestCase {
    private func drag(_ source: String, on id: String = "row") throws -> RowDrag {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
        _ = runtime.flush()
        var found: Element?
        runtime.root.forEachDescendant { if $0.style.id == id { found = $0 } }
        let (loop, row) = try XCTUnwrap(found?.reorderableRow)
        return try XCTUnwrap(RowDrag(loop, row, in: runtime, down: .zero, slot: CGRect(x: 0, y: 0, width: 100, height: 40)))
    }

    private func rows(_ list: String = "VStack", hold: Bool = false, _ modifiers: String = "") -> String {
        "\(list)(spacing: 0) { for n in [1, 2] key n { Rect().frame(width: 100, height: 40).id(\"row\") }.onMove(hold: \(hold)) { emit(\"move\") } }\(modifiers)"
    }

    private func plate(_ source: String, unknown: String? = nil) throws -> (color: String, card: String?, gap: String?)? {
        try drag(source).plate(otherwise: "window") { ref in
            guard case let .token(name)? = ref, name != unknown else { return nil }
            return name
        }.map { ($0.color, $0.gap?.card.style.id, $0.gap?.color) }
    }

    func testARowCatchesUpSlidesAndRoundsItsCornersAtTheSpeedOfTheMac() throws {
        XCTAssertEqual(RowDrag.followCurve.duration, 0.2)
        for (time, share) in [(0.0, 0.0), (0.025, 0.316), (0.05, 0.665), (0.07, 0.828), (0.1, 0.942), (0.15, 0.992), (0.2, 1), (1, 1)] {
            XCTAssertEqual(RowDrag.followCurve.progress(at: time), share, accuracy: 0.001)
        }
        XCTAssertEqual(RowDrag.cornersCurve, LoomCurve(kind: .timing("easeOut"), duration: 0.18, delay: 0))
        for (list, hold, duration, timing) in [("VStack", false, 0.25, "default"), ("HStack", false, 0.25, "default"), ("VStack", true, 0.2, "easeOut"), ("HStack", true, 0.2, "easeOut")] {
            XCTAssertEqual(try drag(rows(list, hold: hold)).slideCurve, LoomCurve(kind: .timing(timing), duration: duration, delay: 0), "\(list) \(hold)")
        }
    }

    func testAControlThatFollowsThePointerItselfKeepsThePress() {
        XCTAssertEqual(NodeKind.allCases.filter { RowDrag.leavesPress(to: $0) },
                       [.toggle, .textField, .slider, .segments, .colorPicker, .timePicker, .codeField, .stepSlider, .searchField, .tokenField, .keyEntry].sorted { $0.rawValue < $1.rawValue })
    }

    func testTheNearestScrollViewOfTheSameDirectionFollows() throws {
        let column = "ScrollView { ScrollView(.horizontal) { \(rows()) }.id(\"strip\") }.id(\"page\")"
        XCTAssertEqual(try drag(column).scroll?.style.id, "page")
        let line = "ScrollView { ScrollView(.horizontal) { \(rows("HStack")) }.id(\"strip\") }.id(\"page\")"
        XCTAssertEqual(try drag(line).scroll?.style.id, "strip")
        XCTAssertNil(try drag(rows()).scroll)
    }

    func testTheCardIsTheNearestViewThatCutsRoundCorners() throws {
        let source = "VStack { VStack { VStack { \(rows()) }.cornerRadius(5).id(\"open\") }.clip().id(\"square\") }.clip().cornerRadius(9).id(\"card\")"
        XCTAssertEqual(try drag(source).roundedCard?.style.id, "card")
        XCTAssertEqual(try drag(rows("VStack", ".clip().cornerRadius(3).id(\"list\")")).roundedCard?.style.id, "list")
        XCTAssertNil(try drag(rows()).roundedCard)
    }

    func testAListRowLiesOnTheColorOfItsCardAndTheFreePlaceShowsWhatIsBelow() throws {
        let nested = "VStack { VStack { \(rows()) }.background(.card).id(\"card\") }.background(.sheet)"
        var found = try XCTUnwrap(try plate(nested))
        XCTAssertEqual([found.color, found.card, found.gap], ["card", "card", "sheet"])
        found = try XCTUnwrap(try plate(nested, unknown: "card"))
        XCTAssertEqual([found.color, found.gap], ["sheet", "window"])
        found = try XCTUnwrap(try plate(rows()))
        XCTAssertEqual(found.color, "window")
        XCTAssertNil(found.gap)
    }

    func testAHeldRowAndAChipOfALineHaveNoPlate() throws {
        XCTAssertNil(try plate("VStack { \(rows("VStack", hold: true)) }.background(.card)"))
        XCTAssertNil(try plate("VStack { \(rows("HStack")) }.background(.card)"))
    }
}
