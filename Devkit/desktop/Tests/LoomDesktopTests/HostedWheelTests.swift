#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

class HostedStageTestCase: WindowStageTestCase {
    var hosted: [String: LoomView] = [:]
    var heard: [String] = []

    override func tearDown() {
        super.tearDown()
        (hosted, heard) = ([:], [])
    }

    func click(_ x: Float, _ y: Float, button: UInt32 = 0, clicks: UInt32 = 1) { for kind: UInt32 in 1...2 { mouse(kind, x, y, button, clicks, 0) } }
}

final class HostedWheelTests: HostedStageTestCase {
    private static let list = "ScrollView { VStack(spacing: 0) { for i in range(20) { Rect().frame(height: 40) } } }.fillWidth().fillHeight().id(\"list\")"
    private static let strip = "ScrollView(.horizontal) { HStack(spacing: 0) { for i in range(20) { Rect().frame(width: 100, height: 100) } } }.fillWidth().fillHeight()"

    private func load(_ source: String, _ views: [String: String] = [:]) throws -> LoomView {
        let documents = try views.mapValues { try LoomCompiler.compile($0) }
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        view.media = { [weak self, weak view] element, _ in
            let name = element.style.image
            guard let self, let document = documents[name] ?? documents["*"] else { return nil }
            let made = self.hosted[name] ?? LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, trust: .app)
            made.media = view?.media
            made.onEmit = { [weak self] event, values in self?.heard.append(([name, event] + values.map(\.text)).joined(separator: " ")) }
            self.hosted[name] = made
            return LoomViewSlot(made)
        }
        return view
    }

    private func show(_ view: LoomView, asPage: Bool = false) {
        if asPage { hosted["page"] = view }
        window.root.addSubview(view)
        view.updateNow()
        draw(3)
    }

    private func page(_ rows: [String: String], height: Int = 200, around: String = "") throws -> Element {
        let view = try load("ScrollView { VStack(spacing: 0) { for i in range(10) { Media(\"r\\(i)\").fillWidth().frame(height: \(height))\(around) } } }.fillWidth().fillHeight().id(\"page\")", rows)
        show(view, asPage: true)
        return try XCTUnwrap(view.element(id: "page"))
    }

    private func draw(_ frames: Int = 1) { stageFrames(CGSize(width: 400, height: 300), frames, step: 0.01) }

    private func wheel(_ dy: Float, dx: Float = 0, precise: Bool = true, y: Float = 100) {
        scroll(100, y, dx, dy, precise)
        draw()
    }

    private func removePage() {
        hosted["page"]?.removeFromSuperview()
        hosted = [:]
        draw(2)
    }

    private func listen(_ name: String, _ answer: Bool) throws {
        let view = try XCTUnwrap(hosted[name])
        view.onUnconsumedScrollWheel = { [weak self] _ in
            self?.heard.append(name)
            return answer
        }
    }

    func testAPageScrollsWhileThePointerIsOverAHostedRow() throws {
        let rows = ["Text(\"row\").fillWidth().fillHeight().onTap { emit(\"tap\") }", "ZStack {}.background(\"clear\").fillWidth().fillHeight().onMenu { emit(\"menu\") }"]
        for (row, precise, z) in rows.flatMap({ [($0, false, 0), ($0, true, 0), ($0, true, 1)] }) as [(String, Bool, CGFloat)] {
            let page = try self.page(["*": row])
            let root = try XCTUnwrap(hosted["page"])
            root.contentLayer.zPosition = z
            for (_, view) in hosted where view !== root {
                view.passesThroughNonInteractive = z > 0
                view.acceptsFocus = false
                view.hostHitTest = { _, fallback in fallback() }
            }
            draw()
            func returnsToTop(line: UInt = #line, _ input: () -> Void) {
                var offsets: [CGFloat] = []
                root.onScroll = { offsets.append($0.scrollOffset.y) }
                page.scrollOffset.y = 20
                input()
                draw(2)
                XCTAssertEqual(offsets, [0], line: line)
            }
            returnsToTop { wheel(20, precise: precise) }
            returnsToTop { root.scrollByUser(page, by: -20) }
            returnsToTop { stage.screen.key("up", modifiers: 0) }
            let pageScreen = try XCTUnwrap(root.surface as? Screen)
            returnsToTop { pageScreen.click(CGPoint(x: 396, y: 1)) }
            root.onScroll = nil
            for _ in 0..<30 { wheel(-20, precise: precise) }
            XCTAssertEqual(page.scrollOffset.y, 600)
            lift()
            root.removeFromSuperview()
            hosted = [:]
        }
    }

    func testEveryStepOfAPageUnderAHostedRowAsksForAFrame() throws {
        let page = try self.page(["*": "Text(\"row\")"]), screen = try XCTUnwrap(Desktop.screen)
        let asks = screen.asksForFrame
        defer { screen.asksForFrame = asks }
        var frames = 0
        screen.asksForFrame = { frames += 1 }
        let reads = screen.runtime.stats.treeReads
        for step in 1...40 {
            scroll(100, 100, 0, -6, true)
            XCTAssertEqual(screen.runtime.stats.treeReads, reads)
            XCTAssertEqual(page.scrollOffset.y, CGFloat(step * 6))
            XCTAssertEqual(frames, step)
        }
        draw()
        XCTAssertEqual(frames, 40)
        XCTAssertTrue(screen.glide(CGPoint(x: 100, y: 100), dx: 0, dy: -6))
        XCTAssertEqual(frames, 41)
    }

    func testAWheelRisesThroughEveryViewThatDeclinesIt() throws {
        let page = try self.page(["*": "Text(\"row\")", "r0": "VStack(spacing: 0) { Rect().frame(height: 20); Media(\"card\").fillWidth().fillHeight() }.fillWidth().fillHeight()", "card": "Media(\"text\").fillWidth().fillHeight()", "text": "Text(\"row\")"])
        for name in ["text", "card", "r0"] { try listen(name, false) }
        wheel(-20, precise: false)
        XCTAssertEqual(page.scrollOffset.y, 20)
        XCTAssertEqual(heard, ["text", "card", "r0"])
        try listen("card", true)
        heard = []
        wheel(-20, precise: false)
        XCTAssertEqual(page.scrollOffset.y, 20)
        XCTAssertEqual(heard, ["text", "card"])
    }

    func testAViewOnTopThatIsNotPartOfThePageKeepsTheWheel() throws {
        let page = try self.page(["*": "Text(\"row\")"])
        let sheet = try load("Media(\"inner\").fillWidth().fillHeight()", ["inner": "Text(\"sheet\")"])
        show(sheet)
        for precise in [false, true] {
            wheel(-20, precise: precise)
            wheel(-20, precise: precise)
        }
        XCTAssertEqual(page.scrollOffset.y, 0)
        lift()
        sheet.removeFromSuperview()
        draw(2)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 20)
        show(sheet)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 20)
    }

    func testARowThatScrollsKeepsItsWheelAtItsEnds() throws {
        let page = try self.page(["*": Self.list]), list = try XCTUnwrap(hosted["r0"]?.element(id: "list"))
        try listen("page", true)
        wheel(20, precise: false)
        XCTAssertEqual(list.scrollOffset.y, 0)
        for _ in 0..<4 { wheel(-200, precise: false) }
        XCTAssertEqual(list.scrollOffset.y, 600)
        wheel(-20)
        wheel(-20)
        XCTAssertGreaterThan(list.scrollOffset.y, 600)
        lift()
        XCTAssertEqual(page.scrollOffset.y, 0)
        XCTAssertEqual(heard, [])
    }

    func testAGestureStaysWithThePageWhenAScrollingRowComesUnderThePointer() throws {
        let page = try self.page(["r0": "Text(\"row\")", "*": Self.list]), list = try XCTUnwrap(hosted["r1"]?.element(id: "list"))
        for _ in 0..<8 { wheel(-20) }
        XCTAssertEqual(page.scrollOffset.y, 160)
        XCTAssertEqual(list.scrollOffset.y, 0)
        lift()
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 160)
        XCTAssertEqual(list.scrollOffset.y, 20)
    }

    func testAStationaryPointerOverANewRowKeepsThePagesGesture() throws {
        let page = try self.page(["r0": "Text(\"row\")", "*": Self.list]), list = try XCTUnwrap(hosted["r1"]?.element(id: "list"))
        for _ in 0..<6 { wheel(-20) }
        mouse(0, 100, 100, 0, 0, 0)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 140)
        XCTAssertEqual(list.scrollOffset.y, 0)
        lift()
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 140)
        XCTAssertEqual(list.scrollOffset.y, 20)
    }

    private func mixed(_ first: String) throws -> (page: Element, list: Element) {
        let view = try load("ScrollView { VStack(spacing: 0) { \(first).fillWidth().frame(height: 120); Rect().fillWidth().frame(height: 60); Media(\"list\").fillWidth().frame(height: 300); Rect().fillWidth().frame(height: 900) } }.fillWidth().fillHeight().id(\"page\")", ["text": "Text(\"row\")", "list": Self.list])
        show(view, asPage: true)
        return (try XCTUnwrap(view.element(id: "page")), try XCTUnwrap(hosted["list"]?.element(id: "list")))
    }

    func testAGestureKeepsItsPageAcrossThePagesOwnContentAndAList() throws {
        for first in ["Media(\"text\")", "Rect()"] {
            let (page, list) = try mixed(first)
            for _ in 0..<4 { wheel(-20) }
            wheel(-3, dx: -9)
            XCTAssertEqual(page.scrollOffset.y, 83, first)
            for _ in 0..<11 { wheel(-20) }
            XCTAssertEqual(page.scrollOffset.y, 303, first)
            XCTAssertEqual(list.scrollOffset.y, 0, first)
            lift()
            wheel(-20)
            XCTAssertEqual(page.scrollOffset.y, 303, first)
            XCTAssertEqual(list.scrollOffset.y, 20, first)
            lift()
            removePage()
        }
    }

    func testAPauseOrAMovedPointerLetsTheListUnderThePointerScroll() throws {
        for pauses in [true, false] {
            let (page, list) = try mixed("Media(\"text\")")
            for _ in 0..<10 { wheel(-20) }
            XCTAssertEqual(page.scrollOffset.y, 200)
            if pauses { draw(40) } else { mouse(0, 100, 120, 0, 0, 0) }
            wheel(-20, y: pauses ? 100 : 120)
            XCTAssertEqual(page.scrollOffset.y, 200)
            XCTAssertEqual(list.scrollOffset.y, 20)
            lift()
            removePage()
        }
    }

    func testAGestureOutlivesTheRowItBeganOn() throws {
        let page = try self.page(["r0": "Text(\"row\")", "*": Self.list])
        for _ in 0..<5 { wheel(-20) }
        hosted["r0"]?.isHidden = true
        draw(2)
        try listen("r0", true)
        for _ in 0..<10 { wheel(-20) }
        XCTAssertEqual(heard, [])
        XCTAssertEqual(page.scrollOffset.y, 300)
        XCTAssertEqual(hosted["r1"]?.element(id: "list")?.scrollOffset.y, 0)
    }

    func testAPageThatRefusesAWheelIsNotScrolledFromARow() throws {
        let page = try self.page(["*": "Text(\"row\")"])
        try listen("page", true)
        var asked: [String: Int] = [:]
        for (name, answer) in ["r0": true, "page": false] {
            hosted[name]?.shouldScroll = { _ in
                asked[name, default: 0] += 1
                return answer
            }
        }
        for (step, precise) in [false, true, true].enumerated() {
            wheel(-20, precise: precise)
            XCTAssertEqual(asked, ["r0": step + 1, "page": step + 1])
        }
        XCTAssertEqual(page.scrollOffset.y, 0)
        XCTAssertEqual(heard, [])
    }

    func testEveryViewIsAskedOnceWhetherItScrolls() throws {
        for (answers, precise) in [(false, false), (false, true), (true, false), (true, true)] {
            let page = try self.page(["*": "Text(\"row\")"])
            if answers { try listen("r0", false) }
            var asked: [String] = []
            for name in ["r0", "page"] {
                hosted[name]?.shouldScroll = { _ in
                    asked.append(name)
                    return true
                }
            }
            wheel(-20, precise: precise)
            XCTAssertEqual(asked, ["r0", "page"])
            XCTAssertEqual(page.scrollOffset.y, 20)
            lift()
            removePage()
        }
    }

    func testEveryViewThatHeardAGestureBeginHearsItsEnd() throws {
        for end in [LoomEventPhase.ended, .cancelled] {
            let view = try load("Media(\"row\").fillWidth().fillHeight()", ["row": "Text(\"row\")"])
            show(view, asPage: true)
            var phases: [String: [LoomEventPhase]] = [:]
            for name in ["row", "page"] {
                hosted[name]?.onUnconsumedScrollWheel = { event in
                    phases[name, default: []].append(event.eventPhase)
                    return name == "page"
                }
            }
            wheel(-20)
            wheel(-20)
            _ = stage.endScroll(end)
            XCTAssertEqual(phases, ["row": [.began, .changed, end], "page": [.began, .changed, end]])
            removePage()
        }
    }

    func testARowThatComesUnderThePointerNeitherTakesTheGestureNorItsEnd() throws {
        for refuses in [false, true] {
            let page = try self.page(["*": "Text(\"row\")"])
            var phases: [String: [LoomEventPhase]] = [:]
            for name in ["r0", "r1"] {
                hosted[name]?.onHostScrollWheel = { event in
                    phases[name, default: []].append(event.eventPhase)
                    return name == "r1"
                }
            }
            hosted["r0"]?.onUnconsumedScrollWheel = { event in
                phases["fallback", default: []].append(event.eventPhase)
                return false
            }
            if refuses { hosted["r1"]?.shouldScroll = { _ in false } }
            for _ in 0..<9 { wheel(-20) }
            lift()
            XCTAssertEqual(page.scrollOffset.y, 180)
            let heard = [.began] + [LoomEventPhase](repeating: .changed, count: 8) + [.ended]
            XCTAssertEqual(phases, ["r0": heard, "fallback": heard])
            removePage()
        }
    }

    func testARowHearsTheEndAlsoOverItsOwnListAndWhenAMonitorTakesIt() throws {
        for isTaken in [false, true] {
            _ = try self.page(["*": "Text(\"row\")", "r0": "VStack(spacing: 0) { Rect().fillWidth().frame(height: 120); \(Self.list) }.fillWidth().fillHeight()"], height: 400)
            var phases: [LoomEventPhase] = []
            hosted["r0"]?.onUnconsumedScrollWheel = { event in
                phases.append(event.eventPhase)
                return false
            }
            for _ in 0..<6 { wheel(-20) }
            let monitor = LoomPortableInput.shared.monitor([.scroll, .otherDown]) { _ in isTaken }
            lift()
            mouse(1, 100, 100, 2, 1, 0)
            XCTAssertEqual(scrolls(at: CGPoint(x: 100, y: 100)), !isTaken)
            mouse(2, 100, 100, 2, 1, 0)
            monitor.cancel()
            XCTAssertEqual(phases.first, .began)
            XCTAssertEqual(phases.filter { $0 == .ended }.count, 1)
            removePage()
        }
    }

    func testAViewThatRefusesToScrollStillHearsNotchesInItsDocument() throws {
        let page = try self.page(["*": "Rect().fillWidth().fillHeight().onScroll { emit(\"notch\") }"])
        hosted["r0"]?.shouldScroll = { _ in false }
        wheel(-20, precise: false)
        XCTAssertEqual(heard, ["r0 notch"])
        XCTAssertEqual(page.scrollOffset.y, 0)
    }

    func testEveryViewOnTheWayHearsTheHeldKeys() throws {
        _ = try self.page(["*": "Text(\"row\")"])
        var held: [String: LoomModifierFlags] = [:]
        for name in ["r0", "page"] {
            hosted[name]?.onHostScrollWheel = { event in
                held[name] = event.eventModifiers
                return false
            }
        }
        _ = stage.screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -20, precise: false, modifiers: 1)
        XCTAssertEqual(held, ["r0": .shift, "page": .shift])
    }

    func testTheHostHandlerHearsTheEndAlsoWhenTheViewRefusesByThen() throws {
        for takes in [false, true] {
            _ = try self.page(["*": "Text(\"row\")"])
            var phases: [LoomEventPhase] = [], refuses = false
            hosted["r0"]?.onHostScrollWheel = { event in
                phases.append(event.eventPhase)
                return takes
            }
            hosted["r0"]?.shouldScroll = { _ in !refuses }
            wheel(-20)
            wheel(-20)
            refuses = true
            wheel(-20)
            lift()
            XCTAssertEqual(phases, [.began, .changed, .changed, .ended])
            removePage()
        }
    }

    func testRowsThatTakeStepsHearTheEndWhenThePointerHasMovedOn() throws {
        _ = try self.page(["*": "Text(\"row\")"], height: 100)
        var ends: [String] = []
        for (name, takes) in [("r0", true), ("r1", true), ("r2", false)] {
            hosted[name]?.onHostScrollWheel = { event in
                if event.eventPhase == .ended { ends.append(name) }
                return takes
            }
        }
        for y: Float in [50, 150, 250] {
            mouse(0, 100, y, 0, 0, 0)
            wheel(-20, y: y)
        }
        lift()
        XCTAssertEqual(ends.sorted(), ["r0", "r1", "r2"])
    }

    func testAPageThatRefusesAWheelAsksForNoFrame() throws {
        _ = try self.page(["*": "Text(\"row\")"])
        hosted["page"]?.shouldScroll = { _ in false }
        let screen = try XCTUnwrap(stage.screen), asks = screen.asksForFrame
        defer { screen.asksForFrame = asks }
        var frames = 0
        screen.asksForFrame = { frames += 1 }
        for precise in [false, true] {
            for _ in 0..<5 { wheel(-20, precise: precise) }
        }
        XCTAssertEqual(frames, 0)
    }

    private func checkWheelOrder(in view: LoomView, _ expected: [String], pageTakesWheel: Bool, line: UInt = #line) throws {
        show(view, asPage: true)
        try listen("page", pageTakesWheel)
        try listen("row", false)
        for precise in [false, true] {
            heard = []
            wheel(-20, precise: precise)
            XCTAssertEqual(heard, expected, line: line)
        }
    }

    func testAPageWithPartsAboveItsRowHearsAWheelOnce() throws {
        let view = try load("ZStack(alignment: .topLeading) { Media(\"row\").fillWidth().fillHeight(); Rect().fill(\"#ff0000\").frame(width: 200, height: 200).onTap { emit(\"tap\") }.aboveNatives() }.fillWidth().fillHeight()", ["row": "Text(\"row\")"])
        view.passesThroughNonInteractive = true
        try checkWheelOrder(in: view, ["page"], pageTakesWheel: false)
    }

    func testAWheelAsksOnlyTheNativeViewsOfTheRowUnderIt() throws {
        let view = try load("ZStack(alignment: .topLeading) { \(Self.list); Media(\"row\").fillWidth().fillHeight(); Media(\"cover\").fillWidth().fillHeight() }.fillWidth().fillHeight()", ["row": "Text(\"row\").onTap { emit(\"tap\") }.fillWidth().fillHeight()", "cover": "Text(\"cover\")"])
        show(view)
        hosted["cover"]?.passesThroughNonInteractive = true
        draw(2)
        for name in ["row", "cover"] {
            let screen = try XCTUnwrap(hosted[name]?.surface as? Screen), isReached = try XCTUnwrap(screen.isReached)
            screen.isReached = { [weak self] in
                self?.heard.append(name)
                return isReached($0)
            }
        }
        wheel(-20, precise: false)
        heard = []
        wheel(-20, precise: false)
        XCTAssertEqual(view.element(id: "list")?.scrollOffset.y, 40)
        XCTAssertEqual(heard, ["row", "row"], "once to find the row and once for the page's own hover")
    }

    func testTheHostHandlerOfAHolderTakesTheWheelBeforeThePage() throws {
        let page = try self.page(["*": "Media(\"text\").fillWidth().fillHeight()", "text": "Text(\"row\")"])
        var phases: [LoomEventPhase] = []
        hosted["r0"]?.onHostScrollWheel = {
            phases.append($0.eventPhase)
            return true
        }
        wheel(-20, precise: false)
        wheel(-20)
        wheel(-20)
        lift()
        XCTAssertEqual(phases, [[], .began, .changed, .ended])
        XCTAssertEqual(page.scrollOffset.y, 0)
    }

    func testANotchDuringAPageSwipeInARowDoesNotRise() throws {
        let page = try self.page(["*": "state shown = 0\nPager(selection: $shown) { Rect(); Rect() }.fillWidth().fillHeight()"])
        wheel(0, dx: -30)
        wheel(-20, precise: false)
        XCTAssertEqual(page.scrollOffset.y, 0)
    }

    func testAStripInARowKeepsItsGestureAndPassesNoneOfIt() throws {
        let page = try self.page(["*": Self.strip + ".stripWheel().id(\"strip\")"]), strip = try XCTUnwrap(hosted["r0"]?.element(id: "strip"))
        wheel(0, dx: -20)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 0)
        XCTAssertEqual(strip.scrollOffset.x, 20)
        lift()
        wheel(-20)
        wheel(-2, dx: -20)
        XCTAssertEqual(page.scrollOffset.y, 22)
        XCTAssertEqual(strip.scrollOffset.x, 20)
    }

    func testAPagerInARowKeepsItsGesture() throws {
        let page = try self.page(["*": "state shown = 0\nPager(selection: $shown) { Rect(); Rect() }.fillWidth().fillHeight()"])
        wheel(0, dx: -30)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 0)
        lift()
        draw(2)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 20)
    }

    func testSwallowedAndRefusedWheelsDoNotRise() throws {
        let page = try self.page(["*": "Rect().fillWidth().fillHeight().swallowsScroll()"])
        XCTAssertFalse(scrolls(at: CGPoint(x: 100, y: 100)))
        wheel(-20, precise: false)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 0)
        lift()
        hosted["page"]?.removeFromSuperview()
        hosted = [:]
        let other = try self.page(["*": "Text(\"row\")"])
        hosted["r0"]?.shouldScroll = { _ in false }
        wheel(-20, precise: false)
        wheel(-20)
        XCTAssertEqual(other.scrollOffset.y, 0)
    }

    func testAnElementAroundARowSwallowsItsWheel() throws {
        let page = try self.page(["*": "Text(\"row\")"], around: ".swallowsScroll()")
        wheel(-20, precise: false)
        wheel(-20)
        XCTAssertEqual(page.scrollOffset.y, 0)
    }

    func testTheFallbackOfThePageHearsAWheelOnceAfterTheRow() throws {
        let view = try load("Media(\"row\").fillWidth().fillHeight()", ["row": "Text(\"row\")"])
        try checkWheelOrder(in: view, ["row", "page"], pageTakesWheel: true)
        XCTAssertFalse(stage.endScroll(.ended))
        heard = []
        XCTAssertTrue(stage.screen.glide(CGPoint(x: 100, y: 100), dx: 0, dy: -5))
        view.shouldScroll = { _ in false }
        XCTAssertFalse(stage.screen.glide(CGPoint(x: 100, y: 100), dx: 0, dy: -5))
        XCTAssertEqual(heard, ["page"])
    }

    func testAPageThatScrollsNeverCallsItsFallbackForARow() throws {
        let page = try self.page(["*": "Text(\"row\")"])
        try listen("page", true)
        for precise in [false, true] {
            wheel(20, precise: precise)
            lift()
            draw(60)
            wheel(-20, precise: precise)
            lift()
        }
        XCTAssertEqual(page.scrollOffset.y, 20)
        XCTAssertEqual(heard, [])
    }

    func testAPageGlidesAndStretchesUnderHostedRows() throws {
        let page = try self.page(["*": "Text(\"row\")"])
        wheel(20)
        XCTAssertLessThan(page.scrollOffset.y, 0)
        lift()
        draw(100)
        XCTAssertEqual(page.scrollOffset.y, 0)
        wheel(-20)
        lift()
        for _ in 0..<10 {
            XCTAssertTrue(stage.screen.glide(CGPoint(x: 100, y: 100), dx: 0, dy: -30))
            draw()
        }
        XCTAssertEqual(page.scrollOffset.y, 320)
    }

    func testTheRowThatComesUnderThePointerIsHovered() throws {
        _ = try self.page(["*": "Rect().fillWidth().fillHeight().onHover { emit(\"over\", hovering) }"])
        mouse(0, 100, 100, 0, 0, 0)
        draw()
        XCTAssertEqual(heard, ["r0 over true"])
        wheel(-120, precise: false)
        draw(2)
        XCTAssertEqual(heard, ["r0 over true", "r0 over false", "r1 over true"])
        wheel(-20)
        lift()
        heard = []
        for _ in 0..<6 {
            _ = stage.screen.glide(CGPoint(x: 100, y: 100), dx: 0, dy: -30)
            draw(2)
        }
        XCTAssertEqual(heard, ["r1 over false", "r2 over true"])
    }

    func testASidewaysSwipeOverARowIsLeftForSwipingBack() throws {
        _ = try self.page(["*": "Text(\"row\")"])
        XCTAssertFalse(stage.screen.scroll(CGPoint(x: 100, y: 100), dx: 30, dy: 0, precise: true))
    }
}
#endif
