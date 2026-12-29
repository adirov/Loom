@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PressScaleTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    override var holdsClock: Bool { true }
    private let inside = CGPoint(x: 80, y: 50), outside = CGPoint(x: 5, y: 5)
    private var drawn: [String: CGRect] = [:]

    private func open(_ source: String, state: [String: Value] = [:]) throws -> Screen {
        let screen = try make(source, state)
        screen.draw { name, canvas, rect in
            self.drawn[name] = canvas.t.bounds(rect)
            return true
        }
        paint(screen, 0)
        return screen
    }

    private func button(_ modifiers: String, scale: String = "0.5") -> String {
        """
        ZStack(alignment: .topLeading) {
            ZStack { Image("face").frame(width: 100, height: 40) }.frame(width: 100, height: 40)
                .margin(leading: 60, top: 30).pressScale(\(scale))\(modifiers)
        }
        """
    }

    private func paint(_ screen: Screen, _ time: Double) {
        drawn = [:]
        screen.frame(size, scale: 1, time: time)
    }

    private func scale(_ screen: Screen, _ time: Double, _ name: String = "face", width: CGFloat = 100) throws -> Double {
        paint(screen, time)
        return Double(try XCTUnwrap(drawn[name]).width / width)
    }

    private func down(_ screen: Screen, _ p: CGPoint? = nil) { screen.down(p ?? inside, button: 0, clicks: 1, modifiers: 0) }
    private func up(_ screen: Screen, _ p: CGPoint? = nil) { screen.up(p ?? inside, button: 0, clicks: 1, modifiers: 0) }

    func testTheSpringMatchesTheAppKitPress() {
        let damped = 38.28317, ratio = 0.655913, decay = damped * ratio, wave = damped * (1 - ratio * ratio).squareRoot()
        XCTAssertEqual(LoomPressFeedback.springDuration, 0.3)
        for time in [0, 0.02, 0.05, 0.1, 0.2] {
            let expected = exp(-decay * time) * (cos(wave * time) + decay / wave * sin(wave * time))
            XCTAssertEqual(LoomPressFeedback.springCurve.remaining(at: time), expected, accuracy: 0.001)
        }
        XCTAssertEqual(LoomPressFeedback.springCurve.remaining(at: 0.3), 0, accuracy: 0.001)
    }

    func testAPressScalesAroundTheCenterAndReturns() throws {
        let screen = try open(button(".onTap { emit(\"tap\") }"))
        let rest = try XCTUnwrap(drawn["face"])
        XCTAssertEqual(rest, CGRect(x: 60, y: 30, width: 100, height: 40))
        down(screen)
        XCTAssertEqual(try scale(screen, 0), 1)
        let halfway = try scale(screen, 0.05)
        XCTAssertEqual(halfway, 0.5 + 0.5 * LoomPressFeedback.springCurve.remaining(at: 0.05), accuracy: 1e-9)
        XCTAssertEqual(try scale(screen, 0.3), 0.5)
        XCTAssertEqual(drawn["face"], CGRect(x: 85, y: 40, width: 50, height: 20))
        XCTAssertEqual(try scale(screen, 5), 0.5)
        up(screen)
        XCTAssertEqual(events, ["tap"])
        XCTAssertEqual(try scale(screen, 5), 0.5)
        XCTAssertEqual(try scale(screen, 5.05), 1 - 0.5 * LoomPressFeedback.springCurve.remaining(at: 0.05), accuracy: 1e-9)
        paint(screen, 5.31)
        XCTAssertEqual(drawn["face"], rest)
    }

    func testAPressScalesAroundTheAnchor() throws {
        let screen = try open(button(".anchor(.topLeading).onTap { }"))
        down(screen)
        XCTAssertEqual(try scale(screen, 1), 0.5)
        XCTAssertEqual(drawn["face"], CGRect(x: 60, y: 30, width: 50, height: 20))
    }

    func testAClickShorterThanAFrameStillShowsTheReturn() throws {
        let screen = try open(button(".onTap { }"))
        down(screen)
        up(screen)
        XCTAssertEqual(try scale(screen, 0), 0.5)
        XCTAssertEqual(try scale(screen, 0.4), 1)
    }

    func testAReleaseInTheMiddleOfAPressStartsAtThePressedScale() throws {
        let screen = try open(button(".onTap { }"))
        down(screen)
        let halfway = try scale(screen, 0.05)
        XCTAssertGreaterThan(halfway, 0.55)
        XCTAssertLessThan(halfway, 0.95)
        up(screen)
        XCTAssertEqual(try scale(screen, 0.05), 0.5)
        XCTAssertEqual(try scale(screen, 0.1), 1 - 0.5 * LoomPressFeedback.springCurve.remaining(at: 0.05), accuracy: 1e-9)
        XCTAssertEqual(try scale(screen, 0.4), 1)
    }

    func testASecondPressContinuesFromTheCurrentScale() throws {
        let screen = try open(button(".onTap { }"))
        down(screen)
        paint(screen, 1)
        up(screen)
        let returning = try scale(screen, 1.04)
        XCTAssertGreaterThan(returning, 0.55)
        XCTAssertLessThan(returning, 0.95)
        down(screen)
        XCTAssertEqual(try scale(screen, 1.04), returning, accuracy: 1e-9)
        XCTAssertLessThan(try scale(screen, 1.08), returning)
        XCTAssertEqual(try scale(screen, 1.4), 0.5)
    }

    func testDraggingAwayReturnsAndComingBackPressesAgain() throws {
        let screen = try open(button(".onTap { emit(\"tap\") }"))
        down(screen)
        paint(screen, 1)
        screen.move(outside, held: true)
        XCTAssertEqual(try scale(screen, 2), 1)
        screen.move(inside, held: true)
        XCTAssertEqual(try scale(screen, 3), 0.5)
        screen.exit()
        XCTAssertEqual(try scale(screen, 4), 1)
        screen.move(inside, held: true)
        XCTAssertEqual(try scale(screen, 5), 0.5)
        screen.move(outside, held: true)
        up(screen, outside)
        XCTAssertEqual(try scale(screen, 6), 1)
        XCTAssertEqual(events, [])
    }

    func testALostReleaseEndsThePress() throws {
        let screen = try open(button(".onTap { }"))
        down(screen)
        XCTAssertEqual(try scale(screen, 1), 0.5)
        screen.move(inside, held: false)
        XCTAssertEqual(try scale(screen, 2), 1)
        screen.move(inside, held: true)
        XCTAssertEqual(try scale(screen, 3), 1)
    }

    func testADragEndsThePress() throws {
        let screen = try open(button(".onTap { }.onDrag { emit(\"drag\", ended) }"))
        down(screen)
        XCTAssertEqual(try scale(screen, 1), 0.5)
        let next = CGPoint(x: inside.x + 10, y: inside.y)
        screen.move(next, held: true)
        XCTAssertEqual(try scale(screen, 2), 1)
        up(screen, next)
        XCTAssertEqual(try scale(screen, 3), 1)
        XCTAssertEqual(events, ["drag false", "drag true"])
    }

    func testALongPressStaysPressedUntilTheRelease() throws {
        let screen = try open(button(".onLongPress { emit(\"hold\") }"))
        down(screen)
        XCTAssertEqual(try scale(screen, 1), 0.5)
        XCTAssertEqual(events, ["hold"])
        XCTAssertEqual(try scale(screen, 2), 0.5)
        up(screen)
        XCTAssertEqual(try scale(screen, 3), 1)
    }

    func testDisabledAndBusyViewsDoNotReact() throws {
        for modifiers in [".onTap { }.disabled(true)", ".onTap { }.busy(true)"] {
            let screen = try open(button(modifiers))
            down(screen)
            XCTAssertEqual(try scale(screen, 1), 1, modifiers)
            up(screen)
            XCTAssertEqual(try scale(screen, 1), 1, modifiers)
        }
        for modifiers in [".onTap { }.disabled(off)", ".onTap { }.busy(off)"] {
            let screen = try open("state off = false\n" + button(modifiers))
            down(screen)
            XCTAssertEqual(try scale(screen, 1), 0.5, modifiers)
            screen.change(0) { $0.set("off", .bool(true)) }
            XCTAssertEqual(try scale(screen, 1), 0.5, modifiers)
            XCTAssertEqual(try scale(screen, 2), 1, modifiers)
            screen.change(0) { $0.set("off", .bool(false)) }
            screen.move(inside, held: true)
            XCTAssertEqual(try scale(screen, 3), 1, modifiers)
        }
    }

    func testOnlyTheInnermostViewIsPressed() throws {
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            Image("outer").frame(width: 200, height: 100)
            ZStack { Image("inner").frame(width: 50, height: 50) }.frame(width: 50, height: 50).margin(leading: 60, top: 30)
                .pressScale(0.5).onTap { }
        }.frame(width: 200, height: 100).pressScale(0.8).onTap { }
        """)
        down(screen)
        XCTAssertEqual(try scale(screen, 1, "inner", width: 50), 0.5)
        XCTAssertEqual(try scale(screen, 1, "outer", width: 200), 1)
        up(screen)
        down(screen, outside)
        XCTAssertEqual(try scale(screen, 2, "outer", width: 200), 0.8)
        XCTAssertEqual(try scale(screen, 2, "inner", width: 50), 0.8)
    }

    func testARemovedRowDoesNotLeaveItsPressBehind() throws {
        let screen = try open("""
        state rows = ["a", "b"]
        VStack(spacing: 0) {
            for row in rows key row {
                ZStack { Image(row).frame(width: 200, height: 50) }.frame(width: 200, height: 50).pressScale(0.5).onTap { emit("tap", row) }
            }
        }
        """)
        let first = CGPoint(x: 100, y: 20)
        down(screen, first)
        XCTAssertEqual(try scale(screen, 1, "a", width: 200), 0.5)
        screen.change(0) { $0.set("rows", .list([.string("b")])) }
        XCTAssertEqual(try scale(screen, 1, "b", width: 200), 1)
        XCTAssertNil(drawn["a"])
        screen.move(CGPoint(x: 101, y: 20), held: true)
        XCTAssertEqual(try scale(screen, 2, "b", width: 200), 1)
        up(screen, first)
        XCTAssertEqual(events, [])
        let row = try XCTUnwrap(drawn["b"])
        down(screen, CGPoint(x: row.midX, y: row.midY))
        XCTAssertEqual(try scale(screen, 3, "b", width: 200), 0.5)
    }

    func testHitTestingAndLayoutIgnoreTheScale() throws {
        let screen = try open(button(".onPress { emit(\"press\", pressed, x, y) }.onTap { emit(\"tap\") }"))
        let edge = CGPoint(x: 62, y: 32)
        down(screen, edge)
        XCTAssertEqual(try scale(screen, 1), 0.5)
        XCTAssertFalse(try XCTUnwrap(drawn["face"]).contains(edge))
        up(screen, edge)
        XCTAssertEqual(events, ["press true 2 2", "press false 2 2", "tap"])
    }

    func testReducedMotionChangesTheSizeAtOnce() throws {
        let source = button(".onTap { }.opacity(env.reduceMotion ? 1 : 0.9)")
        let screen = try open(source, state: ["env.reduceMotion": .bool(true)])
        down(screen)
        XCTAssertEqual(try scale(screen, 0), 0.5)
        up(screen)
        XCTAssertEqual(try scale(screen, 0), 1)
    }

    func testInteractiveGlassKeepsItsOwnFeedback() throws {
        GlassSetting.requested = .flat
        defer { GlassSetting.requested = nil }
        let screen = try open(button(".glass(radius: 12, interactive: true).onTap { }"))
        down(screen)
        XCTAssertEqual(try scale(screen, 2), 1.04, accuracy: 0.0001)
    }

    func testFramesAreRequestedOnlyWhileTheViewMoves() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("Rect().frame(width: 100, height: 40).pressScale(0.5).onTap { }"))
        let images = try Images(icons: nil, media: nil)
        let painter = Painter(type: Typesetter(palette: try Palette(file: nil, name: "Day"), images: images), images: images, document: runtime.document)
        var found: Element?
        runtime.root.forEachDescendant { if $0.style.pressScale != 1 { found = $0 } }
        let view = try XCTUnwrap(found ?? runtime.root)
        func wake(_ time: Double) -> Double? {
            painter.time = time
            return painter.paint(runtime.root, size: size, background: .clear)
        }
        XCTAssertNil(wake(0))
        painter.presses.begin(view, at: 0, reducesMotion: false)
        XCTAssertNotNil(wake(0))
        XCTAssertNotNil(wake(0.29))
        XCTAssertNil(wake(0.31))
        XCTAssertNil(wake(9))
        painter.presses.end(at: 9)
        XCTAssertNotNil(wake(9))
        XCTAssertNil(wake(9.31))
        painter.presses.begin(view, at: 10, reducesMotion: true)
        XCTAssertNil(wake(10))
        painter.presses.end(at: 11)
        XCTAssertNil(wake(11))
    }
}
