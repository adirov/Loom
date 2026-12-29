import LoomCompiler
import XCTest
@testable import LoomCore

final class ElementReachTests: XCTestCase {
    private let bounds = CGRect(x: 0, y: 0, width: 300, height: 200)
    private let advice = LoomElementReach.Advice(outside: "scroll", clipped: "scroll inside")
    private var runtime: LoomTestPage?

    private func element(_ source: String, _ id: String) throws -> Element {
        let made = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app)
        runtime = made
        return try XCTUnwrap(made.element(id))
    }

    private func reach(_ element: Element, _ frames: [String: CGRect]) -> LoomElementReach {
        LoomElementReach(element, in: bounds) { frames[$0.style.id] ?? CGRect(x: 0, y: 0, width: 300, height: 200) }
    }

    func testAnElementInsideItsAncestorsIsVisible() throws {
        let list = try element("VStack { ScrollView { Text(\"a\").id(\"row\") }.id(\"list\") }", "row")
        let whole = reach(list, ["row": CGRect(x: 10, y: 10, width: 20, height: 20)])
        XCTAssertTrue(whole.isVisible)
        XCTAssertNil(whole.obstacle)
        XCTAssertNil(whole.hiddenReason(advice))
        let cut = reach(list, ["row": CGRect(x: 10, y: 90, width: 20, height: 40), "list": CGRect(x: 0, y: 0, width: 100, height: 100)])
        XCTAssertEqual(cut.visibleFrame, CGRect(x: 10, y: 90, width: 20, height: 10))
    }

    func testAHiddenAncestorIsNamed() throws {
        let named = try element("VStack { VStack { Text(\"a\").id(\"in\") }.opacity(0).id(\"box\") }", "in")
        XCTAssertEqual(reach(named, [:]).hiddenReason(advice), "#box around it is hidden or fully transparent")
        XCTAssertTrue(reach(named, [:]).visibleFrame.isNull)
        let plain = try element("VStack { VStack { Text(\"a\").id(\"in\") }.hidden(true) }", "in")
        XCTAssertEqual(reach(plain, [:]).obstacle, .hidden(around: "a view"))
        let own = try element("VStack { Text(\"a\").opacity(0).id(\"in\") }", "in")
        XCTAssertEqual(reach(own, [:]).hiddenReason(advice), "it is hidden or fully transparent")
    }

    func testAnEmptyOrDistantFrameIsDescribed() throws {
        let row = try element("VStack { Text(\"a\").id(\"row\") }", "row")
        XCTAssertEqual(reach(row, ["row": CGRect(x: 5, y: 6, width: 0, height: 9)]).hiddenReason(advice), "it has no size (x 5, y 6, 0×9)")
        XCTAssertEqual(reach(row, ["row": CGRect(x: 0, y: 900, width: 30, height: 20)]).hiddenReason(advice),
                       "it is outside the 300×200 viewport (x 0, y 900, 30×20); scroll")
        XCTAssertEqual(reach(row, ["row": CGRect(x: 0, y: 1e300, width: 30, height: 20)]).hiddenReason(advice),
                       "it is outside the 300×200 viewport (x 0, y 1000000, 30×20); scroll")
    }

    func testTheNearestClippingAncestorIsNamed() throws {
        let source = "VStack { ScrollView { VStack { Text(\"a\").id(\"row\") }.clip()%@ }.id(\"list\") }"
        let frames = ["row": CGRect(x: 0, y: 150, width: 10, height: 10), "list": CGRect(x: 0, y: 0, width: 100, height: 100), "box": CGRect(x: 0, y: 0, width: 50, height: 50)]
        XCTAssertEqual(reach(try element(source.replacingOccurrences(of: "%@", with: ".id(\"box\")"), "row"), frames).obstacle, .clipped(by: "#box"))
        XCTAssertEqual(reach(try element(source.replacingOccurrences(of: "%@", with: ""), "row"), frames).hiddenReason(advice),
                       "it is clipped by #list (x 0, y 150, 10×10); scroll inside")
    }

    func testAnElementCutByTwoAncestorsTogetherIsNotVisible() throws {
        let row = try element("VStack { ScrollView { VStack { Text(\"a\").id(\"row\") }.clip().id(\"box\") }.id(\"list\") }", "row")
        let frames = ["row": CGRect(x: 0, y: 40, width: 10, height: 40), "box": CGRect(x: 0, y: 0, width: 50, height: 50), "list": CGRect(x: 0, y: 60, width: 100, height: 40)]
        XCTAssertEqual(reach(row, frames).obstacle, .covered)
        XCTAssertEqual(reach(row, frames).hiddenReason(advice), "it is not visible (x 0, y 40, 10×40)")
    }

    func testATapNeedsAControlThatAnswers() throws {
        let label = reach(try element("VStack { Text(\"a\").id(\"row\") }", "row"), [:])
        XCTAssertNil(label.tapProblem(advice) { _ in true })
        XCTAssertEqual(label.tapProblem(advice) { _ in false }?.hasPrefix("it does not respond to taps"), true)
        XCTAssertNil(reach(try element("VStack { Button(\"a\").disabled(true).id(\"row\") }", "row"), [:]).tapProblem(advice) { _ in false })
        let hidden = reach(try element("VStack { Text(\"a\").hidden(true).id(\"row\") }", "row"), [:])
        XCTAssertEqual(hidden.tapProblem(advice) { _ in true }, "it is hidden or fully transparent")
    }
}
