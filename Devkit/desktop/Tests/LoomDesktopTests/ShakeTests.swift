import Foundation
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class ShakeTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 400, height: 200) }
    private var beeps = 0

    override func setUp() {
        super.setUp()
        beeps = 0
        hold(Screen.beep, { [weak self] in self?.beeps += 1 }) { Screen.beep = $0 }
    }

    private func open(_ source: String) throws -> Screen {
        let folder = try temporaryFolder()
        let library = #"""
        [{"name":"ui","summary":"","functions":[{"name":"shake","summary":"","kind":"action","access":"user","parameters":["id","silent"],"parameterTypes":["string","bool"],"optional":1},{"name":"shakeWhole","summary":"","kind":"action","access":"user","parameters":["id"],"parameterTypes":["string"],"optional":0}]}]
        """#
        for (name, text) in ["screen.loom": "import ui\n" + source, "prelude.loom": "", "TelegramLibraries.json": library] {
            try Data(text.utf8).write(to: folder.appendingPathComponent(name))
        }
        let screen = try Screen(Options([folder.appendingPathComponent("screen.loom").path, "--prelude", folder.appendingPathComponent("prelude.loom").path]))
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func tap(_ id: String, in screen: Screen, at time: Double) throws {
        let e = try XCTUnwrap(screen.element(withId: id)), frame = screen.absoluteFrame(e), p = CGPoint(x: frame.midX, y: frame.midY)
        screen.click(p)
        screen.frame(size, scale: 1, time: time)
    }

    func testShakeMovesTheViewAndBeepsUnlessItIsSilent() throws {
        for (silent, expected) in [(false, 1), (true, 0)] {
            beeps = 0
            let screen = try open("""
            VStack(spacing: 0) {
                Rect().fill(.accent).frame(width: 40, height: 40).id("box")
                Rect().fill(.card).frame(width: 40, height: 40).id("wrong").onTap { ui.shake("box", \(silent)) }
            }
            """)
            let box = try XCTUnwrap(screen.element(withId: "box"))
            try tap("wrong", in: screen, at: 1)
            XCTAssertEqual(beeps, expected)
            let start = try XCTUnwrap(screen.painter.shakes.offset(box, at: 1))
            XCTAssertEqual(start, -3)
            XCTAssertNotNil(screen.painter.wake)
            screen.frame(size, scale: 1, time: 1.04)
            XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(box, at: 1.04)), 3, accuracy: 0.1)
            screen.frame(size, scale: 1, time: 1.4)
            XCTAssertTrue(screen.painter.shakes.isEmpty)
        }
    }

    func testShakeOfAMissingViewOnlyBeeps() throws {
        let screen = try open("""
        VStack { Rect().fill(.card).frame(width: 40, height: 40).id("wrong").onTap { ui.shake("missing"); ui.shake("other", true) } }
        """)
        try tap("wrong", in: screen, at: 1)
        XCTAssertEqual(beeps, 1)
        XCTAssertTrue(screen.painter.shakes.isEmpty)
    }

    func testShakeOfAnUnfinishedCodeTakesItsFirstEmptyCell() throws {
        let screen = try open("""
        state code = "12"
        VStack { CodeField(count: 4, code: $code).id("code"); Rect().fill(.card).frame(width: 40, height: 40).id("next").onTap { ui.shake("code", true) } }
        """)
        let code = try XCTUnwrap(screen.element(withId: "code"))
        try tap("next", in: screen, at: 1)
        XCTAssertTrue(screen.painter.field?.element === code)
        XCTAssertEqual(screen.painter.field?.edit.caret, 2)
        XCTAssertNotNil(screen.painter.shakes.offset(code, cell: 2, at: 1))
        XCTAssertNil(screen.painter.shakes.offset(code, at: 1))
        XCTAssertEqual(beeps, 0)
    }

    func testAWrongKeyAndReturnShakeACellOfTheCode() throws {
        let screen = try open("""
        state code = "12"
        VStack { CodeField(count: 4, code: $code).id("code").onTap { code = "" } }
        """)
        let code = try XCTUnwrap(screen.element(withId: "code"))
        XCTAssertTrue(screen.focus(on: "code"))
        screen.key("left", modifiers: 0)
        let field = try XCTUnwrap(screen.painter.field), cell = field.edit.caret
        screen.edit(0, session: field.session, range: nil, text: "x", selected: nil)
        XCTAssertNotNil(screen.painter.shakes.offset(code, cell: cell, at: 0))
        XCTAssertEqual(beeps, 1)
        screen.key("enter", modifiers: 0)
        XCTAssertNotNil(screen.painter.shakes.offset(code, cell: 2, at: 0))
        XCTAssertEqual(field.edit.caret, 2)
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(screen.runtime.value(of: "code")?.asString, "12")
    }

    func testDigitsOfACodePopInAndFadeOut() throws {
        let screen = try open("""
        state code = "12"
        VStack { CodeField(count: 4, code: $code).id("code") }
        """)
        let digits = try XCTUnwrap((XCTUnwrap(screen.element(withId: "code")).renderObject as? Look)?.digits)
        XCTAssertEqual(digits.digits(in: 0, at: 0).map(\.pose.opacity), [1])
        XCTAssertFalse(digits.isMoving(at: 0))
        screen.runtime.set("code", .string("132"))
        screen.frame(size, scale: 1, time: 1)
        XCTAssertNotNil(screen.painter.wake)
        XCTAssertEqual(digits.digits(in: 0, at: 1.1).map(\.text), ["1"])
        let changed = digits.digits(in: 1, at: 1.1)
        XCTAssertEqual(changed.map(\.text), ["2", "3"])
        XCTAssertEqual(changed[0].pose.opacity + changed[1].pose.opacity, 1, accuracy: 0.001)
        XCTAssertGreaterThan(changed[1].pose.rise, 0)
        XCTAssertLessThan(changed[0].pose.scale, 1)
        screen.frame(size, scale: 1, time: 1.3)
        XCTAssertEqual(digits.digits(in: 1, at: 1.3).map(\.text), ["3"])
        XCTAssertNil(screen.painter.wake)
        screen.runtime.set("code", .string(""))
        screen.frame(size, scale: 1, time: 2)
        XCTAssertEqual(digits.digits(in: 2, at: 2.1).map(\.text), ["2"])
        screen.frame(size, scale: 1, time: 2.3)
        XCTAssertEqual((0..<4).flatMap { digits.digits(in: $0, at: 2.3) }.count, 0)
    }

    func testShakeWholeTargetsTheContainerInsteadOfItsInnerFieldAndBeepsOnce() throws {
        let screen = try open("""
        state code = "12"
        VStack(spacing: 0) {
            HStack { TextField("Password").secretField("card").id("field") }.id("card")
            CodeField(count: 4, code: $code).id("code")
            KeyEntry(text: "", selection: [0, 0]).id("shortcut")
            Rect().fill(.card).frame(width: 40, height: 20).id("goCard").onTap { ui.shakeWhole("card") }
            Rect().fill(.card).frame(width: 40, height: 20).id("goCode").onTap { ui.shakeWhole("code") }
            Rect().fill(.card).frame(width: 40, height: 20).id("goKey").onTap { ui.shakeWhole("shortcut") }
            Rect().fill(.card).frame(width: 40, height: 20).id("goMissing").onTap { ui.shakeWhole("missing") }
        }
        """)
        let card = try XCTUnwrap(screen.element(withId: "card"))
        let field = try XCTUnwrap(screen.element(withId: "field"))
        let code = try XCTUnwrap(screen.element(withId: "code"))
        let shortcut = try XCTUnwrap(screen.element(withId: "shortcut"))

        try tap("goCard", in: screen, at: 1)
        XCTAssertEqual(beeps, 1)
        XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(card, at: 1)), -LoomShakeMotion.distance)
        XCTAssertNil(screen.painter.shakes.offset(field, at: 1))

        try tap("goCode", in: screen, at: 2)
        XCTAssertEqual(beeps, 2)
        XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(code, at: 2)), -LoomShakeMotion.distance)
        XCTAssertNil(screen.painter.shakes.offset(code, cell: 2, at: 2))

        try tap("goKey", in: screen, at: 3)
        XCTAssertEqual(beeps, 3)
        XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(shortcut, at: 3)), -LoomShakeMotion.distance)

        screen.frame(size, scale: 1, time: 4)
        XCTAssertTrue(screen.painter.shakes.isEmpty)

        try tap("goMissing", in: screen, at: 5)
        XCTAssertEqual(beeps, 4)
        XCTAssertTrue(screen.painter.shakes.isEmpty)
    }

    func testTheTextOfARejectedFieldGivesWayToTheNextTry() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            TextField("New").secretField("new")
            TextField("Again").secretField("again")
            TextField("Closed").secretField("closed").disabled(true)
            TextField("Name").id("name")
        }
        """)
        func shake(_ ids: String..., silent: Bool = false) -> Field? {
            for id in ids { screen.wantShake(id, whole: false, silent: silent) }
            screen.frame(size, scale: 1, time: 1)
            return screen.painter.field
        }
        ["new", "again", "name"].forEach { screen.setText($0, "9999") }
        XCTAssertNil(shake("new", silent: true))
        XCTAssertNil(shake("name"))
        for (first, last) in [("new", "again"), ("again", "new")] {
            let field = shake(first, last)
            XCTAssertEqual(field?.element?.style.secretField, last)
            XCTAssertEqual(field?.edit.selection, 0..<4)
        }
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertEqual(shake("name", silent: true)?.edit.selection, 4..<4)
        XCTAssertEqual(shake("closed", "name")?.edit.selection, 0..<4)
        beeps = 0
        XCTAssertEqual(shake("name", "name")?.edit.selection, 0..<4)
        XCTAssertEqual(beeps, 1)
    }

    func testShakeResolvesWrappedAndSecretFields() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            HStack { TextField("Name").id("inner") }.id("row")
            TextField("Password").secretField("auth.password").id("secret")
            Rect().fill(.card).frame(width: 40, height: 20).id("goRow").onTap { ui.shake("row", true) }
            Rect().fill(.card).frame(width: 40, height: 20).id("goSecret").onTap { ui.shake("auth.password", true) }
        }
        """)
        let row = try XCTUnwrap(screen.element(withId: "row"))
        let inner = try XCTUnwrap(screen.element(withId: "inner"))
        let secret = try XCTUnwrap(screen.element(withId: "secret"))

        try tap("goRow", in: screen, at: 1)
        XCTAssertEqual(beeps, 0)
        XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(inner, at: 1)), -LoomShakeMotion.distance)
        XCTAssertNil(screen.painter.shakes.offset(row, at: 1))

        try tap("goSecret", in: screen, at: 2)
        XCTAssertEqual(beeps, 0)
        XCTAssertEqual(try XCTUnwrap(screen.painter.shakes.offset(secret, at: 2)), -LoomShakeMotion.distance)
    }
}
