#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class ReloadPlaceTests: OpenStageTestCase {
    private let size = CGSize(width: 300, height: 300)
    private var view: LoomView!

    private static func source(title: String = "Name", field: Bool = true, rows: String = "range(200) key i") -> String {
        let key = rows.components(separatedBy: " key ").last ?? "i"
        return """
        state draft = "hello world"
        VStack(spacing: 0) {
            \(field ? "TextField(\"\(title)\", text: $draft).id(\"name\").frame(width: 200, height: 30)" : "Rect().frame(width: 200, height: 30)")
            ScrollView { List(spacing: 0) { for i in \(rows) { Rect().frame(width: 200, height: 20).id("r\\(\(key))") } } }.frame(width: 200, height: 100).id("feed")
            Scroll { Rect().frame(width: 40, height: 400) }.frame(width: 40, height: 40).id("side")
            ScrollView(.horizontal) { HStack(spacing: 0) { for n in range(20) key n { Rect().frame(width: 40, height: 20) } } }.frame(width: 100, height: 20).id("strip")
        }
        """
    }

    override func setUpWithError() throws {
        try super.setUpWithError()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(Screen.isWindowActive, { true }) { Screen.isWindowActive = $0 }
    }

    override func tearDown() {
        view = nil
        super.tearDown()
    }

    private func open(_ source: String) throws {
        window = LoomViewWindow(size: size)
        stage = try DesktopStage(window, title: "Reload")
        view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        draw()
    }

    private func draw() {
        for _ in 0..<3 {
            stage.draw(in: size)
        }
    }

    private func reload(_ source: String) throws {
        view.reload(context: view.context, document: try LoomCompiler.compile(source))
        draw()
    }

    private func element(_ id: String) throws -> Element { try XCTUnwrap(view.element(id: id)) }
    private func field() throws -> Field { try XCTUnwrap((view.surface as? Screen)?.painter.field) }

    private func scrollEverything() throws {
        view.scroll(try element("feed"), toOffset: 1005, animated: false)
        view.scroll(try element("side"), toOffset: 100, animated: false)
        view.scroll(try element("strip"), byX: 120)
        draw()
    }

    private func offsets() throws -> [CGFloat] {
        [try element("feed").scrollOffset.y, try element("side").scrollOffset.y, try element("strip").scrollOffset.x]
    }

    func testANewDocumentKeepsTheShownRowAndTheOtherScrolls() throws {
        try open(Self.source())
        try scrollEverything()
        let before = try offsets()
        XCTAssertEqual(before, [1005, 100, 120])
        try reload(Self.source(rows: "range(205) key i - 5"))
        XCTAssertEqual(try offsets(), [1105, 100, 120])
    }

    func testANewDocumentKeepsTheFocusedFieldWithItsCaretAndSelection() throws {
        try open(Self.source())
        for selection in [2..<5, 3..<3] {
            XCTAssertTrue(view.focusField(id: "name"))
            draw()
            try field().edit.select(selection)
            draw()
            try reload(Self.source(title: "Full name \(selection.count)"))
            let edited = try field()
            XCTAssertEqual(view.focusedFieldId, "name")
            XCTAssertTrue(edited.element === view.element(id: "name"))
            XCTAssertEqual(edited.edit.selection, selection)
        }
    }

    func testARowAndAFieldThatAreGoneLeaveTheStartAndNoFocus() throws {
        try open(Self.source())
        XCTAssertTrue(view.focusField(id: "name"))
        try scrollEverything()
        try reload(Self.source(field: false, rows: "range(100) key i + 500"))
        XCTAssertNil(view.focusedFieldId)
        XCTAssertNil((view.surface as? Screen)?.painter.field)
        XCTAssertEqual(try offsets(), [0, 100, 120])
    }

    func testAReloadInTheMiddleOfAScrollEndsWhereTheScrollWasGoing() throws {
        try open(Self.source())
        var ended: [Bool] = []
        view.scroll(try element("feed"), toOffset: 1005, animated: true, duration: 10, timing: .named("linear")) { ended.append($0) }
        try reload(Self.source(title: "Full name"))
        XCTAssertEqual(try element("feed").scrollOffset.y, 1005)
        XCTAssertEqual(ended, [false])
    }

    func testPinsStayBesideTheirRowsWhenEitherViewGetsANewDocument() throws {
        func pins(_ height: Int) throws -> Document {
            try LoomCompiler.compile("ZStack(alignment: .topLeading) { Rect().frame(height: \(height)).fillWidth().rowPin(id: \"day\", from: 10, until: nil, line: 8).id(\"day\") }.fillWidth().fillHeight()")
        }
        try open(Self.source())
        let overlay = LoomView(document: try pins(20), context: view.context, frame: view.frame, trust: .app)
        window.root.addSubview(overlay)
        overlay.pinRows(to: view)
        func place() throws -> CGFloat? { (overlay.surface as? Screen)?.painter.rowPins?.shift(of: try XCTUnwrap(overlay.element(id: "day"))) }
        draw()
        XCTAssertEqual(try place(), 285)
        overlay.reload(context: overlay.context, document: try pins(24))
        draw()
        XCTAssertEqual(try place(), 285)
        try reload(Self.source(title: "Full name"))
        view.scroll(try element("feed"), toOffset: 60, animated: false)
        draw()
        XCTAssertEqual(try place(), 225)
    }

    func testAHiddenViewKeepsItsPlaceThroughANewDocument() throws {
        try open(Self.source())
        try scrollEverything()
        view.isHidden = true
        draw()
        try reload(Self.source(title: "Full name"))
        view.isHidden = false
        draw()
        XCTAssertEqual(try offsets(), [1005, 100, 120])
    }
}
#endif
