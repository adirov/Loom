import LoomCompiler
import LoomCore
import XCTest

final class PointerHoverTests: XCTestCase {
    private typealias Questions = LoomHoverTargets.Questions
    private let everything: Questions = [.action, .color, .content, .scrub, .segments, .chart]

    private func elements(_ root: Element) -> [Element] {
        var found: [Element] = []
        root.forEachDescendant { if !$0.style.id.isEmpty { found.append($0) } }
        return found
    }

    private func answers(_ elements: [Element], _ questions: Questions, busy: String? = nil) -> [String?] {
        var found = LoomHoverTargets(questions)
        for (i, e) in elements.enumerated() where !found.isComplete {
            found.take(e, at: CGPoint(x: i, y: 0), hasFeedback: { $0.style.id == "feedback" }, changesContent: { $0.style.id.hasPrefix("content") }, hasGlass: { $0.style.id != "plain" })
        }
        found.drop { $0.style.id == busy }
        return [found.action, found.color, found.content, found.scrub, found.segments, found.chart].map { $0?.element.style.id }
    }

    private let all = """
    VStack {
        Rect().id("action").onHover { emit("a") }
        Rect().id("color").hoverColor(.highlight)
        Rect().id("content")
        Slider(0).id("scrub").onScrub { emit("s") }
        Segments(titles: ["a", "b"], value: 0).id("segments")
        Chart(type: .line, series: [], x: []).id("chart")
    }
    """

    func testEachQuestionIsAnsweredByTheViewThatHoldsIt() throws {
        let runtime = try runtime(all), views = elements(runtime.root)
        XCTAssertEqual(answers(views, everything), ["action", "color", "content", "scrub", "segments", "chart"])
        XCTAssertEqual(answers(views, [.color, .chart]), [nil, "color", nil, nil, nil, "chart"])
        for name in ["action", "color", "content", "scrub", "segments", "chart"] {
            XCTAssertFalse(answers(views, everything, busy: name).contains(name), name)
        }
    }

    func testTheFirstViewAnswersAndADisabledOneIsPassed() throws {
        let runtime = try runtime("""
        VStack {
            Rect().id("off").disabled(true).hoverColor(.highlight).onHover { emit("a") }
            Rect().id("feedback")
            Rect().id("under").hoverColor(.highlight).onHover { emit("a") }
            Rect().id("last").onHover { emit("a") }
            Slider(0).id("quiet")
            Slider(0).id("offbar").onScrub { emit("s") }.disabled(true)
            Segments(titles: ["a", "b"], value: 0).id("plain")
            Chart(type: .line, series: [], x: []).id("offchart").disabled(true)
        }
        """)
        XCTAssertEqual(answers(elements(runtime.root), everything), ["under", "feedback", nil, nil, nil, "offchart"])
    }

    func testADocumentAsksOnlyWhatItHolds() throws {
        func questions(_ body: String) throws -> Questions { Questions(in: try runtime(body), color: false, content: false, segments: false) }
        XCTAssertEqual(try questions("Rect()"), [])
        XCTAssertEqual(try questions("Rect().onHover { emit(\"a\") }"), .action)
        XCTAssertEqual(try questions("Slider(0).onScrub { emit(\"s\") }"), .scrub)
        XCTAssertEqual(Questions(in: try runtime("Rect()"), color: true, content: true, segments: true, chart: true), [.color, .content, .segments, .chart])
        XCTAssertTrue(LoomHoverTargets().isComplete)
    }

    func testTheShapeOverTextFollowsItsOrder() {
        func shape(_ concealed: Bool, _ action: String?, _ link: Bool, _ field: Bool, _ selectable: Bool) -> String? {
            LoomPointerShape.overText(isConcealed: concealed, action: action, isLink: link, isField: field, isSelectable: selectable)
        }
        XCTAssertEqual(shape(true, "crosshair", true, true, true), "pointingHand")
        XCTAssertEqual(shape(false, "crosshair", true, true, true), "crosshair")
        XCTAssertEqual(shape(false, "unknown", true, true, true), "pointingHand")
        XCTAssertEqual(LoomPointerShape.textAction("iBeam"), "iBeam")
        XCTAssertEqual(LoomPointerShape.textAction("unknown"), "pointingHand")
        XCTAssertNil(LoomPointerShape.textAction(nil))
        XCTAssertEqual(shape(false, nil, true, true, true), "pointingHand")
        XCTAssertEqual(shape(false, nil, false, true, false), "iBeam")
        XCTAssertEqual(shape(false, nil, false, false, true), "iBeam")
        XCTAssertNil(shape(false, nil, false, false, false))
    }

    func testAViewShowsItsOwnShapeAStepAndAButtonAHand() throws {
        let runtime = try runtime("""
        VStack {
            Rect().id("shape").cursor("crosshair").disabled(true)
            StepSlider(value: 0, steps: ["a", "b"]).id("steps").onChange { emit("s") }
            StepSlider(value: 0, steps: ["a", "b"]).id("off").onChange { emit("s") }.disabled(true)
            Button { Rect() }.id("button")
            Rect().id("tap").onTap { emit("t") }
            Rect().id("silent").onTap { emit("t") }.accessibilityRole("none")
            Button { Rect() }.id("offbutton").disabled(true)
            Rect().id("rest")
        }
        """)
        let views = elements(runtime.root)
        func names(_ buttons: Bool, _ step: Bool) -> [String] {
            views.filter { LoomPointerShape.belongs(to: $0, pointsAtButtons: buttons) { $0.isInteractive } }
                .map { "\($0.style.id) \(LoomPointerShape.name(of: $0, isOverStep: step) ?? "nil")" }
        }
        XCTAssertEqual(names(false, true), ["shape crosshair", "steps pointingHand"])
        XCTAssertEqual(names(true, false), ["shape crosshair", "steps nil", "button pointingHand", "tap pointingHand"])
    }
}
