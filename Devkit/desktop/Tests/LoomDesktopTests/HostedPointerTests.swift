#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import LoomNavigation
import LoomUI
import XCTest

final class HostedPointerTests: HostedStageTestCase {
    private static let plain = "Rect().fill(\"#00ff00\").fillWidth().fillHeight()"
    private static let busy = """
    VStack(spacing: 0) {
        Rect().frame(width: 100, height: 50).onHover { emit("hover", hovering) }.onMenu { emit("menu", x, y) }.cursor("crosshair").tooltip("kid tip")
        Rect().frame(width: 100, height: 50).onTap { emit("tap") }
    }
    """
    private static let row = """
    VStack(spacing: 0) {
        HStack(spacing: 0) { Media("kid").frame(width: 100, height: 100); Rect().frame(width: 300, height: 100) }
            .onHover { emit("hover", hovering) }.onMenu { emit("menu", x, y, rootX, rootY) }.cursor("pointer").tooltip("row tip")
        Rect().frame(width: 400, height: 200)
    }.fillWidth().fillHeight()
    """

    override func setUpWithError() throws {
        prepareDesktopText()
        try super.setUpWithError()
    }

    @discardableResult
    private func show(_ page: String, _ sources: [String: String]) throws -> LoomView {
        hosted = [:]
        for (name, source) in sources.merging(["page": page], uniquingKeysWith: { $1 }) {
            let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
            view.onEmit = { [weak self] event, values in self?.heard.append(([name, event] + values.map(\.text)).joined(separator: " ")) }
            hosted[name] = view
        }
        for view in hosted.values { view.media = { [weak self] element, _ in self?.hosted[element.style.image].map { LoomViewSlot($0) } } }
        let view = try XCTUnwrap(hosted["page"])
        window.root.addSubview(view)
        view.updateNow()
        draw(3)
        heard = []
        return view
    }

    private func draw(_ frames: Int = 1, step: Double = 0.1) { stageFrames(CGSize(width: 400, height: 300), frames, step: step) }

    private func move(_ x: Float, _ y: Float) -> [String] {
        heard = []
        mouse(0, x, y, 0, 1, 0)
        draw(2)
        return heard
    }

    private func rightClick(_ x: Float, _ y: Float) -> [String] {
        heard = []
        click(x, y, button: 1)
        draw()
        return heard.filter { !$0.contains("hover") }
    }

    private final class Gift: LoomHostedHitShape {
        let mountLayer: LoomHostLayer = SimpleLayer(frame: .zero)
        func mount(in host: LoomHost?) {}
        func update(_ element: Element, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {}
        func takesPointer(at point: CGPoint) -> Bool { point.x < 40 }
    }

    private func gifts(over content: String, hosted: [String: String] = [:]) throws {
        let page = try show("""
        ZStack {
            \(content).fillWidth().fillHeight()
            ZStack {
                Media("gifts").fillWidth().fillHeight().onPress { emit("press") }.onDrag { emit("drag") }.dragThreshold(0)
            }.fillWidth().fillHeight().aboveNatives().hitThrough()
        }.fillWidth().fillHeight()
        """, hosted)
        page.hostedLayers = { $0.style.image == "gifts" ? Gift() : nil }
        draw(3)
    }

    private func pressAndMove(_ x: Float) -> [String] {
        heard = []
        mouse(1, x, 50, 0, 1, 0)
        mouse(0, x + 1, 50, 1, 1, 0)
        mouse(2, x + 1, 50, 0, 1, 0)
        draw()
        return heard
    }

    func testAGapBetweenGiftsLetsThePageTakeATap() throws {
        try gifts(over: #"Rect().onTap { emit("tap") }"#)
        XCTAssertEqual(pressAndMove(80), ["page tap"])
    }

    func testAGapBetweenGiftsLetsAHostedViewTakeATap() throws {
        try gifts(over: #"Media("kid")"#, hosted: ["kid": #"Rect().fillWidth().fillHeight().onTap { emit("tap") }"#])
        XCTAssertEqual(pressAndMove(80), ["kid tap"])
    }

    func testAGiftTakesThePressAndDrag() throws {
        try gifts(over: #"Rect().onTap { emit("tap") }"#)
        let events = pressAndMove(20)
        XCTAssertTrue(events.contains("page press"))
        XCTAssertTrue(events.contains("page drag"))
        XCTAssertFalse(events.contains("page tap"))
    }

    private var cursor: UInt32 { stage.screen.pointerCursorKind }

    func testARowKeepsItsHoverOverTheViewItHosts() throws {
        for kid in [Self.plain, "Media(\"deep\").fillWidth().fillHeight()"] {
            try show(Self.row, ["kid": kid, "deep": Self.plain])
            for (x, y, change) in [(200, 50, ["true"]), (50, 50, []), (60, 60, []), (200, 50, []), (50, 50, []), (50, 200, ["false"]), (50, 50, ["true"])] as [(Float, Float, [String])] {
                XCTAssertEqual(move(x, y), change.map { "page hover \($0)" }, "\(x) \(y)")
            }
            heard = []
            mouse(3, 0, 0, 0, 0, 0)
            draw()
            XCTAssertEqual(heard, ["page hover false"])
            hosted["page"]?.removeFromSuperview()
        }
    }

    func testTheHostedViewHearsItsOwnHoverToo() throws {
        try show(Self.row, ["kid": Self.busy])
        for (x, y, changes) in [(200, 50, ["page hover true"]), (50, 25, ["kid hover true"]), (50, 75, ["kid hover false"]), (50, 25, ["kid hover true"]), (50, 200, ["kid hover false", "page hover false"])] as [(Float, Float, [String])] {
            XCTAssertEqual(move(x, y).sorted(), changes, "\(x) \(y)")
        }
    }

    func testTheCursorOfTheRowStaysOverAViewWithoutOne() throws {
        try show(Self.row, ["kid": Self.busy])
        for (x, y, name) in [(200, 50, "pointer"), (50, 75, "pointer"), (50, 25, "crosshair"), (200, 50, "pointer"), (200, 200, nil)] as [(Float, Float, String?)] {
            _ = move(x, y)
            XCTAssertEqual(cursor, name.map(CursorName.kind) ?? 0, "\(x) \(y)")
        }
    }

    func testTheTooltipOfTheRowShowsOverAViewWithoutOne() throws {
        try show(Self.row, ["kid": Self.busy])
        for (x, y, tip) in [(200, 50, "row tip"), (50, 75, "row tip"), (50, 25, "kid tip"), (50, 75, "row tip"), (50, 200, nil)] as [(Float, Float, String?)] {
            _ = move(x, y)
            draw(2, step: 1)
            XCTAssertEqual(stage.screen.tooltip?.text, tip, "\(x) \(y)")
        }
        _ = move(50, 75)
        draw(2, step: 1)
        _ = rightClick(50, 75)
        XCTAssertNil(stage.screen.tooltip)
    }

    func testARightClickTheHostedViewDoesNotUseOpensTheMenuOfTheRow() throws {
        for (kid, levels) in [(Self.plain, 1), (Self.busy, 1), ("Media(\"deep\").fillWidth().fillHeight()", 2)] {
            try show(Self.row, ["kid": kid, "deep": Self.plain])
            XCTAssertEqual(rightClick(50, 75), ["page menu 50 75 50 75"], "\(levels)")
            XCTAssertEqual(rightClick(200, 75), ["page menu 200 75 200 75"])
            XCTAssertEqual(rightClick(50, 200), [])
            hosted["page"]?.removeFromSuperview()
        }
    }

    func testAHostedViewThatUsesTheRightClickKeepsIt() throws {
        try show(Self.row, ["kid": "Media(\"deep\").fillWidth().fillHeight().onMenu { emit(\"menu\") }", "deep": Self.busy])
        XCTAssertEqual(rightClick(50, 25), ["deep menu 50 25"])
        XCTAssertEqual(rightClick(50, 75), ["kid menu"])
    }

    func testAMenuOfAScrolledAndScaledRowOpensAtThePointer() throws {
        let page = try show("""
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 100); HStack(spacing: 0) { Media("kid").frame(width: 100, height: 100); Rect().frame(width: 100, height: 100) }.onMenu { emit("menu", x, y, rootX, rootY) }.id("row").scale(0.5); Rect().frame(height: 900) } }.frame(width: 200, height: 300).id("page")
        """, ["kid": Self.plain])
        page.frame.origin = CGPoint(x: 40, y: 20)
        draw(2)
        scroll(150, 100, 0, -30, false)
        draw(2)
        let row = try XCTUnwrap(page.element(id: "row")), origin = page.convert(CGPoint.zero, to: nil), offset = try XCTUnwrap(page.element(id: "page")).scrollOffset.y
        XCTAssertEqual(offset, 30)
        let middle = origin.y + 150 - offset, left = origin.x + (page.bounds.width - 200) / 2
        XCTAssertEqual(row.frame.width, 200)
        let x = left + 70, y = middle + 10
        XCTAssertEqual(rightClick(Float(x), Float(y)), ["page menu 40 70 \(Int(x - origin.x)) \(Int(y - origin.y))"])
    }

    func testTheHostsAnswerInTurn() throws {
        try show(Self.row, ["kid": Self.busy, "deep": Self.plain])
        for name in ["kid", "page"] {
            hosted[name]?.onHostSecondaryPointer = { [weak self] event, point in
                guard event.eventKind == .secondaryDown else { return false }
                self?.heard.append("\(name) host \(Int(point.x)) \(Int(point.y))")
                return false
            }
        }
        XCTAssertEqual(rightClick(50, 25), ["kid host 50 25", "kid menu 50 25"])
        XCTAssertEqual(rightClick(50, 75), ["kid host 50 75", "page host 50 75", "page menu 50 75 50 75"])
        hosted["page"]?.onHostSecondaryPointer = { _, _ in true }
        XCTAssertEqual(rightClick(50, 25), ["kid host 50 25", "kid menu 50 25"])
        XCTAssertEqual(rightClick(50, 75), ["kid host 50 75"])
    }

    func testAViewCanPassTheRightClickOverTheViewAroundIt() throws {
        try show(Self.row, ["kid": "Media(\"deep\").fillWidth().fillHeight().onMenu { emit(\"menu\") }", "deep": Self.plain])
        XCTAssertEqual(move(50, 50), ["page hover true"])
        XCTAssertEqual(rightClick(50, 50), ["kid menu"])
        hosted["deep"]?.bypassesLoomParentResponder = true
        XCTAssertEqual(rightClick(50, 50), ["page menu 50 50 50 50"])
        XCTAssertEqual(move(51, 50), [])
    }

    func testAHostedViewThatIsRemovedLeavesNoHoverBehind() throws {
        let page = try show("""
        state shown = true
        on go() { shown = false }
        VStack(spacing: 0) {
            HStack(spacing: 0) { if shown { Media("kid").frame(width: 100, height: 100) }; Rect().frame(width: shown ? 300 : 400, height: 100) }.onHover { emit("hover", hovering) }.cursor("pointer")
            Rect().frame(width: 400, height: 200)
        }.fillWidth().fillHeight()
        """, ["kid": Self.busy])
        XCTAssertEqual(move(50, 25).sorted(), ["kid hover true", "page hover true"])
        XCTAssertEqual(cursor, CursorName.kind("crosshair"))
        heard = []
        _ = page.handle("go", [])
        draw(3)
        XCTAssertEqual(heard, ["kid hover false"])
        XCTAssertEqual(cursor, CursorName.kind("pointer"))
        XCTAssertEqual(move(52, 25), [])
        XCTAssertEqual(move(50, 200), ["page hover false"])
    }

    func testAPageThatIsRemovedEndsTheHoverOfEveryLevel() throws {
        let page = try show(Self.row, ["kid": Self.busy])
        _ = move(50, 25)
        heard = []
        page.removeFromSuperview()
        draw(3)
        XCTAssertEqual(heard.sorted(), ["kid hover false", "page hover false"])
        XCTAssertEqual(cursor, 0)
    }

    func testAViewAboveThePageBlocksWhatIsBelow() throws {
        try show(Self.row, ["kid": Self.busy])
        XCTAssertEqual(move(50, 25).sorted(), ["kid hover true", "page hover true"])
        let sheet = LoomView(document: try LoomCompiler.compile(Self.plain), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        window.root.addSubview(sheet)
        draw(2)
        XCTAssertEqual(move(51, 25).sorted(), ["kid hover false", "page hover false"])
        XCTAssertEqual(cursor, 0)
        XCTAssertEqual(rightClick(50, 25), [])
        XCTAssertEqual(rightClick(50, 75), [])
        XCTAssertEqual(rightClick(90, 90), ["page menu 90 90 90 90"])
        sheet.removeFromSuperview()
        draw(2)
        XCTAssertEqual(rightClick(50, 25), ["kid menu 50 25"])
    }

    func testARaisedCardOfThePageKeepsThePointerFromTheHostedView() throws {
        try show("""
        ZStack { Media("kid").frame(width: 400, height: 300).onHover { emit("hover", hovering) }; Rect().frame(width: 100, height: 100).onTap { emit("card") }.onMenu { emit("card menu") }.cursor("text").aboveNatives() }.frame(width: 400, height: 300)
        """, ["kid": "Rect().fillWidth().fillHeight().onHover { emit(\"hover\", hovering) }.onMenu { emit(\"menu\") }.cursor(\"crosshair\")"])
        XCTAssertEqual(move(20, 20).sorted(), ["kid hover true", "page hover true"])
        XCTAssertEqual(rightClick(20, 20), ["kid menu"])
        XCTAssertTrue(move(200, 150).contains("kid hover false"))
        XCTAssertEqual(cursor, CursorName.kind("text"))
        XCTAssertEqual(rightClick(200, 150), ["page card menu"])
    }

    func testAPageWhoseContentLiesOverItsViewsTakesOnlyWhatItUses() throws {
        let tap = ".onTap { emit(\"tap\") }"
        for (z, part, taken, wheel) in [(0, tap, ["kid tap"], 30), (1, tap, ["page tap"], 0), (1, ".onMenu { emit(\"menu\") }", ["page menu"], 0), (1, "", [], 0), (1, ".hitThrough()", ["kid tap"], 30)] as [(CGFloat, String, [String], CGFloat)] {
            let page = try show("ZStack(alignment: .topLeading) { Media(\"field\").fillWidth().fillHeight(); Rect().fill(\"#80000000\").frame(width: 20, height: 100)\(part) }.fillWidth().fillHeight()", [
                "field": "ZStack(alignment: .topLeading) { Media(\"kid\").frame(width: 100, height: 100) }.fillWidth().fillHeight()",
                "kid": "ScrollView { VStack(spacing: 0) { \(Self.busy)\nRect().frame(width: 100, height: 100) } }.frame(width: 100, height: 100).id(\"list\").onDrop { emit(\"drop\") }",
            ])
            page.contentLayer.zPosition = z
            draw(3)
            XCTAssertEqual(move(50, 25), ["kid hover true"], "\(z) \(part)")
            XCTAssertEqual(cursor, CursorName.kind("crosshair"), "\(z) \(part)")
            XCTAssertEqual(rightClick(50, 25), ["kid menu 50 25"], "\(z) \(part)")
            XCTAssertEqual(pressAndMove(50).last, "kid tap", "\(z) \(part)")
            XCTAssertEqual((pressAndMove(10) + rightClick(10, 75)).filter { !$0.contains("hover") }, taken, "\(z) \(part)")
            stage.screen.files = ["/tmp/a"]
            stage.screen.dropFiles(at: CGPoint(x: 10, y: 50))
            XCTAssertEqual(heard.last, "kid drop", "\(z) \(part)")
            for (x, offset) in [(10, wheel), (50, wheel + 30)] as [(Float, CGFloat)] {
                LoomDesktop.scroll(x, 50, 0, -30, true)
                draw()
                XCTAssertEqual(hosted["kid"]?.element(id: "list")?.scrollOffset.y, offset, "\(z) \(part)")
            }
            page.removeFromSuperview()
        }
    }

    func testAHostedViewThatDeclinesThePointLeavesEverythingToTheRow() throws {
        try show(Self.row, ["kid": Self.busy])
        hosted["kid"]?.allowsHitTest = { _ in false }
        XCTAssertEqual(move(50, 25), ["page hover true"])
        XCTAssertEqual(cursor, CursorName.kind("pointer"))
        XCTAssertEqual(rightClick(50, 25), ["page menu 50 25 50 25"])
    }

    private static let tippedKid = "Rect().fillWidth().fillHeight().onTap { emit(\"tap\") }.tooltip(\"kid tip\")"

    private func showList(_ kid: String, first: String? = nil, row: String = "", passes: Bool = true) throws -> Screen {
        let page = try show("""
        ScrollView { VStack(spacing: 0) {
            for i in range(8) key i { HStack(spacing: 0) { Media("kid\\(i)").frame(width: 100, height: 60); Rect().frame(width: 300, height: 60) }\(row).tooltip("row \\(i)") }
        } }.frame(width: 400, height: 300)
        """, Dictionary(uniqueKeysWithValues: (0..<8).map { ("kid\($0)", $0 == 0 ? first ?? kid : kid) }))
        for (name, view) in hosted where name != "page" { view.passesThroughNonInteractive = passes }
        return try XCTUnwrap(page.surface as? Screen)
    }

    private var tips: [String] {
        stage.screen.nestedScreens.compactMap { $0.tooltip?.text }
    }

    private func rest(_ x: Float, _ y: Float) -> [String] {
        _ = move(x, y)
        draw(3, step: 0.5)
        return tips
    }

    func testAReleaseOverAnotherRowShowsOnlyTheTooltipOfItsView() throws {
        _ = try showList(Self.tippedKid, passes: false)
        _ = rest(50, 30)
        mouse(1, 50, 30, 0, 1, 0)
        mouse(0, 50, 90, 1, 1, 0)
        mouse(2, 50, 90, 0, 1, 0)
        draw(4, step: 0.5)
        XCTAssertEqual(tips, ["kid tip"])
    }

    func testAWheelOverAViewWithATooltipShowsNoneOfTheRow() throws {
        _ = try showList(Self.tippedKid)
        XCTAssertEqual(rest(50, 30), ["kid tip"])
        _ = LoomDesktop.scroll(50, 30, 0, -20, false)
        for _ in 0..<4 {
            draw(1, step: 0.5)
            XCTAssertFalse(tips.contains { $0.hasPrefix("row") }, "\(tips)")
        }
    }

    func testAViewThatScrollsUnderTheRestingPointerIsHoveredInsteadOfItsRow() throws {
        for glides in [false, true] {
            let page = try showList(Self.tippedKid, first: Self.plain)
            XCTAssertEqual(rest(50, 30), ["row 0"])
            LoomDesktop.scroll(50, 30, 0, glides ? -6 : -40, glides)
            if glides { XCTAssertTrue(stage.screen.glide(CGPoint(x: 50, y: 30), dx: 0, dy: -34)) }
            for _ in 0..<4 {
                draw(1, step: 0.5)
                XCTAssertFalse(tips.contains("row 1"), "\(glides) \(tips)")
            }
            XCTAssertEqual(page.runtime.root.scrollOffset.y, 40, "\(glides)")
            XCTAssertEqual(tips, ["kid tip"], "\(glides)")
            hosted["page"]?.removeFromSuperview()
            draw(2)
        }
    }

    func testAPressKeepsItsViewWhenTheRowsMoveUnderIt() throws {
        _ = try showList(Self.tippedKid, first: Self.plain + ".onHover { emit(\"hover\", hovering) }.onTap { emit(\"tap\") }")
        XCTAssertEqual(move(50, 30), ["kid0 hover true"])
        mouse(1, 50, 30, 0, 1, 0)
        LoomDesktop.scroll(50, 30, 0, -40, false)
        heard = []
        draw(3)
        XCTAssertEqual(heard, [])
        mouse(2, 50, 30, 0, 1, 0)
        draw(4, step: 0.5)
        XCTAssertEqual(heard.filter { $0.contains("hover") }, ["kid0 hover false"])
        XCTAssertEqual(tips, ["kid tip"])
    }

    func testRowsThatMoveUnderAPressAreNotHoveredUntilItEnds() throws {
        _ = try showList(Self.plain + ".onTap { emit(\"tap\") }", row: ".onHover { emit(\"hover\", i, hovering) }")
        XCTAssertEqual(move(50, 30), ["page hover 0 true"])
        mouse(1, 50, 30, 0, 1, 0)
        heard = []
        for step: Float in [-40, -10] {
            LoomDesktop.scroll(50, 30, 0, step, false)
            draw(4, step: 0.5)
            XCTAssertEqual(tips, [])
            XCTAssertEqual(heard, [])
        }
        mouse(2, 50, 30, 0, 1, 0)
        draw(4, step: 0.5)
        XCTAssertEqual(heard.filter { $0.contains("hover") }, ["page hover 0 false", "page hover 1 true"])
        XCTAssertEqual(tips, ["row 1"])
    }

    func testAHostedViewThatMovesUnderTheRestingPointerShowsTheTooltipThere() throws {
        for (space, tip) in [(20, "low"), (40, "high"), (80, "New")] {
            let page = try show("""
            state space = 0
            VStack(spacing: 0) { Rect().frame(width: 400, height: space).tooltip("New"); Media("kid").frame(width: 400, height: 80); Spacer() }
            """, ["kid": "VStack(spacing: 0) { Rect().fillWidth().frame(height: 40).tooltip(\"high\"); Rect().fillWidth().frame(height: 40).tooltip(\"low\") }"])
            XCTAssertEqual(rest(50, 70), ["low"])
            page.runtime.set("space", .int(space))
            draw(4, step: 0.5)
            XCTAssertEqual(stage.screen.tooltip?.text, tip)
            page.removeFromSuperview()
            draw(2)
        }
    }

    func testThePointerRestsAsAnotherHostedViewTakesThePlaceOfTheFirst() throws {
        let page = try show("""
        state gap = 80
        VStack(spacing: 0) { Rect().frame(width: 400, height: gap); Media("a").frame(width: 400, height: 80); Media("b").frame(width: 400, height: 80); Spacer() }
        """, Dictionary(uniqueKeysWithValues: ["a", "b"].map { ($0, "Rect().fillWidth().fillHeight().tooltip(\"\($0)\").hoverColor(.red).onHover { emit(\"hover\", hovering) }") }))
        XCTAssertEqual(rest(50, 110), ["a"])
        heard = []
        page.runtime.set("gap", .int(0))
        draw(4, step: 0.5)
        XCTAssertEqual(tips, ["b"])
        XCTAssertEqual(stage.screen.tooltip?.text, "b")
        XCTAssertNil((hosted["a"]?.surface as? Screen)?.highlighted)
        XCTAssertNotNil((hosted["b"]?.surface as? Screen)?.highlighted)
        XCTAssertEqual(heard, [])
        XCTAssertEqual(move(51, 110), ["a hover false", "b hover true"])
    }

    func testTheTooltipOfARemovedViewIsNotPaintedAgain() throws {
        let page = try show("""
        state shown = true
        on go() { shown = false }
        VStack(spacing: 0) { if shown { Media("kid").frame(width: 100, height: 100) }; Rect().frame(width: 100, height: 100) }.frame(width: 400, height: 300, alignment: .topLeading)
        """, ["kid": "Rect().fillWidth().fillHeight().tooltip(\"kid tip\")"])
        XCTAssertEqual(rest(50, 50), ["kid tip"])
        var frames = 0
        let shown = try picture { frames += 1 }
        let last = frames
        let first = try picture {
            frames -= 1
            if frames == 0 { _ = page.handle("go", []) }
        }
        XCTAssertGreaterThan(last, 0)
        XCTAssertNotEqual(first, shown)
        XCTAssertEqual(first, try picture())
    }

    private func picture(_ beforeFrame: @escaping () -> Void = {}) throws -> Data {
        try paintedData(CGSize(width: 400, height: 300)) { _ in
            beforeFrame()
            self.draw()
        }
    }

    private func showACircle() throws -> CGPoint {
        try show("Media(\"kid\").frame(width: 100, height: 100)", ["kid": Self.plain])
        let kid = try XCTUnwrap(hosted["kid"]), page = try XCTUnwrap(hosted["page"])
        kid.nextResponder = page
        page.nextResponder = kid
        return kid.convert(CGPoint(x: 50, y: 50), to: nil)
    }

    func testViewsThatNameEachOtherEndThePinch() throws {
        let point = try showACircle()
        for (name, view) in hosted {
            view.onHostMagnify = { [weak self] _ in
                self?.heard.append(name)
                return false
            }
        }
        stage.screen.pinch(point, by: 0, .began)
        XCTAssertEqual(Array(heard.prefix(2)), ["kid", "page"])
        XCTAssertLessThanOrEqual(heard.count, 4)
        stage.screen.pinch(point, by: 0, .ended)
        XCTAssertLessThanOrEqual(heard.count, 8)
    }

    func testViewsThatNameEachOtherEndTheTurn() throws {
        let point = try showACircle()
        for phase in [Screen.Pinch.began, .changed, .ended] { stage.screen.twist(point, by: 1, phase) }
    }

    func testViewsThatNameEachOtherEndTheRightClick() throws {
        let point = try showACircle()
        for (name, view) in hosted {
            view.onHostSecondaryPointer = { [weak self] event, _ in
                if event.eventKind == .secondaryDown { self?.heard.append(name) }
                return false
            }
        }
        let asked = rightClick(Float(point.x), Float(point.y))
        XCTAssertEqual(Array(asked.prefix(2)), ["kid", "page"])
        XCTAssertLessThanOrEqual(asked.count, 4)
    }

    func testARightClickOnSelectedTextUnderAHostedViewKeepsTheSelection() throws {
        for kid in ["", "; Media(\"kid\").frame(width: 100, height: 100)"] {
            let view = try show("ZStack(alignment: .topLeading) { Text(\"wonderfulwonderfulwonderful\").fontSize(30).selectable()\(kid) }.frame(width: 400, height: 300, alignment: .topLeading)", ["kid": Self.plain])
            for clicks: UInt32 in [1, 2] { click(200, 18, clicks: clicks) }
            draw(2)
            let page = try XCTUnwrap(view.surface as? Screen)
            XCTAssertEqual(page.painter.selection?.selected, "wonderfulwonderfulwonderful")
            _ = rightClick(50, 18)
            XCTAssertEqual(page.painter.selection?.selected, "wonderfulwonderfulwonderful", kid)
            view.removeFromSuperview()
            draw(2)
        }
    }

    func testARightClickAHostedViewUsesEndsTheSelectionOfEveryViewAroundIt() throws {
        let link = "Text(\"[wonderful](https://example.com)\").markdown().fontSize(30).selectable()"
        let around = "ZStack(alignment: .topLeading) { Text(\"wonderfulwonderfulwonderful\").fontSize(30).selectable(); Media(\"kid\").frame(width: 100, height: 100) }.frame(width: 400, height: 300, alignment: .topLeading)"
        for (kid, deep) in [(link, Self.plain), (Self.plain + ".onMenu { emit(\"menu\") }", Self.plain), ("ZStack(alignment: .topLeading) { \(link); Media(\"deep\").frame(width: 100, height: 100) }", Self.plain)] {
            let view = try show(around, ["kid": kid, "deep": deep])
            for clicks: UInt32 in [1, 2] { click(200, 18, clicks: clicks) }
            draw(2)
            let page = try XCTUnwrap(view.surface as? Screen), hosted = try XCTUnwrap(self.hosted["kid"]?.surface as? Screen)
            XCTAssertEqual(page.painter.selection?.selected, "wonderfulwonderfulwonderful")
            let heard = rightClick(50, 18)
            XCTAssertNil(page.painter.selection, kid)
            XCTAssertEqual(hosted.painter.selection?.selected, kid.contains("example.com") ? "wonderful" : nil, kid)
            XCTAssertEqual(heard, kid.contains("onMenu") ? ["kid menu"] : [])
            click(390, 290)
            view.removeFromSuperview()
            draw(2)
        }
    }

    func testRowsUnderARestingPointerHearTheirHoverWhileThePageScrolls() throws {
        try show("ScrollView { VStack(spacing: 0) { for i in range(10) { HStack { Media(\"kid\\(i)\").fillWidth().fillHeight() }.fillWidth().frame(height: 100).onHover { emit(\"hover\", i, hovering) } } } }.fillWidth().fillHeight().id(\"page\")",
                 Dictionary(uniqueKeysWithValues: (0..<10).map { ("kid\($0)", Self.plain) }))
        XCTAssertEqual(move(100, 50), ["page hover 0 true"])
        heard = []
        scroll(100, 50, 0, -100, false)
        draw(3)
        XCTAssertEqual(heard, ["page hover 0 false", "page hover 1 true"])
        XCTAssertEqual(move(101, 50), [])
    }

    func testARightClickThePageUsesEndsTheSelectionOfTheHostedView() throws {
        try show("""
        ZStack(alignment: .topLeading) {
            VStack(alignment: .leading, spacing: 0) { Rect().frame(width: 100, height: 60); Text("[wonderful](https://example.com)").markdown().fontSize(30).selectable() }
            Media("kid").frame(width: 100, height: 100)
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """, ["kid": "VStack(alignment: .leading, spacing: 0) { Text(\"hosted\").fontSize(20).selectable(); Rect().frame(width: 100, height: 60) }"])
        for clicks: UInt32 in [1, 2] { click(20, 12, clicks: clicks) }
        draw(2)
        let page = try XCTUnwrap(hosted["page"]?.surface as? Screen), kid = try XCTUnwrap(hosted["kid"]?.surface as? Screen)
        XCTAssertEqual(kid.painter.selection?.selected, "hosted")
        _ = rightClick(50, 78)
        XCTAssertEqual(page.painter.selection?.selected, "wonderful")
        XCTAssertNil(kid.painter.selection)
    }

    func testAHeldPressChangesNoHoverOfTheRowUntilItEnds() throws {
        try show(Self.row, ["kid": Self.busy])
        _ = move(50, 75)
        heard = []
        mouse(1, 50, 75, 0, 1, 0)
        mouse(0, 50, 200, 1, 1, 0)
        draw()
        XCTAssertEqual(heard, [])
        mouse(2, 50, 200, 0, 1, 0)
        draw()
        XCTAssertEqual(heard, ["page hover false"])
    }

    func testRowsThatChangeUnderARestingPointerAskForNoFrameOfTheirOwn() throws {
        let page = try show("""
        state n = 1
        on go() { n = n + 1 }
        VStack(spacing: 0) {
            HStack(spacing: 0) { Media("kid").frame(width: 100, height: 60); Rect().frame(width: 300, height: 60) }.onHover { emit("hover", hovering) }
            List { for i in range(n) key i { Text("\\(i)").frame(height: 20) } }.frame(width: 400, height: 200)
        }.frame(width: 400, height: 300)
        """, ["kid": Self.plain])
        XCTAssertEqual(move(50, 30), ["page hover true"])
        let screen = try XCTUnwrap(stage.screen), asks = screen.asksForFrame
        defer { screen.asksForFrame = asks }
        var frames = 0
        screen.asksForFrame = { frames += 1 }
        for _ in 0..<5 {
            _ = page.handle("go", [])
            draw(2)
        }
        XCTAssertEqual(frames, 0)
        XCTAssertEqual(heard, ["page hover true"])
    }

    func testRowsMovedByAnAnimatedInsertUnderARestingPointerHearTheirHover() throws {
        let page = try show("""
        state items = [1, 2, 3, 4, 5]
        on go() { withAnimation(0.3) { items = [0] + items } }
        List(spacing: 0) { for i in items key i { Rect().frame(width: 400, height: 50).onHover { emit("hover", i, hovering) } } }.frame(width: 400, height: 300, alignment: .topLeading)
        """, [:])
        XCTAssertEqual(move(50, 125), ["page hover 3 true"])
        XCTAssertTrue((page.surface as? Screen)?.drawsRustPage == true)
        heard = []
        _ = page.handle("go", [])
        draw(10)
        XCTAssertEqual(heard, ["page hover 3 false", "page hover 2 true"])
    }

    func testARestingPointerOverAHostedViewAsksForNoFrames() throws {
        try show(Self.row, ["kid": Self.plain])
        _ = move(50, 50)
        draw(20, step: 1)
        let screens = [stage.screen] + stage.screen.nestedScreens
        for i in 1...20 {
            mouse(0, 50 + Float(i % 5), 50, 0, 1, 0)
            XCTAssertFalse(screens.contains(where: \.awaitsFrame), "\(i)")
        }
    }
}
#endif
