@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class DocumentFocusTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        LoomStandardLibrary.reduceMotionOverride = true
    }

    private var reader: Screen? { Desktop.documents?.reader?.screen }

    private var focus: String? { reader?.heldFocus()?.element?.style.id }

    private func keys(_ names: String..., isRepeat: Bool = false) throws {
        for name in names {
            let parts = name.split(separator: "+").map(String.init), code = try XCTUnwrap(Screen.keys.firstIndex(of: parts[parts.count - 1]), name)
            key(0, UInt32(code), (parts.count > 1 ? 1 : 0) | (isRepeat ? 32 : 0))
            draw(after: 1)
        }
    }

    private func openers() throws {
        try write("page", """
        state name = "Annabel"
        state time = ["hours": 9, "minutes": 30]
        VStack(spacing: 0) {
            Button("First") { }.id("first")
            Button("Modal") { emit("open", "modal") }.id("modal")
            Button("Page") { emit("open", "second") }.id("page")
            TextField("Name", text: $name).onTap { emit("open", "modal") }.id("name").frame(width: 200, height: 30)
            TimePicker(time: time).onChange { time = newValue; emit("open", "modal") }.id("time").frame(width: 120, height: 30)
        }
        """)
        try write("modal", "meta presentation = \"modal\"\nmeta returnKey = \"done\"\non done() { emit(\"close\") }\nVStack(spacing: 0) { Button(\"One\") { }.id(\"one\"); Button(\"Next\") { emit(\"open\", \"upper\") }.id(\"next\") }")
        try write("upper", "meta presentation = \"modal\"\nButton(\"Up\") { }.id(\"up\")")
        try write("second", "VStack(spacing: 0) { Button(\"Two\") { }.id(\"two\"); Rect().fillWidth().fillHeight() }")
        try start()
    }

    private func close() throws {
        try XCTAssertTrue(XCTUnwrap(Desktop.documents).close(XCTUnwrap(Desktop.layers.last)))
        draw(after: 1)
    }

    func testTheFocusComesBackWhenACardOrAPageCloses() throws {
        try openers()
        try keys("tab", "tab")
        XCTAssertEqual(focus, "modal")
        try keys("enter")
        XCTAssertEqual(Desktop.layers.count, 2)
        XCTAssertNil(focus)
        try close()
        XCTAssertEqual(focus, "modal")
        XCTAssertNotNil(reader?.focusRing)
        try keys("tab")
        XCTAssertEqual(focus, "page")
        try keys("enter")
        XCTAssertEqual(Desktop.layers.count, 2)
        try keys("escape")
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(focus, "page")
    }

    #if LOOM_CAPTURE
    func testTheRingShowsOnTheCloseButtonAndTheMainButtonOfACard() throws {
        try write("page", "Button(\"Open\") { emit(\"open\", \"card\") }.id(\"open\")")
        try write("card", "meta presentation = \"modal\"\nmeta width = 320\nmeta closeButton = true\nmeta button = \"Save\"\nButton(\"One\") { }.id(\"one\")")
        try start()
        try keys("tab", "enter")
        draw(after: 1)
        var rings = 0
        for _ in 0..<3 {
            try keys("tab")
            draw(after: 1)
            guard let ring = Desktop.card?.chrome?.screen?.focusRing?.frame else { continue }
            rings += 1
            let picture = try XCTUnwrap(TestPNG.decode(captureData(size, 1)))
            let edge = picture.rgb(Int(ring.minX) + 1, Int(ring.midY))
            XCTAssertGreaterThan(edge.b, edge.r + 40, "no ring at \(ring): \(edge)")
        }
        XCTAssertEqual(rings, 2)
    }
    #endif

    func testCardsOverEachOtherGiveTheFocusBackOneByOne() throws {
        try openers()
        try keys("tab", "tab", "enter", "tab", "tab", "enter", "tab")
        XCTAssertEqual(focus, "up")
        try close()
        XCTAssertEqual(focus, "next")
        try close()
        XCTAssertEqual(focus, "modal")
    }

    func testAFieldComesBackWithItsSelectionAndAPickerWithItsPart() throws {
        try openers()
        try tap("name")
        draw(after: 1)
        let field = try XCTUnwrap(reader?.painter.field)
        field.edit.select(1..<4)
        try keys("enter")
        XCTAssertEqual(Desktop.layers.count, 2)
        XCTAssertNil(reader?.painter.field)
        try close()
        XCTAssertEqual(focus, "name")
        XCTAssertEqual(reader?.painter.field?.edit.selection, 1..<4)
        try keys("tab", "tab")
        XCTAssertEqual(reader?.painter.timeEntry?.index, 1)
        reader?.type("5")
        draw(after: 1)
        XCTAssertEqual(Desktop.layers.count, 2)
        try close()
        XCTAssertEqual(focus, "time")
        XCTAssertEqual(reader?.painter.timeEntry?.index, 1)
    }

    func testAnOpenerThatIsGoneOrDisabledMeanwhileGetsNoFocus() throws {
        for (change, button) in [("if shown { ", "Button(\"Opens\") { shown = false; emit(\"open\", \"modal\") }.id(\"opens\") }"),
                                 ("", "Button(\"Opens\") { shown = false; emit(\"open\", \"modal\") }.disabled(!shown).id(\"opens\")")] {
            try write("page", "state shown = true\nVStack(spacing: 0) { \(change)\(button)\nButton(\"Stays\") { }.id(\"stays\") }")
            try write("modal", "meta presentation = \"modal\"\nRect().frame(height: 60)")
            try start()
            try keys("tab", "enter")
            XCTAssertEqual(Desktop.layers.count, 2)
            try close()
            XCTAssertNil(focus, button)
            try keys("tab")
            XCTAssertEqual(focus, "stays", button)
        }
    }

    func testAQuestionAndASwipeBackGiveTheFocusBack() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        let lift = Screen.reportsLift, ends = Screen.endsScrollAtRest
        (Screen.reportsLift, Screen.endsScrollAtRest) = (true, false)
        addTeardownBlock { (Screen.reportsLift, Screen.endsScrollAtRest) = (lift, ends) }
        try #"""
        [{"name": "ui", "summary": "Host", "functions": [{"name": "confirm", "summary": "Ask", "kind": "action", "access": "user", "parameters": ["event", "title", "text"], "optional": 0}]}]
        """#.write(to: folder.appendingPathComponent("TelegramLibraries.json"), atomically: true, encoding: .utf8)
        try write("page", """
        import ui
        state answers = 0
        on yes() { answers = answers + 1 }
        VStack(spacing: 0) {
            Button("Ask") { ui.confirm("yes", "Sure?", "Really") }.id("ask")
            Button("Page") { emit("open", "second") }.id("page")
        }
        """)
        try write("second", "Rect().fillWidth().fillHeight()")
        try write("prelude", "")
        try start("page", ["--prelude", path("prelude")])
        try keys("tab", "enter")
        XCTAssertEqual(Desktop.layers.count, 2)
        try keys("enter")
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(focus, "ask")
        try keys("tab", "enter")
        XCTAssertEqual(Desktop.layers.count, 2)
        rest()
        for dx: Float in [4, 0, 30, 60, 60] { pan(dx) }
        XCTAssertTrue(Desktop.stage?.endScroll(.ended) == true || Desktop.screen?.lift() == true)
        rest()
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(focus, "page")
    }

    func testAHeldReturnKeyOpensACardOnce() throws {
        try openers()
        try keys("tab", "tab", "enter")
        XCTAssertEqual(Desktop.layers.count, 2)
        for _ in 0..<4 {
            try keys("enter", isRepeat: true)
            XCTAssertEqual(Desktop.layers.count, 1)
        }
        XCTAssertEqual(focus, "modal")
        try keys("enter")
        XCTAssertEqual(Desktop.layers.count, 2)
    }
}
