@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class UnconsumedWheelStageTests: WindowStageTestCase {
    private struct Heard: Equatable {
        var dy: CGFloat = 0
        var phase: LoomEventPhase = []
        var momentum: LoomEventPhase = []
        var precise = true
    }

    private let plain = "Rect().fillWidth().fillHeight()"
    private let list = "ScrollView { VStack(spacing: 0) { for i in range(40) { Rect().frame(height: 40) } } }.fillWidth().fillHeight().id(\"list\")"
    private var heard: [Heard] = []

    override func setUpWithError() throws {
        try super.setUpWithError()
        HeldClock.catchUp()
    }

    override func tearDown() {
        super.tearDown()
        HeldClock.letGo()
        LoomHostMotion.onNeedsFrame = nil
        heard = []
    }

    private func show(_ source: String, frame area: CGRect? = nil) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: area ?? window.root.bounds, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        draw()
        return view
    }

    private func draw() { stageFrames(size, 2, step: 0.5) }

    private func listen(_ view: LoomView, _ answer: Bool = true) {
        view.onUnconsumedScrollWheel = { [weak self] event in
            self?.heard.append(Heard(dy: event.scrollingDeltaY, phase: event.eventPhase, momentum: event.eventMomentum, precise: event.hasPreciseScrollingDeltas))
            return answer
        }
    }

    private func hear(_ priority: HandlerPriority = .supreme, _ answer: @escaping (LoomInputEvent) -> KeyHandlerResult) {
        window.router.setPointer(.scroll, with: self, priority: priority, answer)
    }

    private func wheel(_ dy: Float, precise: Bool) { scroll(100, 100, 0, dy, precise) }
    private func glide(_ dy: Double) -> Bool { stage.screen.glide(CGPoint(x: 100, y: 100), dx: 0, dy: dy) }

    func testANotchNothingScrollsReachesTheFallbackOnceInLines() throws {
        let view = try show(plain, frame: CGRect(x: 20, y: 30, width: 300, height: 200))
        var places: [CGPoint] = [], distances: [CGPoint] = []
        view.onUnconsumedScrollWheel = { [weak self] event in
            places.append(event.locationInWindow)
            distances.append(CGPoint(x: event.deltaX, y: event.deltaY))
            self?.heard.append(Heard(dy: event.scrollingDeltaY, phase: event.eventPhase, momentum: event.eventMomentum, precise: event.hasPreciseScrollingDeltas))
            return true
        }
        wheel(-40, precise: false)
        XCTAssertEqual(heard, [Heard(dy: -1, precise: false)])
        XCTAssertEqual(places, [CGPoint(x: 100, y: 100)])
        scroll(100, 100, 40, -80, true)
        XCTAssertEqual(distances, [CGPoint(x: 0, y: -1), CGPoint(x: 4, y: -8)])
    }

    func testAGestureAndItsGlideReachTheFallbackWithTheirPhases() throws {
        listen(try show(plain))
        wheel(-3, precise: true)
        wheel(-4, precise: true)
        XCTAssertFalse(stage.endScroll(.ended))
        XCTAssertTrue(glide(-5))
        XCTAssertTrue(glide(-2))
        XCTAssertFalse(glide(0))
        XCTAssertEqual(heard, [
            Heard(dy: -3, phase: .began), Heard(dy: -4, phase: .changed), Heard(phase: .ended),
            Heard(dy: -5, momentum: .began), Heard(dy: -2, momentum: .changed), Heard(momentum: .ended),
        ])
    }

    func testTheFallbackHearsTheHeldKeysAsTheKeyHandlersDo() throws {
        let view = try show(plain)
        var held: [LoomModifierFlags] = []
        view.onUnconsumedScrollWheel = { held.append($0.eventModifiers); return true }
        for mask: UInt32 in [0, 1, 4, 2 | 16, 2] { _ = stage.screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -40, precise: false, modifiers: mask) }
        XCTAssertEqual(held, [[], .shift, .option, .command, .control])
    }

    func testADecliningFallbackHearsAWheelOnceAndLeavesItToTheViewBelow() throws {
        let below = try show(list), above = LoomView(document: try LoomCompiler.compile("Rect().onTap { emit(\"tapped\") }.fillWidth().fillHeight()"),
                                                     context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        above.passesThroughNonInteractive = true
        window.root.addSubview(above)
        draw()
        let area = try XCTUnwrap(below.element(id: "list"))
        listen(above, false)
        wheel(-40, precise: false)
        XCTAssertEqual(heard, [Heard(dy: -1, precise: false)])
        XCTAssertEqual(area.scrollOffset.y, 40)
        above.onUnconsumedScrollWheel = nil
        wheel(-40, precise: false)
        XCTAssertEqual(area.scrollOffset.y, 80)
        listen(above)
        wheel(-40, precise: false)
        XCTAssertEqual(area.scrollOffset.y, 80)
        XCTAssertEqual(heard.count, 2)
    }

    func testTheWindowHearsEachStepOnceAlsoWhileTextIsTypedAndTheListStillScrolls() throws {
        prepareDesktopText()
        let area = try XCTUnwrap(try show(list).element(id: "list")), editor = LoomTypesetEditor()
        defer { withExtendedLifetime(editor) {} }
        editor.attach(to: try show(plain, frame: CGRect(x: 0, y: 260, width: 400, height: 40)))
        draw()
        var held: [LoomModifierFlags] = [], places: [CGPoint] = []
        hear { [unowned self] event in
            heard.append(Heard(dy: event.scrollingDeltaY, phase: event.eventPhase, momentum: event.eventMomentum, precise: event.hasPreciseScrollingDeltas))
            held.append(event.eventModifiers)
            places.append(event.locationInWindow)
            return .rejected
        }
        for types in [false, true] {
            if types {
                for kind: UInt32 in 1...2 { mouse(kind, 100, 280, 0, 1, 0) }
                draw()
            }
            XCTAssertEqual(stage.isTyping, types)
            (heard, held, places) = ([], [], [])
            let start = area.scrollOffset.y
            scroll(100, 100, 0, -40, false, modifiers: 4)
            XCTAssertEqual(heard, [Heard(dy: -1, precise: false)], "\(types)")
            XCTAssertEqual(held, [.option], "\(types)")
            XCTAssertEqual(places, [CGPoint(x: 100, y: 100)], "\(types)")
            XCTAssertEqual(area.scrollOffset.y, start + 40, "\(types)")
            wheel(-3, precise: true)
            XCTAssertEqual(heard, [Heard(dy: -1, precise: false), Heard(dy: -3, phase: .began)], "\(types)")
            XCTAssertEqual(area.scrollOffset.y, start + 43, "\(types)")
            lift()
        }
    }

    func testTheAnswerOfAWindowHandlerDecidesWhoHearsANotchNext() throws {
        let area = try XCTUnwrap(try show(list).element(id: "list"))
        var order: [String] = [], answer = KeyHandlerResult.rejected
        hear(.low) { _ in order.append("low"); return .rejected }
        hear(.high) { _ in order.append("high"); return answer }
        let steps: [(answer: KeyHandlerResult, order: [String], offset: CGFloat)] = [(.rejected, ["high", "low"], 40), (.invokeNext, ["high"], 80), (.invoked, ["high"], 80)]
        for step in steps {
            (order, answer) = ([], step.answer)
            wheel(-40, precise: false)
            XCTAssertEqual(order, step.order, "\(step.answer)")
            XCTAssertEqual(area.scrollOffset.y, step.offset, "\(step.answer)")
        }
    }

    func testTheWindowHearsANotchThatNothingTakesAndOneThatAViewTakes() throws {
        let view = try show(plain)
        var order: [String] = [], keeps = false
        let monitor = LoomPortableInput.shared.monitor([.scroll]) { _ in order.append("monitor"); return false }
        defer { monitor.cancel() }
        view.onHostScrollWheel = { _ in order.append("view"); return keeps }
        hear { _ in order.append("window"); return .rejected }
        for answer in [false, true] {
            (order, keeps) = ([], answer)
            wheel(-40, precise: false)
            XCTAssertEqual(order, ["monitor", "window", "view"], "\(answer)")
        }
    }

    func testAListKeepsItsWheelsEvenAtBothEnds() throws {
        let view = try show(list), area = try XCTUnwrap(view.element(id: "list"))
        listen(view)
        wheel(40, precise: false)
        wheel(9, precise: true)
        XCTAssertLessThanOrEqual(area.scrollOffset.y, 0)
        lift()
        wheel(-40, precise: false)
        XCTAssertEqual(area.scrollOffset.y, 40)
        wheel(-10000, precise: false)
        XCTAssertEqual(area.scrollOffset.y, 1300)
        wheel(-40, precise: false)
        wheel(-9, precise: true)
        XCTAssertGreaterThanOrEqual(area.scrollOffset.y, 1300)
        lift()
        XCTAssertEqual(heard, [])
        for isPulled in [true, false] {
            draw()
            view.scrollElasticity = .automatic
            wheel(-600, precise: true)
            XCTAssertGreaterThan(area.scrollOffset.y, 1300)
            if !isPulled { lift() }
            view.scrollElasticity = .none
            draw()
            XCTAssertEqual(area.scrollOffset.y, 1300)
            wheel(-600, precise: true)
            XCTAssertEqual(area.scrollOffset.y, 1300)
            lift()
        }
    }

    func testAListThatFitsPassesNotchesAndKeepsGesturesItWouldStretchFor() throws {
        let short = "ScrollView { Rect().frame(height: 40) }.fillWidth().fillHeight()", view = try show(short)
        listen(view)
        wheel(-40, precise: false)
        XCTAssertEqual(heard, [Heard(dy: -1, precise: false)])
        wheel(-9, precise: true)
        lift()
        XCTAssertEqual(heard.count, 1)
        view.removeFromSuperview()
        let stiff = try show(short)
        stiff.scrollElasticity = .none
        listen(stiff)
        wheel(-9, precise: true)
        XCTAssertEqual(heard.last, Heard(dy: -9, phase: .began))
        XCTAssertEqual(heard.count, 2)
    }

    func testARustPageOffersUnconsumedWheelsWhenItsScrollCannotMove() throws {
        let wasOn = RustHostedPage.isOn
        defer { RustHostedPage.isOn = wasOn }
        RustHostedPage.isOn = true

        let short = try show("ScrollView { Rect().frame(height: 40) }.fillWidth().fillHeight()")
        listen(short)
        wheel(-3, precise: true)
        XCTAssertEqual(heard, [Heard(dy: -3, phase: .began)])
        XCTAssertTrue(glide(-5))
        XCTAssertEqual(heard.last, Heard(dy: -5, momentum: .began))
        XCTAssertFalse(glide(0))
        short.removeFromSuperview()
        heard = []

        let list = try show("ScrollView { VStack(spacing: 0) { for i in range(40) { Rect().frame(height: 40) } } }.fillWidth().fillHeight().id(\"list\")")
        let area = try XCTUnwrap(list.element(id: "list"))
        listen(list)
        wheel(-10000, precise: false)
        XCTAssertEqual(area.scrollOffset.y, 1300)
        wheel(-3, precise: true)
        XCTAssertEqual(heard, [Heard(dy: -3, phase: .began)])
    }

    func testAPageSwipeKeepsItsWholeGesture() throws {
        let view = try show("state page = 0\nPager(selection: $page) { Rect(); Rect() }.fillWidth().fillHeight()")
        listen(view)
        scroll(100, 100, -30, 0, true)
        scroll(100, 100, 0, -1, true)
        scroll(100, 100, -500, 0, true)
        scroll(100, 100, -5, 0, true)
        lift()
        XCTAssertEqual(heard, [])
        wheel(-3, precise: true)
        XCTAssertEqual(heard, [Heard(dy: -3, phase: .began)])
    }

    func testASliderAndAScrollHandlerKeepTheirWheels() throws {
        for source in ["state v = 5\nSlider(value: $v, min: 0, max: 10, vertical: true).fillWidth().fillHeight()", "\(plain).onScroll { emit(\"wheel\", dy) }"] {
            let view = try show(source)
            listen(view)
            wheel(-40, precise: false)
            wheel(-3, precise: true)
            wheel(-3, precise: true)
            lift()
            view.removeFromSuperview()
        }
        XCTAssertEqual(heard, [])
    }

    func testTheHostHandlerRunsFirstAndCanKeepTheWheel() throws {
        let view = try show(plain)
        var order: [String] = [], keeps = false
        view.onHostScrollWheel = { _ in order.append("host"); return keeps }
        view.onUnconsumedScrollWheel = { _ in order.append("fallback"); return true }
        wheel(-3, precise: true)
        XCTAssertEqual(order, ["host", "fallback"])
        keeps = true
        wheel(-3, precise: true)
        XCTAssertEqual(order, ["host", "fallback", "host"])
    }

    func testASwallowedOrRefusedWheelIsNotOffered() throws {
        let swallowing = try show("Rect().fillWidth().fillHeight().swallowsScroll()")
        listen(swallowing)
        wheel(-3, precise: true)
        wheel(-40, precise: false)
        swallowing.removeFromSuperview()
        let refusing = try show(plain)
        refusing.shouldScroll = { _ in false }
        listen(refusing)
        wheel(-3, precise: true)
        wheel(-40, precise: false)
        XCTAssertEqual(heard, [])
    }

    func testAFallbackCanScrollThePageAroundIt() throws {
        let page = try show(list), row = try show(plain, frame: CGRect(x: 0, y: 50, width: 400, height: 100))
        let area = try XCTUnwrap(page.element(id: "list"))
        var forwarded = 0
        row.onUnconsumedScrollWheel = { event in
            forwarded += 1
            page.scrollWheel(with: event)
            return true
        }
        wheel(-40, precise: false)
        XCTAssertEqual(area.scrollOffset.y, 40)
        wheel(-7, precise: true)
        XCTAssertEqual(area.scrollOffset.y, 47)
        XCTAssertTrue(glide(-5))
        XCTAssertEqual(area.scrollOffset.y, 52)
        XCTAssertEqual(forwarded, 3)
    }
}
