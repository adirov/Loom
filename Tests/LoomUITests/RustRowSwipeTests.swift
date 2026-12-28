#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class RustRowSwipeTests: RustPageTestCase {
    private func page(_ row: String) -> String {
        """
        state picked = ""
        ScrollView { List(spacing: 0) {
            for i in range(20) key i {
                \(row).reveal(leading: [["id": "read", "title": "Read", "color": "#0000ff"]], trailing: [["id": "mute", "title": "Mute", "color": "#00aa00"], ["id": "archive", "title": "Archive", "color": "#0000ff"]]) { picked = action }.id("row" + str(i))
            }.rowHeight(60)
        } }.background("#ffffff")
        """
    }

    private func swipe(_ hand: RustPageTestCase.Hand, by distance: Int32, at point: CGPoint) throws {
        for step in 0 ... 7 {
            let dx = step == 0 || step == 7 ? 0 : distance / 6
            let made = try XCTUnwrap(CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: dx, wheel3: 0))
            made.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
            made.setIntegerValueField(.scrollWheelEventScrollPhase, value: step == 0 ? 1 : step == 7 ? 4 : 2)
            made.timestamp = CGEventTimestamp(ProcessInfo.processInfo.systemUptime * 1e9)
            hand.view.scrollWheel(with: try XCTUnwrap(NSEvent(cgEvent: made)), at: point)
            CATransaction.flush()
            RunLoop.main.run(until: Date().addingTimeInterval(0.016))
        }
    }

    private func check(_ row: String, file: StaticString = #filePath, line: UInt = #line) throws {
        let place = CGPoint(x: 200, y: 90), size = CGSize(width: 300, height: 300)
        for isRust in [false, true] {
            let engine = isRust ? "Rust" : "Swift"
            _ = try playInEngine(isRust: isRust, page(row), size: size, at: [CGPoint(x: 290, y: 90)]) { hand in
                XCTAssertNotNil(hand.view.revealElement(at: place), "\(engine) finds no row", file: file, line: line)
                try swipe(hand, by: -120, at: place)
                try hand.look("open", after: 0.6)
                XCTAssertTrue(hand.view.isRevealOpen, "\(engine): the buttons do not stay open", file: file, line: line)
                XCTAssertNotEqual(hand.seen.last?.colors, hand.seen.first?.colors, "\(engine): the buttons are not drawn", file: file, line: line)
                try swipe(hand, by: 160, at: place)
                try hand.look("closed", after: 0.6)
                XCTAssertFalse(hand.view.isRevealOpen, engine, file: file, line: line)
                XCTAssertEqual(hand.seen.last?.colors, hand.seen.first?.colors, "\(engine): closed", file: file, line: line)
                try swipe(hand, by: -290, at: place)
                try hand.look("full", after: 0.6)
                XCTAssertEqual(hand.view.runtime.value(of: "picked")?.asString, "archive", engine, file: file, line: line)
            }
        }
    }

    func testAViewSwipeReachesARowOfALongList() throws {
        let page = "state picked = \"\"\nScrollView { List(spacing: 0) { for i in range(20) key i { Rect().fill(\"#dddddd\").frame(height: 60).fillWidth().onSwipe { picked = str(i) + \" \" + str(direction) } }.rowHeight(60) } }"
        for isRust in [false, true] {
            _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 300, height: 300)) { hand in
                try swipe(hand, by: -120, at: CGPoint(x: 200, y: 90))
                XCTAssertEqual(hand.view.runtime.value(of: "picked")?.asString, "1 1", isRust ? "Rust" : "Swift")
            }
        }
    }

    private func handled(_ row: String, loop: String = "", _ play: (RustPageTestCase.Hand) throws -> Void) throws -> [String] {
        let page = "state picked = \"\"\nScrollView { List(spacing: 0) { for i in range(60) key i { \(row).frame(height: 60).fillWidth() }\(loop).rowHeight(60) } }"
        var answers: [String] = []
        for isRust in [false, true] {
            _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 300, height: 300)) { hand in
                try play(hand)
                answers.append(hand.view.runtime.value(of: "picked")?.asString ?? "")
            }
        }
        return answers
    }

    func testAPinchAndATurnReachARowOfALongList() throws {
        let p = CGPoint(x: 200, y: 90), row = "Rect().fill(\"#dddddd\")", tail = " + str(i) + \" \" + str(x) + \" \" + str(y) + \" \" + str(ended) + \"|\" }"
        for (kind, action) in [(LoomEventKind.magnify, ".onMagnify { picked += str(magnification > 0) + \" \""), (.rotate, ".onRotate { picked += str(degrees > 0) + \" \"")] {
            for isDisabled in [false, true] {
                let answers = try handled(row + action + tail + (isDisabled ? ".disabled(true)" : "")) { hand in
                    XCTAssertEqual(hand.view.capturesGesture(kind, at: p), !isDisabled)
                    for (phase, amount) in [(LoomEventPhase.began, 0), (.changed, 1), (.ended, 0)] as [(LoomEventPhase, CGFloat)] {
                        let taken = kind == .magnify ? hand.view.gestureMagnify(at: p, phase: phase, magnification: amount) : hand.view.gestureRotate(at: p, phase: phase, degrees: amount)
                        XCTAssertEqual(taken, !isDisabled)
                    }
                }
                let expected = isDisabled ? "" : "false 1 200 30 false|true 1 200 30 false|false 1 200 30 true|"
                XCTAssertEqual(answers, [expected, expected])
            }
        }
    }

    func testAScrollHandlerOfARowOfALongListTakesTheWheel() throws {
        let answers = try handled("Rect().fill(\"#dddddd\").onScroll { picked += str(i) + \" \" + str(x) + \" \" + str(y) + \" \" + str(dx < 0) + phase + \"|\" }") { try swipe($0, by: -120, at: CGPoint(x: 200, y: 90)) }
        XCTAssertEqual(answers.first?.split(separator: "|").count, 8)
        XCTAssertEqual(answers.first, answers.last)
    }

    func testVoiceOverMovesARowOfALongList() throws {
        func spoken(_ items: [Any]) -> [LoomAccessibilityElement] { items.flatMap { item in (item as? LoomAccessibilityElement).map { [$0] + spoken($0.accessibilityChildren() ?? []) } ?? [] } }
        for (index, moved) in [(0, "2>1 "), (1, "2>3 ")] {
            let answers = try handled("Text(\"Row \" + str(i))", loop: ".onMove { picked += str(from) + \">\" + str(to) + \" \" }") { hand in
                let row = try XCTUnwrap(spoken(hand.view.accessibilityChildren() ?? []).last { $0.accessibilityLabel() == "Row 2" })
                let actions = row.accessibilityCustomActions() ?? []
                XCTAssertEqual(actions.count, 2)
                XCTAssertEqual(actions[index].handler?(), true)
            }
            XCTAssertEqual(answers, [moved, moved])
        }
    }

    private func pages(_ text: String) -> [String] {
        let row = "ZStack(alignment: .topLeading) { \(text) }.frame(height: 60).fillWidth().onTap { picked += \"row\" + str(i) + \" \" }"
        return ["VStack(spacing: 0) { for i in range(5) key i { \(row) } }", "ScrollView { List(spacing: 0) { for i in range(60) key i { \(row) }.rowHeight(60) } }"].map { "state picked = \"\"\n\($0)" }
    }

    private func click(_ hand: RustPageTestCase.Hand, _ x: CGFloat, _ y: CGFloat) throws -> String {
        hand.view.runtime.set("picked", .string(""))
        try hand.send(.leftMouseDown, x, y)
        try hand.send(.leftMouseUp, x, y)
        return hand.view.runtime.value(of: "picked")?.asString ?? ""
    }

    private func cursor(_ hand: RustPageTestCase.Hand, _ x: CGFloat, _ y: CGFloat) throws -> NSCursor {
        NSCursor.arrow.set()
        try hand.send(.mouseMoved, x, y)
        return NSCursor.current
    }

    func testALinkInATextTakesTheClickAndTheCursor() throws {
        let link = ".onLink { picked += url + str(i) + \" \" }"
        for (text, x) in [("Text(\"[Terms and conditions](terms)\").markdown()", 40), ("Text(\"[Terms and conditions](terms)\").font(.caption).markdown(\"links\")", 40),
                          ("Text(\"[Terms and conditions](terms)\").markdown().selectable()", 40), ("Text(\"[الشروط والأحكام الخاصة](terms)\").markdown()", 40), ("Text(\"[الشروط والأحكام الخاصة](terms)\").markdown().fillWidth().textAlign(.trailing)", 270),
                          ("Text(spans: [[\"text\": \"Terms and conditions\", \"link\": \"terms\"]])", 40)] as [(String, CGFloat)] {
            for page in pages(text + link) {
                for isRust in [false, true] {
                    let name = "\(isRust ? "Rust" : "Swift") \(text) \(page.contains("List") ? "list" : "page")"
                    _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 300, height: 300)) { hand in
                        XCTAssertEqual(try cursor(hand, x, 68), .pointingHand, name)
                        XCTAssertEqual(try click(hand, x, 68), "terms1 ", name)
                        XCTAssertEqual(try click(hand, x, 128), "terms2 ", name)
                        XCTAssertEqual(try click(hand, 150, 110), "row1 ", name)
                        XCTAssertNotEqual(try cursor(hand, 150, 110), .pointingHand, name)
                    }
                }
            }
        }
    }

    func testASelectableTextShowsTheTextCursor() throws {
        for page in pages("Text(\"Terms and conditions\").selectable()") {
            for isRust in [false, true] {
                _ = try playInEngine(isRust: isRust, page, size: CGSize(width: 300, height: 300)) { hand in
                    XCTAssertEqual(try cursor(hand, 40, 68), .iBeam, "\(isRust ? "Rust" : "Swift") \(page.contains("List") ? "list" : "page")")
                    XCTAssertNotEqual(try cursor(hand, 150, 110), .iBeam, "\(isRust ? "Rust" : "Swift")")
                }
            }
        }
    }

    func testARowWithAFillOpens() throws { try check("Rect().fill(\"#dddddd\").frame(height: 60).fillWidth()") }

    func testARowWithoutAFillOpens() throws {
        try check("ZStack(alignment: .topLeading) { Rect().fill(\"#cc0000\").frame(width: 40, height: 40).margin(leading: 10, top: 10)\\n Text(\"Row\").margin(leading: 70, top: 20) }.frame(height: 60).fillWidth()".replacingOccurrences(of: "\\n", with: "\n"))
    }

    func testARowThatIsPressedAndClickedOpens() throws {
        try check("ZStack(alignment: .topLeading) { Rect().fill(\"#cc0000\").frame(width: 40, height: 40).margin(leading: 10, top: 10) }.frame(height: 60).fillWidth().pressOpacity(1).tapOnPress().onTap { picked = \"tap\" }")
    }
}
#endif
