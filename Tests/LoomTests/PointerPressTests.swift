import LoomCompiler
import XCTest
@testable import LoomCore

final class PointerPressTests: XCTestCase {
    private let start = CGPoint(x: 40, y: 60)
    private var runtime: LoomRuntime?

    private func element(_ modifiers: String) throws -> Element {
        let made = LoomRuntime(document: try LoomCompiler.compile("Rect().frame(width: 40, height: 40).id(\"held\")\(modifiers)"))
        runtime = made
        var found: Element?
        made.root.forEachDescendant { if $0.style.id == "held" { found = $0 } }
        return try XCTUnwrap(found ?? (made.root.style.id == "held" ? made.root : nil))
    }

    private func press(on element: Element) -> LoomPointerPress {
        LoomPointerPress(on: element, from: start, checksWindowHit: false)
    }

    func testAViewWithAHandlerAsksToBeHeld() throws {
        XCTAssertEqual(LoomPointerPress.holdDelay(of: try element(".onLongPress {}")), 0.35)
        XCTAssertEqual(LoomPointerPress.holdDelay(of: try element(".onLongPress {}"), otherwise: 0.1), 0.1)
        XCTAssertEqual(LoomPointerPress.holdDelay(of: try element(".onLongPress(delay: 0.8) {}"), otherwise: 0.1), 0.8)
        XCTAssertNil(LoomPointerPress.holdDelay(of: try element(".onTap {}")))
        XCTAssertNil(LoomPointerPress.holdDelay(of: try element(".onLongPress {}.disabled(true)")))
    }

    func testTheHoldRunsOnce() throws {
        let held = try element(".onLongPress {}")
        var press = press(on: held)
        XCTAssertFalse(press.isHeld)
        XCTAssertEqual(press.hold(held, isBusy: false), try XCTUnwrap(held.style.onLongPress))
        XCTAssertTrue(press.isHeld)
        XCTAssertNil(press.hold(held, isBusy: false))
    }

    func testABusyDisabledOrHiddenViewIsNotHeld() throws {
        for (modifiers, isBusy, isShown) in [(".onLongPress {}", true, true), (".onLongPress {}", false, false), (".onLongPress {}.disabled(true)", false, true), (".onTap {}", false, true)] {
            let held = try element(modifiers)
            var press = press(on: held)
            XCTAssertNil(press.hold(held, isBusy: isBusy, isShown: isShown), modifiers)
            XCTAssertFalse(press.isHeld, modifiers)
        }
    }

    func testAPressThatBecameADragIsNotHeld() throws {
        let held = try element(".onLongPress {}")
        var press = press(on: held)
        press.move(to: CGPoint(x: 49, y: 60), threshold: 10)
        XCTAssertFalse(press.isDrag)
        press.move(to: CGPoint(x: 50, y: 60), threshold: 10)
        press.move(to: start, threshold: 10)
        XCTAssertTrue(press.isDrag)
        XCTAssertNil(press.hold(held, isBusy: false))
        XCTAssertFalse(press.isHeld)
    }

    func testAPressRemembersHowItStarted() throws {
        let plain = press(on: try element(".onTap {}"))
        XCTAssertFalse(plain.activatesOnPress)
        XCTAssertFalse(plain.checksWindowHit)
        let opening = LoomPointerPress(on: try element(".onTap {}.tapOnPress()"), from: .zero, checksWindowHit: true)
        XCTAssertTrue(opening.activatesOnPress)
        XCTAssertTrue(opening.checksWindowHit)
    }

    func testAHoldNeedsThePointerWhereThePressStarted() throws {
        var press = press(on: try element(".onLongPress {}"))
        XCTAssertTrue(press.allowsHold(at: CGPoint(x: 42, y: 58)))
        XCTAssertFalse(press.allowsHold(at: CGPoint(x: 42.5, y: 60)))
        press.move(to: CGPoint(x: 60, y: 60), threshold: LoomPressTravel.dragThreshold)
        XCTAssertFalse(press.allowsHold(at: start))
    }

    func testHoldActivationAndKeyboardScrollRules() throws {
        let doc = LoomRuntime(document: try LoomCompiler.compile("VStack { Segments(titles: [\"A\", \"B\"], selected: 0).onLongPress {}.id(\"seg\"); Button(\"Go\") {}.disabled(true).id(\"btn\"); HStack {}.disabled(true).onTap {}.id(\"row\"); ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).hidden(true).id(\"hidden\"); ScrollView { Rect().frame(width: 100, height: 400) }.frame(width: 100, height: 100).id(\"shown\") }"))
        _ = doc.flush()
        LoomHostLayout(measurer: ZeroMeasurer()).placePage(doc, in: CGSize(width: 200, height: 300))
        let seg = try XCTUnwrap(doc.root.descendant(id: "seg")), btn = try XCTUnwrap(doc.root.descendant(id: "btn")), row = try XCTUnwrap(doc.root.descendant(id: "row"))
        XCTAssertFalse(LoomPointerPress.takesHold(seg))
        XCTAssertNil(LoomPointerPress.holdAction(of: seg))
        XCTAssertNil(LoomPointerPress.holdDelay(of: seg))
        var segPress = press(on: seg)
        XCTAssertNil(segPress.hold(seg, isBusy: false))
        XCTAssertFalse(segPress.isHeld)
        XCTAssertTrue(LoomPointerPress.keepsDoubleClick(seg))
        XCTAssertFalse(LoomPointerPress.canActivate(btn, isBusy: false))
        XCTAssertFalse(LoomPointerPress.canActivate(row, isBusy: true))
        XCTAssertTrue(LoomPointerPress.canActivate(row, isBusy: false))
        var activated = 0
        XCTAssertTrue(LoomFocusedControlKey.handle("space", on: seg, isBusy: false, clear: {}, activate: { activated += 1 }, adjust: { _ in }))
        XCTAssertTrue(LoomFocusedControlKey.handle("space", on: row, isBusy: true, clear: {}, activate: { activated += 1 }, adjust: { _ in }))
        XCTAssertEqual(activated, 0)
        XCTAssertTrue(LoomFocusTraversal.firstScroll(in: doc.root) === doc.root.descendant(id: "shown"))
        XCTAssertEqual(LoomFocusedControlKey.scrollStep(for: "down", back: false, page: 100, includesArrows: true), 40)
        XCTAssertNil(LoomFocusedControlKey.scrollStep(for: "down", back: false, page: 100))
    }
}
