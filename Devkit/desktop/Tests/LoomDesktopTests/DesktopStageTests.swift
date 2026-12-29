@testable import LoomDesktop
@_spi(PixelProof) @testable import LoomRenderer
import CLoomHost
import LoomAudio
import LoomCompiler
@testable import LoomCore
import LoomNavigation
@testable import LoomTools
@_spi(LoomTools) @testable import LoomUI
#if LOOM_PLATFORM_SERVICES
import PlatformServices
#endif
import XCTest

final class DesktopStageTests: LayerWindowTestCase {
    func testHostedLayerDepthSinksItsView() {
        let view = LoomLayerView(SimpleLayer())
        XCTAssertFalse(DesktopStage.isSunk(view))
        view.hosted.zPosition = -1
        XCTAssertTrue(DesktopStage.isSunk(view))
    }

    func testPictureCacheReleasesDetachedSource() throws {
        final class Source: LoomImageSource {
            var requests = 0
            func handles(_ name: String) -> Bool { true }
            func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
                requests += 1
                return nil
            }
        }
        let (_, view, stage) = try makeStage("Rect()", size: CGSize(width: 60, height: 40), title: "Picture")
        weak var marker: Source?
        do {
            let source = Source()
            marker = source
            view.images = source
            for _ in 0..<2 { _ = stage.loads("image", view.bounds.size, mode: "fit", of: view) }
            XCTAssertEqual(source.requests, 1)
            view.images = nil
        }
        withExtendedLifetime(stage) { XCTAssertNil(marker) }
    }

    func testContentStandsUnderTheBarOfAWindowWithItsOwnFrame() {
        let size = CGSize(width: 900, height: 640)
        XCTAssertEqual(DesktopStage.content(of: size, under: 36), CGRect(x: 0, y: 36, width: 900, height: 604))
        XCTAssertEqual(DesktopStage.content(of: size, under: 0), CGRect(origin: .zero, size: size))
        XCTAssertEqual(DesktopStage.content(of: CGSize(width: 100, height: 20), under: 36), CGRect(x: 0, y: 36, width: 100, height: 0))
    }

    private final class Page: LoomScreenHost {
        let document: LoomView
        var events: [String] = []

        init(_ name: String, _ document: Document, _ context: LoomUIContext, state: [String: Value] = [:]) {
            self.document = LoomView(document: document, context: context, initialState: state, trust: .app, rendersInitially: false)
            super.init()
            barTitle = name
            didSetReady = true
        }

        override func defaultInitializer() -> LoomPlatformView {
            document.frame = _frameRect
            return document
        }

        override var enableBack: Bool { true }
        override func viewDidAppear(_ animated: Bool) { super.viewDidAppear(animated); events.append("shown") }
        override func viewDidDisappear(_ animated: Bool) { super.viewDidDisappear(animated); events.append("hidden") }
    }

    private final class Pane: LoomHostView, NativePane {
        var coverage = (areas: [CGRect](), isReachable: true)
        var places: [String] = []
        func place(_ frame: CGRect, clip: CGRect, in window: UInt32) { places.append([frame, clip].map { "\(Int($0.minX)),\(Int($0.minY)) \(Int($0.width))x\(Int($0.height))" }.joined(separator: " in ")) }
        func unplace() { places.append("gone") }
        var steps: [Int32] = []
        func takeFocus(step: Int32) {
            window?.makeFirstResponder(self)
            steps.append(step)
        }
    }

    private typealias Click = DesktopInputEvent

    private func makeStage(_ source: String, size: CGSize, title: String, frame: CGRect? = nil) throws -> (window: LoomViewWindow, view: LoomView, stage: DesktopStage) {
        let window = LoomViewWindow(size: size)
        let view = try hosted(source, frame ?? window.root.bounds)
        window.root.addSubview(view)
        return (window, view, try DesktopStage(window, title: title))
    }

    private func slotted(_ source: String) throws -> (stage: DesktopStage, view: LoomView, slot: LoomViewSlot) {
        let window = LoomViewWindow(size: CGSize(width: 100, height: 100)), slot = LoomViewSlot(LoomHostView(frame: .zero))
        prepareDesktopText()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: window.root.bounds, media: { _, _ in slot }, trust: .app)
        window.root.addSubview(view)
        return (try DesktopStage(window, title: "Slot"), view, slot)
    }

    func testADelayedActionOfAPageThatLeftDoesNotRunWhenThePageIsBack() throws {
        let (stage, view, _) = try slotted("state ticks = 0\non run { after(1) { ticks += 1 } every(1) { ticks += 1 } }\nText(str(ticks))")
        let root = try XCTUnwrap(view.superview), size = CGSize(width: 100, height: 100)
        func draw(_ time: Double) { stage.draw(in: size, at: time) }
        draw(0)
        XCTAssertTrue(view.runtime.handle("run", []))
        draw(1.5)
        XCTAssertEqual(view.runtime.value(of: "ticks"), .int(2))
        XCTAssertTrue(view.runtime.handle("run", []))
        view.removeFromSuperview()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        draw(5)
        root.addSubview(view)
        draw(6)
        draw(9)
        XCTAssertEqual(view.runtime.value(of: "ticks"), .int(2))
    }

    func testDetachedPagerPageHidesItsNativeViewAndClipsAttachedPages() throws {
        let source = "state page = 0\nZStack(alignment: .topLeading) { Rect().frame(width: 10, height: 10).opacity(page > 0 ? 0.5 : 1).animation(duration: 5)\nPager(selection: $page) { Media(\"a\").frame(width: 140, height: 100); Media(\"b\").fillWidth().fillHeight(); Media(\"c\").fillWidth().fillHeight() }.frame(width: 100, height: 100).margin(leading: 20) }.fillWidth().fillHeight()"
        let size = CGSize(width: 240, height: 100), clip = CGRect(x: 20, y: 0, width: 100, height: 100)
        #if os(Linux) || os(Windows)
        let modes = [false, true], setRust = { (on: Bool) in self.hold(RustHostedPage.isOn, on) { RustHostedPage.isOn = $0 } }, checkRust = { (s: Screen?, on: Bool) in XCTAssertEqual(s?.drawsRustPage, on || RustHostedPage.rustOnly) }
        #else
        let modes = [false], setRust: (Bool) -> Void = { _ in }, checkRust: (Screen?, Bool) -> Void = { _, _ in }
        #endif
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        for inRust in modes {
            LoomStandardLibrary.reduceMotionOverride = false
            setRust(inRust)
            hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
            prepareDesktopText()
            let window = LoomViewWindow(size: size), pages = (0..<3).map { _ in LoomHostView(frame: .zero) }
            let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: window.root.bounds, media: { e, _ in LoomViewSlot(pages[["a", "b", "c"].firstIndex(of: e.style.image) ?? 0]) }, trust: .app)
            window.root.addSubview(view)
            let stage = try DesktopStage(window, title: "Pager")
            func turn(_ page: Int, _ times: [Double]) {
                view.runtime.set("page", .int(page))
                for time in times { stage.draw(in: size, at: time) }
            }
            stage.draw(in: size, at: 0)
            checkRust(view.surface as? Screen, inRust)
            XCTAssertEqual(pages.map(\.viewport), [clip, .null, .null])
            XCTAssertNil(pages[1].hitTest(CGPoint(x: 150, y: 50)))
            turn(1, [0.1])
            XCTAssertEqual(pages[0].frame.minX, 20, accuracy: 0.5)
            stage.draw(in: size, at: 0.15)
            XCTAssertTrue(pages[0].frame.minX < 20 && pages[0].frame.minX > -80)
            XCTAssertEqual(pages[1].frame.minX, pages[0].frame.minX + 100, accuracy: 0.5)
            turn(2, [0.2, 0.25])
            XCTAssertEqual(pages.map(\.viewport), [.null, clip, clip])
            if inRust { stage.draw(in: size, at: 1.0) } else { stage.arrange(in: size, scale: 1, time: 1.0) }
            XCTAssertEqual(pages[2].frame, clip)
            XCTAssertEqual(pages.map(\.viewport), [.null, .null, clip])
            XCTAssertEqual(pages.map(\.superview), [view, view, view])
            LoomStandardLibrary.reduceMotionOverride = true
            turn(0, [2.0])
            turn(1, [2.1])
            XCTAssertEqual(pages.map(\.viewport), [.null, clip, .null])
            XCTAssertNil(pages[0].hitTest(CGPoint(x: 40, y: 50)))
        }
    }

    func testTheHostHearsOfAChangeMadeInAFrame() throws {
        let wasOn = RustHostedPage.isOn
        defer { RustHostedPage.isOn = wasOn }
        for inRust in [false, true] {
            RustHostedPage.isOn = inRust
            let (stage, view, slot) = try slotted("import time\nstate late = false\nstate told = false\nstate drawn = 0 from time.frame()\non run { after(1) { late = true } }\nMedia(late ? \"after\" : \"before\").frame(width: 20, height: 10)")
            var heard: [Value?] = [], shown: [String] = []
            slot.onUpdate = { shown.append($0.style.image) }
            view.onUpdate = { _ in
                heard.append(view.runtime.value(of: "late"))
                view.runtime.set("told", .bool(true))
            }
            XCTAssertTrue(view.runtime.handle("run", []))
            for time in [0, 1.5, 1.6, 1.7, 1.8] {
                stage.draw(in: CGSize(width: 100, height: 100), at: time)
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
            }
            XCTAssertEqual(heard, [.bool(true), .bool(true)])
            if !inRust { XCTAssertEqual(shown, ["after"]) }
        }
    }

    private func drawFrames(of stage: DesktopStage) {
        for _ in 0 ..< 3 { stage.draw(in: CGSize(width: 100, height: 100)) }
    }

    func testAMeasuredFrameReachesTheDocumentAndItsSlotBeforeTheFirstFrame() throws {
        let (stage, view, slot) = try slotted("""
        state size = nil
        state log = []
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 40, height: 30).geometry($size).onAppear { log = log + ["in"] }
            Rect().frame(width: 10, height: size?.width ?? 5)
            Media("slot").frame(width: 20, height: 10).id("slot")
        }
        """)
        XCTAssertEqual(view.runtime.value(of: "log"), .list([.string("in")]))
        XCTAssertEqual(slot.view.frame, CGRect(x: 0, y: 80, width: 20, height: 10))
        drawFrames(of: stage)
        XCTAssertEqual(view.runtime.value(of: "log"), .list([.string("in")]))
        XCTAssertEqual(slot.view.frame, view.rect(of: try XCTUnwrap(view.element(id: "slot"))))
        XCTAssertEqual(slot.view.frame.minY, 80)
    }

    func testASlotMovesWithTheAnimatedOffsetOfAViewAroundIt() throws {
        let (stage, view, slot) = try slotted("""
        state y = 40
        on go(animated) { if animated { withAnimation(0.2) { y = 0 } } else { y = 40 } }
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Media("slot").frame(width: 20, height: 10) }.frame(width: 40, height: 30).cornerRadius(6).clip().offset(y: y)
        }.fillWidth().fillHeight()
        """)
        let clock = LoomHostMotion.now, start = HeldClock.start
        defer { LoomHostMotion.now = clock }
        func draw(at time: Double) {
            LoomHostMotion.now = { start + time }
            stage.draw(in: CGSize(width: 100, height: 100), at: time)
        }
        draw(at: 0)
        XCTAssertEqual(slot.view.shownFrame.minY, 40)
        XCTAssertNil(slot.view.slid)
        XCTAssertTrue(view.runtime.handle("go", [.bool(true)]))
        view.updateNow()
        draw(at: 0)
        draw(at: 0.1)
        let shown = slot.view.shownFrame.minY
        XCTAssertGreaterThan(shown, 5)
        XCTAssertLessThan(shown, 35)
        XCTAssertEqual(slot.view.shownClips.viewport?.minY ?? -1, shown, accuracy: 0.001, "what clips it moves with it")
        XCTAssertEqual(slot.view.shownClips.rounded.map(\.rect.minY), [shown], "and so do its round corners")
        draw(at: 0.3)
        XCTAssertEqual(slot.view.shownFrame.minY, 0)
        XCTAssertTrue(view.runtime.handle("go", [.bool(false)]))
        view.updateNow()
        draw(at: 0.4)
        XCTAssertEqual(slot.view.shownFrame.minY, 40, "a change without an animation is there at once")
    }

    func testATimePickerTakesTheFocusOfItsView() throws {
        let (stage, view, _) = try slotted("TimePicker(time: [\"hours\": 9, \"minutes\": 5]).frame(width: 90, height: 30).id(\"time\")")
        drawFrames(of: stage)
        XCTAssertTrue(view.surface.focusInput(try XCTUnwrap(view.element(id: "time")), selectAll: false))
        XCTAssertNotNil((view.surface as? Screen)?.painter.timeEntry)
    }

    func testASlotFollowsAScrollAndWhatTheDocumentDerivesFromIt() throws {
        let (stage, view, slot) = try slotted("""
        state y = 0
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 10, height: y > 0 ? 20 : 10)
            ScrollView(offset: $y) {
                Media("slot").frame(width: 20, height: 10).id("slot")
                Rect().frame(width: 10, height: 400)
            }.grow().id("list")
        }
        """)
        drawFrames(of: stage)
        XCTAssertEqual(slot.view.frame.minY, 10)
        stage.screen.scroll(CGPoint(x: 50, y: 60), dx: 0, dy: -30, precise: true)
        drawFrames(of: stage)
        XCTAssertEqual(try XCTUnwrap(view.element(id: "list")).scrollOffset.y, 30)
        XCTAssertEqual(slot.view.frame.minY, -10)
        XCTAssertEqual(slot.view.frame, view.rect(of: try XCTUnwrap(view.element(id: "slot"))))
        XCTAssertEqual(slot.view.viewport, CGRect(x: 0, y: 20, width: 100, height: 80))
        XCTAssertFalse(view.slotsLag)
    }

    func testASlotShowsAndTakesClicksOnlyInsideItsList() throws {
        let (stage, view, slot) = try slotted("""
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 10, height: 20)
            ScrollView {
                Media("slot").frame(width: 20, height: 40)
                Rect().frame(width: 10, height: 400)
            }.grow()
        }
        """)
        slot.view.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        drawFrames(of: stage)
        XCTAssertTrue(view.hitTest(CGPoint(x: 5, y: 30)) === slot.view)
        stage.screen.scroll(CGPoint(x: 50, y: 60), dx: 0, dy: -30, precise: true)
        drawFrames(of: stage)
        XCTAssertEqual(slot.view.frame, CGRect(x: 0, y: -10, width: 20, height: 40))
        XCTAssertFalse(view.hitTest(CGPoint(x: 5, y: 10)) === slot.view)
        XCTAssertTrue(view.hitTest(CGPoint(x: 5, y: 25)) === slot.view)
        let shown = (stage.screen.runtime.value(of: "views")?.asList ?? []).compactMap(\.fields).filter { $0["fill"]?.asString?.isEmpty == false }
        XCTAssertEqual(shown.last?["y"], .double(20))
        XCTAssertEqual(shown.last?["clipHeight"], .double(10))
        stage.screen.scroll(CGPoint(x: 50, y: 60), dx: 0, dy: -60, precise: true)
        drawFrames(of: stage)
        XCTAssertFalse((stage.screen.runtime.value(of: "views")?.asList ?? []).compactMap(\.fields).contains { $0["fill"] == shown.last?["fill"] })
    }

    func testEveryRowScrolledIntoALongListHasItsSlotInPlace() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        prepareDesktopText()
        let window = LoomViewWindow(size: CGSize(width: 100, height: 100))
        let source = "ScrollView { List { for i in range(200) key i { Media(\"row\").frame(width: 20, height: 20).id(\"r\\(i)\") } } }"
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: window.root.bounds, media: { _, _ in LoomViewSlot(LoomHostView(frame: .zero)) }, trust: .app)
        window.root.addSubview(view)
        let stage = try DesktopStage(window, title: "List")
        drawFrames(of: stage)
        XCTAssertNil(view.element(id: "r40"))
        stage.screen.scroll(CGPoint(x: 50, y: 60), dx: 0, dy: -800, precise: true)
        drawFrames(of: stage)
        for row in 40 ..< 45 {
            let element = try XCTUnwrap(view.element(id: "r\(row)")), slot = try XCTUnwrap(view.nativeView(for: element))
            XCTAssertEqual(slot.frame, CGRect(x: 0, y: CGFloat(row - 40) * 20, width: 100, height: 20))
            XCTAssertTrue(slot.superview === view)
        }
        XCTAssertFalse(view.slotsLag)
    }

    func testAPageCanBeDrawnBehindTheKeyboard() throws {
        let view = LoomView(document: try LoomCompiler.compile("Media(\"mark\").frame(width: 40, height: 20).margin(top: 700)"), context: context(.standard), frame: CGRect(origin: .zero, size: size), trust: .app)
        try show(view)
        window.coveredHeight = 200
        let screen = try XCTUnwrap(view.surface as? Screen)
        for (below, reach) in [(0, 600.0), (200, 800), (0, 600)] {
            view.drawsBelow = CGFloat(below)
            draw()
            XCTAssertEqual([window.root.frame.height, window.coveredHeight], [600, 200])
            XCTAssertEqual(shown("id").last?["clipHeight"], .double(reach))
            XCTAssertEqual(try XCTUnwrap(screen.hostedPage?.presentedArt()).filter { $0.name == "mark" }.map { $0.place.ty }, below > 0 ? [700] : [])
        }
    }

    func testAPaneGetsTheKeysAndAPressBesideItEndsThat() throws {
        let window = LoomViewWindow(size: CGSize(width: 200, height: 100)), pane = Pane(frame: CGRect(x: 10, y: 10, width: 50, height: 50))
        let stage = try DesktopStage(window, title: "Panes")
        XCTAssertFalse(stage.takesKey("tab", modifiers: 0))
        window.root.addSubview(pane)
        stage.arrange(in: CGSize(width: 200, height: 100), scale: 1, time: 0)
        XCTAssertFalse(stage.takesKey("tab", modifiers: 2))
        XCTAssertTrue(stage.takesKey("tab", modifiers: 0))
        XCTAssertTrue(window.focusTarget === pane)
        _ = stage.takesMouse(0, CGPoint(x: 150, y: 50), button: 0)
        XCTAssertTrue(window.focusTarget === pane)
        _ = stage.takesMouse(1, CGPoint(x: 150, y: 50), button: 0)
        XCTAssertNil(window.focusTarget)
        let host = TestRenderWindow()
        host.stage = stage
        defer { Screen.isWindowActive = loom_host_active }
        stage.follow(active: true)
        XCTAssertTrue(stage.takesKey("tab", modifiers: 1))
        for isActive in [true, false, true, true] {
            Screen.isWindowActive = { isActive }
            host.perform(DesktopStage.followPresence)
        }
        XCTAssertEqual(pane.steps, [1, -1, 0])
        pane.isHidden = true
        window.makeFirstResponder(nil)
        stage.arrange(in: CGSize(width: 200, height: 100), scale: 1, time: 0)
        XCTAssertFalse(stage.takesKey("tab", modifiers: 0))
    }

    func testAnUntrustedViewStopsAtTheElementLimitOfItsContext() throws {
        var limited = context(.standard)
        limited.maximumElements = 64
        let document = try LoomCompiler.compile("VStack { for i in range(500) key i { Rect() } }")
        let runtime = LoomView(document: document, context: limited, frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .untrusted).runtime
        XCTAssertNotNil(runtime.exceeded)
        XCTAssertLessThanOrEqual(runtime.liveElements, 64)
    }

    func testAPaneFollowsItsPlaceInPixelsUntilItLeaves() throws {
        let window = LoomViewWindow(size: CGSize(width: 200, height: 100)), box = LoomHostView(frame: CGRect(x: 10, y: 20, width: 100, height: 50))
        let pane = Pane(frame: CGRect(x: 0, y: -10, width: 100, height: 80))
        window.root.addSubview(box)
        box.addSubview(pane)
        var stage: DesktopStage? = try DesktopStage(window, title: "Panes")
        func arrange() { stage?.arrange(in: CGSize(width: 200, height: 100), scale: 2, time: 0) }
        arrange()
        XCTAssertEqual(pane.places, ["20,20 200x160 in 20,40 200x100"])
        box.isHidden = true
        for _ in 0..<2 { arrange() }
        XCTAssertEqual(pane.places.count, 2)
        XCTAssertEqual(pane.places.last, "gone")
        box.isHidden = false
        arrange()
        stage = nil
        XCTAssertEqual(pane.places.suffix(2), ["20,20 200x160 in 20,40 200x100", "gone"])
    }

    func testAPageIsCutWhereAMenuOrANoticeIsDrawnOverIt() throws {
        size = CGSize(width: 200, height: 100)
        let pane = Pane(frame: CGRect(origin: .zero, size: size)), upper = Pane(frame: pane.frame)
        let panel = LoomMenuPanel(content: LoomHostView(frame: CGRect(x: 0, y: 0, width: 30, height: 20)), backdrop: .veil, fill: .white)
        func cuts(by menu: EditMenu? = nil) -> [CGRect] {
            stage.screen.painter.menu = menu
            stage.arrange(in: size, scale: 2, time: 0)
            return pane.coverage.areas
        }
        try openWindow("Panes", with: pane, panel, upper)
        XCTAssertEqual(cuts(), [CGRect(x: 0, y: 0, width: 60, height: 40)])
        XCTAssertEqual(upper.coverage.areas, [], "what lies under the page")
        let notice = LoomModalView.present(LoomHostView(frame: .zero), size: CGSize(width: 60, height: 40), in: window.root, animated: false), menu = EditMenu(at: .zero, enabled: [], in: size)
        XCTAssertEqual(cuts(), [CGRect(x: 0, y: 0, width: 60, height: 40), CGRect(x: 140, y: 60, width: 120, height: 80)])
        XCTAssertTrue(pane.coverage.isReachable)
        XCTAssertEqual(cuts(by: menu), [CGRect(x: 0, y: 0, width: 60, height: 40), CGRect(x: 140, y: 60, width: 120, height: 80), menu.frame.applying(.init(scaleX: 2, y: 2))])
        XCTAssertFalse(pane.coverage.isReachable)
        press(CGPoint(x: 190, y: 90))
        XCTAssertNil(stage.screen.painter.menu)
        XCTAssertTrue(pane.coverage.isReachable)
        panel.removeFromSuperview()
        notice.close(.noneDelayed(0))
        XCTAssertEqual(cuts(), [])
    }

    func testShownOpacityCarriesAnInterruptedFadeIntoItsReplacement() throws {
        let source = """
            state captured = -1.0
            ZStack {
                if captured < 0 {
                    Rect().frame(width: 20, height: 20)
                        .keyframes(opacity: [0, 1], duration: 0.2, curve: "easeOut", since: 1).id("item")
                } else {
                    Rect().frame(width: 20, height: 20).opacity(0)
                        .keyframes(opacity: [captured, 0], duration: 0.2, curve: "easeOut", since: 1.1).id("item")
                }
            }.opacity(0.5)
            """
        let view = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 1 }
        func draw(_ time: Double) { screen.frame(view.frame.size, scale: 1, time: time) }
        draw(0)
        let item = try XCTUnwrap(view.element(id: "item"))
        XCTAssertEqual(view.shownOpacity(of: item), 0)
        draw(0.1)
        let captured = try XCTUnwrap(view.shownOpacity(of: item))
        XCTAssertEqual(captured, LoomTimingCurve(.named("easeOut")).value(at: 0.5), accuracy: 0.001)
        XCTAssertEqual(view.shownOpacity(of: item), captured)
        view.runtime.set("captured", .double(captured))
        draw(0.1)
        let copy = try XCTUnwrap(view.element(id: "item"))
        XCTAssertEqual(view.shownOpacity(of: item), 1)
        XCTAssertEqual(try XCTUnwrap(view.shownOpacity(of: copy)), captured, accuracy: 0.001)
        draw(0.2)
        XCTAssertEqual(try XCTUnwrap(view.shownOpacity(of: copy)), captured * (1 - captured), accuracy: 0.001)
        draw(0.4)
        XCTAssertEqual(view.shownOpacity(of: copy), 0)
    }

    func testShownOpacityDropsThePreviousSampleWithReducedMotion() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let source = """
            Rect().frame(width: 20, height: 20).opacity(0.75).keyframes(opacity: [0, 1], duration: 1, curve: "linear").id("item")
            """
        let view = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.frame(view.frame.size, scale: 1, time: 0)
        screen.frame(view.frame.size, scale: 1, time: 0.25)
        let item = try XCTUnwrap(view.element(id: "item"))
        XCTAssertEqual(try XCTUnwrap(view.shownOpacity(of: item)), 0.25, accuracy: 0.001)
        LoomStandardLibrary.reduceMotionOverride = true
        screen.frame(view.frame.size, scale: 1, time: 0.5)
        XCTAssertEqual(view.shownOpacity(of: item), 0.75)
    }

    func testALabelBecomesAPicture() throws {
        prepareDesktopText()
        let label = LoomCoreTextBackend.Label("Hi", font: LoomFont.systemFont(ofSize: 20), color: LoomColor(red: 1, green: 0, blue: 0, alpha: 1))
        let picture = try XCTUnwrap(label.picture(size: CGSize(width: 40, height: 30), at: CGPoint(x: 1, y: 1), scale: 2))
        XCTAssertEqual([picture.width, picture.height], [80, 60])
        let red = stride(from: 0, to: picture.pixels.count, by: 4).filter { picture.pixels[$0 + 3] > 200 }
        XCTAssertGreaterThan(red.count, 60)
        XCTAssertTrue(red.allSatisfy { picture.pixels[$0 + 2] > 200 && picture.pixels[$0] < 40 })
    }

    func testAViewDrawsTheSecretTextOfItsHostAndKeepsItForItsNextDocument() throws {
        let source = "HStack { Text(\"\").secretText(\"phrase.0\").id(\"word\") }"
        let (window, view, stage) = try makeStage(source, size: CGSize(width: 200, height: 40), title: "Secret")
        func width() throws -> CGFloat {
            stage.draw(in: window.root.frame.size)
            return try XCTUnwrap(view.element(id: "word")).frame.width
        }
        let empty = try width()
        view.setSecretText("abandon", for: "phrase.0")
        let shown = try width()
        XCTAssertGreaterThan(shown, empty)
        XCTAssertEqual(try XCTUnwrap(view.element(id: "word")).style.text, "")
        view.update(context: view.context, document: try LoomCompiler.compile(source.replacingOccurrences(of: "HStack", with: "VStack")))
        XCTAssertEqual(try width(), shown)
        view.setSecretText(nil, for: "phrase.0")
        XCTAssertEqual(try width(), empty)
    }

    func testALabelPictureIsPlacedFromTheBottomLeft() throws {
        prepareDesktopText()
        let label = LoomCoreTextBackend.Label("Hi", font: LoomFont.systemFont(ofSize: 20), color: .black), side = 60
        let picture = try XCTUnwrap(label.picture(size: CGSize(width: side, height: side), at: CGPoint(x: 6, y: 4), scale: 1))
        let inked = (0 ..< side * side).filter { picture.pixels[$0 * 4 + 3] > 128 }
        let rows = inked.map { $0 / side }, columns = inked.map { $0 % side }
        XCTAssertGreaterThanOrEqual(CGFloat(try XCTUnwrap(rows.min())), 56 - ceil(label.size.height))
        XCTAssertLessThan(try XCTUnwrap(rows.max()), 56)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(columns.min()), 6)
        XCTAssertLessThan(CGFloat(try XCTUnwrap(columns.max())), 6 + ceil(label.size.width))
    }

    func testAViewLetsGoOfASecretBeforeTheNextFrameAlsoAfterItsDocumentChanged() throws {
        let source = "HStack { Text(\"\").secretText(\"phrase.0\").id(\"word\") }"
        for changes in [false, true] {
            let (window, view, stage) = try makeStage(source, size: CGSize(width: 200, height: 40), title: "Secret")
            let type = try XCTUnwrap(view.surface as? Screen).type
            view.setSecretText("abandon", for: "phrase.0")
            type.recorded = []
            stage.draw(in: window.root.frame.size)
            let drawn = type.recorded?.map(\.id) ?? []
            type.recorded = nil
            XCTAssertTrue(drawn.contains { loom_text_ascent($0) > 0 })
            if changes { view.update(context: view.context, document: try LoomCompiler.compile(source.replacingOccurrences(of: "HStack", with: "VStack"))) }
            view.setSecretText(nil, for: "phrase.0")
            XCTAssertEqual(drawn.filter { loom_text_ascent($0) > 0 }.count, 0, "changes: \(changes)")
        }
    }

    func testAnElementHasItsOwnPicture() throws {
        let source = "HStack(spacing: 0) { Rect().fill(\"#0000ff\").frame(width: 20, height: 40) VStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 10, height: 5) Rect().fill(\"#00ff00\").frame(width: 10, height: 5) }.id(\"part\") }"
        let (window, view, stage) = try makeStage(source, size: CGSize(width: 60, height: 40), title: "Picture")
        stage.screen.frame(window.root.frame.size, scale: 1, time: 0)
        let part = try XCTUnwrap(view.element(id: "part")), picture = try XCTUnwrap(LoomElementBacking(part, in: view).picture(scale: 2))
        XCTAssertEqual([picture.width, picture.height], [20, 20])
        XCTAssertEqual([pixel(picture, 10, 4), pixel(picture, 10, 15)], [[0, 0, 255, 255], [0, 255, 0, 255]])
        let backing = LoomElementBacking(part, in: view, withHosted: true), displayed = try XCTUnwrap(backing.displayed(in: view.rect(of: part)))
        XCTAssertEqual(displayed.frame, view.rect(of: part))
        XCTAssertEqual([displayed.image.width, displayed.image.height], [10, 10])
        backing.hide(for: 0.01)
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        stage.screen.frame(window.root.frame.size, scale: 1, time: 0)
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), Int(view.rect(of: part).midX), Int(view.rect(of: part).minY) + 2), [0, 0, 255, 255])
        let whole = try XCTUnwrap(view.snapshotImage(scale: 1))
        XCTAssertEqual([whole.width, whole.height], [60, 40])
        let first = view.rect(of: try XCTUnwrap(view.runtime.root.children.first))
        XCTAssertEqual([pixel(whole, Int(first.midX), 20), pixel(whole, 1, 20)], [[255, 0, 0, 255], [0, 0, 0, 0]])
    }

    func testAnEditorHasAPictureOfItsTextWithoutCaretAndSelection() throws {
        let (window, view, stage) = try makeStage("Rect().fill(\"#00ff00\").fillWidth().fillHeight()", size: CGSize(width: 200, height: 100), title: "Editor picture", frame: CGRect(x: 20, y: 10, width: 160, height: 60))
        let editor = LoomTypesetEditor(attributes: [.font: LoomFont.systemFont(ofSize: 20), .foregroundColor: LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)])
        editor.textInset = CGSize(width: 40, height: 10)
        editor.attach(to: view)
        stage.screen.frame(window.root.frame.size, scale: 1, time: 0)
        XCTAssertNil(editor.picture(in: view.bounds, scale: 2))
        editor.insert("Hill", replacing: NSRange(location: NSNotFound, length: 0))
        window.makeFirstResponder(view)
        let picture = try XCTUnwrap(editor.picture(in: view.bounds, scale: 2))
        XCTAssertEqual([picture.width, picture.height], [320, 120])
        func inked(_ image: LoomPixelImage) -> [CGPoint] {
            var points: [CGPoint] = []
            for y in 0 ..< image.height {
                for x in 0 ..< image.width where image.pixels[y * image.bytesPerRow + x * 4 + 3] > 0 { points.append(CGPoint(x: x, y: y)) }
            }
            return points
        }
        let ink = inked(picture), text = CGRect(x: 80, y: 20, width: editor.contentSize.width * 2 - 160, height: editor.contentSize.height * 2 - 40)
        XCTAssertGreaterThan(ink.count, 60)
        XCTAssertTrue(ink.allSatisfy { text.insetBy(dx: -4, dy: -6).contains($0) })
        XCTAssertTrue(ink.allSatisfy { picture.pixels[Int($0.y) * picture.bytesPerRow + Int($0.x) * 4 + 1] == 0 })
        editor.select(NSRange(location: 0, length: 4))
        XCTAssertEqual(try XCTUnwrap(editor.picture(in: view.bounds, scale: 2)).pixels, picture.pixels)
        let part = inked(try XCTUnwrap(editor.picture(in: CGRect(x: 30, y: 5, width: 100, height: 40), scale: 2)))
        XCTAssertEqual(part, ink.map { CGPoint(x: $0.x - 60, y: $0.y - 10) })
        XCTAssertNil(editor.picture(in: .zero, scale: 2))
    }

    func testAStageInsideADocumentFillsItsPlaceAndTakesItsClicks() throws {
        let (window, view, stage) = try makeStage("Rect().fill(.accent).fillWidth().fillHeight().onTap { emit(\"tapped\") }", size: CGSize(width: 10, height: 10), title: "Inside")
        view.autoresizingMask = [.width, .height]
        var tapped: [String] = []
        view.onEmit = { name, _ in tapped.append(name) }
        let inner = stage.embed()
        let outer = try Screen(document: LoomCompiler.compile("HStack(spacing: 0) { Rect().frame(width: 100, height: 200) Media(\"inside\").frame(width: 300, height: 200) }"), title: "Outside", size: CGSize(width: 400, height: 200), state: [:])
        outer.embedded = { $0 == "inside" ? inner : nil }
        for _ in 0 ..< 3 { outer.frame(CGSize(width: 400, height: 200), scale: 1, time: 0) }
        XCTAssertEqual(window.root.frame.size, CGSize(width: 300, height: 200))
        XCTAssertEqual(view.frame.size, CGSize(width: 300, height: 200))
        for point in [CGPoint(x: 50, y: 100), CGPoint(x: 250, y: 100)] {
            outer.move(point, held: false)
            outer.click(point)
        }
        XCTAssertEqual(tapped, ["tapped"])
        XCTAssertNil(Desktop.stage)
    }

    func testAFixtureOfAViewUsesTheMenuTheFocusTheKeysAndTheRowsOfItsScreen() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appendingPathComponent("steps.test.loom"), registry = LoomLibraries.standard
        let document = try LoomCompiler.compile(#"""
        state picked = 0
        state opened = false
        state rows = [1, 2, 3]
        state code = ""
        state typed = 0
        VStack(spacing: 4) {
            Segments(titles: ["One", "Two"], binding: $picked).id("tabs")
            Segments(titles: ["One", "Two"], binding: $picked).disabled().id("off")
            Text(env.reduceMotion ? "still" : "moving").id("motion")
            Text("menu").frame(width: 80, height: 20).onMenu { opened = true }.id("other")
            Button("Send") { emit("send") }.id("send")
            TextField("Code", text: $code).id("code")
            TextField("Password").secretField("password").onChange { typed = newValue.length }.id("password")
            List { for r in rows key r { Text("Row").frame(height: 30).fillWidth().id("row-\(r)") }.onMove { emit("moved", from, to) } }
            ScrollView {
                List(spacing: 0) { for i in range(60) key i { if i % 10 == 0 { Text("Header").frame(height: 30).fillWidth().sticky().id("header-\(i)") } else { Text("Row").frame(height: 30).fillWidth() } } }
            }.id("list").grow()
        }
        """#, libraries: registry)
        try """
        test "steps" {
            select("tabs", 1); expect(picked == 1)
            menu("other", x: 2, y: 4); expect(opened)
            focus("send"); key("return"); expectEvent("send", count: 1)
            type("code", "12"); expect(code == "12")
            type("password", "abc"); expect(typed == 3)
            move("row-3", to: 0); expectEvent("moved", args: [2, 0])
            expect(element("row-3").frame.y < element("row-1").frame.y)
        }
        test "pinned" { scroll(700, id: "list"); expect(element("header-20").visible && element("header-20").frame.y == element("list").frame.y) }
        test "motion" { expect(element("motion").text == "moving") }
        test "segments off" { select("off", 0) }
        test "no menu" { menu("send") }
        test "no key" { key("wobble") }
        test "no row" { move("send", to: 0) }
        """.write(to: file, atomically: true, encoding: .utf8)
        let report = try LoomDeveloperTools().test(fixture: file, document: document, registry: registry)
        let errors = Dictionary(uniqueKeysWithValues: report.tests.map { ($0.name, $0.error ?? "") })
        XCTAssertEqual([errors["steps"], errors["pinned"], errors["motion"]], ["", "", ""])
        XCTAssertEqual(LoomStandardLibrary.reduceMotionOverride, true)
        XCTAssertEqual(errors["segments off"], "cannot select in #off: it is disabled or busy")
        XCTAssertEqual(errors["no menu"], "cannot open the menu of #send: neither it nor a view around it has .onMenu { … }")
        XCTAssertEqual(errors["no key"], "unsupported key wobble")
        XCTAssertEqual(errors["no row"], "cannot move #send: neither it nor a row around it is in a loop with .onMove { … }")

        let view = LoomView(document: document, context: context(.standard), frame: CGRect(x: 0, y: 0, width: 400, height: 600), trust: .app)
        view.updateNow()
        let first = try XCTUnwrap(view.element(id: "row-1")), last = try XCTUnwrap(view.element(id: "row-3")), top = first.frame.minY
        var placeInTheEvent: CGFloat?
        view.onEmit = { name, _ in if name == "moved" { placeInTheEvent = last.frame.minY } }
        XCTAssertNil(try XCTUnwrap(view.surface.controls).move(last, to: 0))
        XCTAssertEqual(placeInTheEvent, top)
    }

    private func openSheet(size: CGSize = CGSize(width: 200, height: 100), frame: CGRect = CGRect(x: 10, y: 20, width: 100, height: 50)) throws -> (LoomViewWindow, TestSheet, DesktopStage) {
        let window = LoomViewWindow(size: size), sheet = TestSheet(frame: frame), picture = loom_image_create()
        sheet.picture = picture
        addTeardownBlock { loom_image_close(picture) }
        try openWindow("Sheet", with: sheet, in: window)
        stage.arrange(in: size, scale: 1, time: 0)
        return (window, sheet, stage)
    }

    func testAPaintedPaneTakesThePointerTheWheelAndTheFocus() throws {
        let (window, sheet, stage) = try openSheet()
        window.root.addSubview(LoomHostView(frame: CGRect(x: 60, y: 20, width: 50, height: 50)))
        stage.arrange(in: CGSize(width: 200, height: 100), scale: 1, time: 0)
        for kind: UInt32 in 0...2 { mouse(kind, 15, 30, 0, 1, 0) }
        scroll(15, 30, 0, -40, false)
        XCTAssertEqual(sheet.log, ["mouse 0 5,10", "focus", "mouse 1 5,10", "mouse 2 5,10", "scroll 5,10 -40"])
        XCTAssertTrue(window.focusTarget === sheet)
        sheet.log = []
        for (kind, x, button) in [(1, 15, 0), (0, 80, 1), (2, 80, 0)] as [(UInt32, Float, UInt32)] { mouse(kind, x, 30, button, kind == 0 ? 0 : 1, 0) }
        XCTAssertEqual(sheet.log, ["mouse 1 5,10", "mouse 0 70,10", "mouse 2 70,10"])
        (sheet.log, sheet.scrolls) = ([], false)
        mouse(1, 80, 30, 0, 1, 0)
        scroll(80, 30, 0, -40, false)
        XCTAssertEqual(sheet.log, ["mouse 3 70,10", "blur"])
        XCTAssertNil(window.focusTarget)
        XCTAssertFalse(stage.scrollsPane(at: CGPoint(x: 15, y: 30), dx: 0, dy: -40, modifiers: 0))
        let (_, menuSheet, _) = try openSheet(size: size, frame: CGRect(origin: .zero, size: size))
        let spot = CGPoint(x: 350, y: 500)
        self.window.makeFirstResponder(menuSheet)
        for (consume, cancelled) in [(false, false), (true, false), (false, true)] {
            if cancelled { for kind: UInt32 in [1, 4] { press(kind, spot) } }
            menuSheet.log = []
            let menu = try openMenu(context: context(.standard), consumeOutsideClick: consume)
            scroll(350, 500, 0, -40, false)
            for kind: UInt32 in [1, 0, 2] { press(kind, spot) }
            draw()
            XCTAssertTrue(menu.isClosed)
            XCTAssertEqual(menuSheet.log, cancelled ? ["mouse 3 350,500"] : [])
            XCTAssertTrue(self.window.focusTarget === menuSheet)
        }
        press(spot)
        XCTAssertEqual(menuSheet.log.filter { $0 == "mouse 1 350,500" || $0 == "mouse 2 350,500" }.count, 2)
    }

    func testTheWindowHearsAPressOnAPaneFirstAndCanKeepIt() throws {
        let (window, sheet, _) = try openSheet()
        var heard: [String] = [], keeps = false
        for kind in [LoomEventKind.primaryDown, .secondaryDown] {
            window.router.setPointer(kind, with: self, priority: .supreme) {
                heard.append("\(kind) \(Int($0.locationInWindow.x)),\(Int($0.locationInWindow.y))")
                return keeps ? .invoked : .rejected
            }
        }
        for button: UInt32 in 0...2 {
            for kind: UInt32 in 1...2 { mouse(kind, 15, 30, button, 1, 0) }
        }
        XCTAssertEqual(heard, ["primaryDown 15,30", "secondaryDown 15,30"])
        XCTAssertEqual(sheet.log.filter { $0 == "mouse 1 5,10" }.count, 3)
        let other = TestSheet(frame: .zero)
        window.root.addSubview(other)
        XCTAssertTrue(window.makeFirstResponder(other))
        (heard, sheet.log, keeps) = ([], [], true)
        mouse(1, 15, 30, 0, 1, 0)
        XCTAssertEqual(heard, ["primaryDown 15,30"])
        XCTAssertEqual(sheet.log, [])
        XCTAssertNil(window.focusTarget)
        window.router.removeAll(of: self)
    }

    func testTheWindowHearsANotchOverAPaneFirstAndCanKeepIt() throws {
        let (window, sheet, _) = try openSheet()
        var heard: [CGFloat] = [], keeps = false
        window.router.setPointer(.scroll, with: self, priority: .supreme) {
            heard.append($0.scrollingDeltaY)
            return keeps ? .invoked : .rejected
        }
        scroll(15, 30, 0, -40, false)
        XCTAssertEqual(heard, [-1])
        XCTAssertEqual(sheet.log, ["scroll 5,10 -40"])
        keeps = true
        scroll(15, 30, 0, -40, false)
        XCTAssertEqual(heard, [-1, -1])
        XCTAssertEqual(sheet.log, ["scroll 5,10 -40"])
        window.router.removeAll(of: self)
    }

    func testAPaneTakesComposedTextAtItsCaret() throws {
        let (window, sheet, stage) = try openSheet()
        func show(_ composed: String, isSecret: Bool = false) {
            sheet.text = PaneText(caret: CGRect(x: 5, y: 10, width: 1, height: 16), fontSize: 14, ink: Ink(0, 0, 0, 1), paper: Ink(1, 1, 1, 1), isSecret: isSecret, composed: composed)
            stage.draw(in: CGSize(width: 200, height: 100))
        }
        func texts() -> [String] { (stage.screen.runtime.value(of: "views")?.asList ?? []).compactMap { $0.fields?["text"]?.asString }.filter { !$0.isEmpty } }
        show("")
        XCTAssertFalse(stage.publishText(on: stage.screen))
        window.makeFirstResponder(sheet)
        XCTAssertTrue(stage.publishText(on: stage.screen))
        let session = Screen.nextSession() - 1
        XCTAssertEqual(stage.caret(session), CGRect(x: 15, y: 30, width: 1, height: 16))
        XCTAssertNil(stage.caret(session + 1))
        XCTAssertEqual(stage.fieldFrame(session), sheet.convert(sheet.bounds, to: nil))
        XCTAssertFalse(stage.takesText(0, session: session + 1, text: "a"))
        XCTAssertTrue(stage.takesText(1, session: session, text: "に"))
        show("に")
        XCTAssertEqual(texts(), ["に"])
        for (kind, text) in [(0, "日本"), (2, ""), (0, ""), (4, "copied")] as [(UInt32, String)] { XCTAssertTrue(stage.takesText(kind, session: session, text: text)) }
        XCTAssertEqual(sheet.edits, [.compose("に"), .insert("日本"), .insert("に"), .compose(""), .paste("copied")])
        show("p", isSecret: true)
        XCTAssertEqual(texts(), [])
        window.makeFirstResponder(nil)
        XCTAssertFalse(stage.publishText(on: stage.screen))
        XCTAssertNil(stage.caret(session))
    }

    private static let bar = """
    state bar = nil
    state center = 0
    state trailing = 0
    state trailingWidth = 0
    state blurEnabled = false
    state barLeading = 0
    HStack { Rect().fill(.accent).frame(width: 40, height: 40).onTap { emit("navigationBack") }.id("back") Text(bar == nil ? "" : bar.title).id("title") }.frame(height: 50)
    """
    private static let list = """
    import pages
    state picked = ""
    VStack(spacing: 0, alignment: .leading) {
        Rect().fill(.background).frame(width: 200, height: 60)
        for name in ["first", "second"] key name {
            Rect().fill(.accent).frame(width: 300, height: 44).onTap { pages.open(name) }.id(name)
        }
    }
    """
    private static let detail = "VStack { Rect().fill(\"#ff0000\").fillWidth().fillHeight().id(\"body\") }"

    private var navigation: LoomNavigationHost!

    override func setUp() {
        super.setUp()
        size = CGSize(width: 400, height: 600)
        HeldClock.catchUp()
    }

    override func tearDown() {
        HeldClock.letGo()
        LoomHostMotion.onNeedsFrame = nil
        NavigationBarStyle.skinned = nil
        navigation = nil
        super.tearDown()
    }

    private func start(_ root: Page) throws {
        let bar = try LoomCompiler.compile(Self.bar)
        NavigationBarStyle.skinned = { _, _ in bar }
        window = LoomViewWindow(size: size)
        navigation = LoomNavigationHost(root, window)
        navigation._frameRect = window.root.bounds
        navigation.view.autoresizingMask = [.width, .height]
        window.root.addSubview(navigation.view)
        navigation.viewDidAppear(false)
        try openWindow("Stage", in: window)
        settle()
    }

    private func draw(after seconds: Double = 0) {
        Desktop.ahead += seconds
        frame(Float(size.width), Float(size.height), 1, LoomHostClock.now)
    }

    private func stopClock() {
        let start = LoomHostClock.now
        LoomHostMotion.now = { start + Desktop.ahead }
    }

    private func settle() { stageFrames(size, 4, step: 0.5) }

    private func click(_ id: String, in view: LoomView) throws {
        let rect = view.rect(of: try XCTUnwrap(view.element(id: id), id))
        let p = view.convert(CGPoint(x: rect.midX, y: rect.midY), to: nil)
        press(p, moveFirst: true)
    }

    func testAPageAboveTakesAPressOnlyWhereItsOwnHitRuleSaysSo() throws {
        var heard: [String] = []
        let root = LoomHostView(frame: CGRect(origin: .zero, size: size))
        let rows = try hosted("Rect().onTap { emit(\"tapped\") }.fillWidth().fillHeight().id(\"full\")"), bar = try hosted("Rect().fillWidth().fillHeight().id(\"glass\")")
        rows.onEmit = { _, _ in heard.append("rows") }
        [rows, bar].forEach(root.addSubview)
        try show(root)
        func answers(_ rule: () -> Void) throws -> [String] {
            heard = []
            rule()
            settle()
            try click("full", in: rows)
            return heard
        }
        XCTAssertEqual(try answers {}, [])
        XCTAssertEqual(try answers { bar.allowsHitTest = { $0.y < 10 } }, ["rows"])
        XCTAssertEqual(try answers { bar.allowsHitTest = { $0.y > 10 } }, [])
        XCTAssertEqual(try answers { (bar.allowsHitTest, bar.hitTestRegions) = (nil, []) }, ["rows"])
        XCTAssertEqual(try answers { (bar.hitTestRegions, bar.hostHitTest) = (nil, { _, _ in nil }) }, ["rows"])
        XCTAssertEqual(try answers { bar.hostHitTest = { $1() } }, [])
    }

    private func context(_ libraries: LoomLibraries) -> LoomUIContext {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        return context
    }

    private func startList() throws -> Page {
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries())
        libraries.declare(LoomLibrary(name: "pages", summary: "Pages", functions: [LoomFunction("pages.open", ["name"], kind: .action, access: .app, summary: "Opens a page")]))
        let context = context(libraries)
        libraries.implementAction("pages.open") { [weak self] arguments, _ in
            guard let self, let page = try? LoomCompiler.compile(Self.detail) else { return }
            self.navigation.push(Page(arguments.first?.asString ?? "", page, context))
        }
        let root = Page("Chats", try LoomCompiler.compile(Self.list, libraries: libraries), context)
        try start(root)
        return root
    }

    func testAnElementOfAHostedViewIsTappedByItsName() throws {
        let root = try startList()
        XCTAssertTrue(try XCTUnwrap(Desktop.holder(of: "second")) === root.document.surface as? Screen)
        try openSecond()
        XCTAssertTrue(Desktop.holder(of: "nothing.has.this.name") === stage.screen)
    }

    func testTheSavedTreeHasTheElementsOfTheHostedViews() throws {
        let root = try startList()
        XCTAssertTrue(stage.embeddedScreens.contains { $0 === root.document.surface as? Screen })
        XCTAssertFalse(String(decoding: try stage.screen.elementTree(), as: UTF8.self).contains("\"second\""))
        XCTAssertTrue(String(decoding: try stage.screen.elementTree(with: stage.embeddedScreens), as: UTF8.self).contains("\"second\""))
    }

    private final class Card: LoomDocumentModalContent {
        let document: LoomView
        let chrome: Document
        var view: LoomPlatformView { document }
        var modalFrame = CGRect(x: 0, y: 0, width: 200, height: 120)
        var modalSize = CGSize(width: 200, height: 120)
        let modalCornerRadius: CGFloat = 10, modalBackgroundColor: LoomColor? = nil
        var modalTraits = LoomDocumentModal.Traits()
        weak var filling: LoomDocumentModal?

        init(_ document: LoomView, _ chrome: Document) {
            (self.document, self.chrome) = (document, chrome)
            document.frame = modalFrame
        }
        func modalChrome(bounds: CGSize) -> LoomDocumentModal.Chrome {
            .init(document: chrome, state: ["requested": LoomDocumentModal.requested(modalSize), "bw": .double(bounds.width), "bh": .double(bounds.height)], context: document.context)
        }
        func modalMeasure(_ size: CGSize) { filling?.resize(to: size, animated: false) }
        func modalLayout(_ frame: CGRect, duration: Double?, curve: String) { document.frame = frame }
        func modalPerform(_ action: String, _ arguments: [Value], in modal: LoomDocumentModal) -> LoomDocumentModal.KeyResult? {
            guard action == "askEscape" else { return nil }
            modal.dismiss()
            return .invoked
        }
        func modalFirstResponder() -> LoomFocusTarget? { document }
    }

    private static let chrome = """
    state requested = nil
    state bw = 0
    state bh = 0
    state moves = nil
    on present(steps, layer) { moves = ["done": "chrome", "chrome": ["duration": 0.2, "opacity": [0, 1]]] }
    on dismiss(kind, layer) { moves = ["done": "chrome", "chrome": ["duration": 0.2, "opacity": [1, 0]]] }
    ZStack {
        Rect().fill("#00000050").fillWidth().fillHeight().onTap { emit("background", x, y) }.id("dim")
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
        }.id("modal.container")
    }.frame(width: bw, height: bh)
    """

    func testAModalCoversThePageTakesClicksAndClosesWithEscape() throws {
        let root = try startList(), pane = Pane(frame: window.root.bounds)
        window.root.addSubview(pane, positioned: .below, relativeTo: nil)
        window.makeFirstResponder(pane)
        var picked = 0
        let button = LoomView(document: try LoomCompiler.compile("ZStack { Rect().frame(width: 100, height: 40).onTap { emit(\"ok\") }.id(\"ok\") }.fillWidth().fillHeight()"), context: root.document.context, trust: .app, rendersInitially: false)
        button.onEmit = { name, _ in if name == "ok" { picked += 1 } }
        let card = Card(button, try LoomCompiler.compile(Self.chrome))
        let modal = LoomDocumentModal(content: card, window: window)
        func isDrawn(after seconds: Double) -> Bool {
            draw(after: seconds)
            let isDrawn = stage.screen.nestedScreens.contains { $0 === button.surface }
            XCTAssertEqual(pane.coverage.areas, isDrawn ? [CGRect(x: 100, y: 240, width: 200, height: 120)] : [], "the page is cut in the frames that draw the modal")
            return isDrawn
        }
        XCTAssertFalse(isDrawn(after: 0))
        modal.show()
        XCTAssertTrue(isDrawn(after: 0.05))
        settle()
        XCTAssertTrue(isDrawn(after: 0))
        XCTAssertFalse(pane.coverage.isReachable)
        func checkBlocked() throws {
            for active in [false, true] { stage.follow(active: active) }
            try press("tab")
            XCTAssertEqual(pane.steps, [], "Reactivating the window and pressing Tab stay out of the page")
        }
        window.makeFirstResponder(pane)
        try checkBlocked()
        window.makeFirstResponder(button)
        try click("ok", in: button)
        XCTAssertEqual(picked, 1)
        try click("second", in: root.document)
        XCTAssertTrue(navigation.controller === root, "the page under the modal gets no clicks")
        XCTAssertTrue(stage.takesKey("escape", modifiers: 0))
        XCTAssertEqual((0 ..< 6).map { _ in isDrawn(after: 0.05) }.suffix(2), [false, false])
        XCTAssertTrue(pane.coverage.isReachable)
        XCTAssertTrue(window.focusTarget === pane)
        XCTAssertTrue(modal.isClosing)
        XCTAssertNil(button.window)
        (card.modalTraits.redirectsMouse, card.modalTraits.focus) = (true, nil)
        let toast = LoomDocumentModal(content: card, window: window, animated: false, isOverlay: true)
        toast.show()
        XCTAssertTrue(isDrawn(after: 0.05))
        XCTAssertTrue(pane.coverage.isReachable, "clicks beside a toast go to the page")
        for (consume, byEscape) in [(false, false), (false, true), (true, false), (true, true)] {
            window.makeFirstResponder(pane)
            let menu = try openMenu(context: root.document.context, consumeOutsideClick: consume)
            XCTAssertEqual(pane.coverage.areas.count, 2)
            XCTAssertFalse(pane.coverage.isReachable)
            try checkBlocked()
            window.makeFirstResponder(pane)
            if byEscape { try press("escape") } else { press(CGPoint(x: 350, y: 500)) }
            draw()
            XCTAssertTrue(menu.isClosed)
            XCTAssertEqual(window.focusTarget === pane, consume || byEscape, "a click beside the menu goes to the list")
            XCTAssertTrue(pane.coverage.isReachable)
        }
        toast.dismiss(.noneDelayed(duration: 0))
    }

    func testEnterAndSpacePressTheControlWithTheFocusAndNothingUnderAModal() throws {
        let source = "VStack { TextField(\"Name\").id(\"field\") Text(\"Go\").onTap { emit(\"go\") } }"
        var pressed: [String] = []
        var opened: [LoomDocumentModal] = []
        for (focus, isToast) in [(true, false), (false, false), (nil, false), (nil, true)] as [(Bool?, Bool)] {
            let page = try fieldView(source), heard = spoken().count
            let form = LoomView(document: try LoomCompiler.compile(isToast ? "Text(\"Copied\")" : source), context: page.context, trust: .app)
            let card = Card(form, try LoomCompiler.compile(Self.chrome))
            (card.modalTraits.focus, card.modalTraits.redirectsMouse) = (focus, isToast)
            page.onEmit = { _, _ in pressed.append("page") }
            form.onEmit = { _, _ in pressed.append("modal") }
            for name in ["tab", "enter"] { try press(name) }
            let modal = LoomDocumentModal(content: card, window: window, isOverlay: isToast)
            modal.show()
            settle()
            XCTAssertEqual(spoken().count, heard + (isToast ? 1 : 0), "a toast is read beside the page, a modal instead of it")
            for name in ["enter", "space", "tab", "tab", "enter", "space"].prefix(isToast ? 2 : 6) { try press(name) }
            if isToast { opened.append(modal) } else { modal.dismiss(.noneDelayed(duration: 0)) }
        }
        let content = LoomView(document: try LoomCompiler.compile("Text(\"Delete?\")"), context: context(.standard), trust: .app)
        opened.append(LoomDocumentModal(content: Card(content, try LoomCompiler.compile(Self.chrome)), window: window))
        opened.last?.show()
        settle()
        for name in ["enter", "tab", "enter"] { try press(name) }
        XCTAssertEqual(pressed, ["page", "modal", "modal", "page", "modal", "modal", "page", "modal", "modal", "page", "page", "page"])
        XCTAssertEqual(Set(spoken()), ["Copied", "Delete?"])
        opened.reversed().forEach { $0.dismiss(.noneDelayed(duration: 0)) }
    }

    func testAModalShownBeforeTheFirstFrameFillsTheWindowWithItsContent() throws {
        _ = try startList()
        let content = LoomView(document: try LoomCompiler.compile("Text(\"Scan\").id(\"scan\")"), context: context(.standard), trust: .app, rendersInitially: false)
        let card = Card(content, try LoomCompiler.compile(Self.chrome))
        card.modalTraits.dynamicSize = true
        Desktop.drawsFrames = false
        let modal = LoomDocumentModal(content: card, window: window, animated: false)
        card.filling = modal
        content.frame = window.root.bounds
        modal.show()
        XCTAssertEqual(content.frame, window.root.bounds)
        Desktop.drawsFrames = true
        settle()
        XCTAssertEqual(content.frame, window.root.bounds)
        XCTAssertGreaterThan(content.rect(of: try XCTUnwrap(content.element(id: "scan"))).height, 0)
        XCTAssertEqual(modal.size, window.root.bounds.size)
        modal.dismiss(.noneDelayed(duration: 0))
    }

    private static let growing = """
    state requested = nil
    state bw = 0
    state bh = 0
    state moves = nil
    state morphing = false
    on present(steps, layer) { moves = nil }
    on dismiss(kind, layer) { moves = nil }
    ZStack {
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
            Rect().fill("#ffff00").frame(width: requested[0], height: 30).aboveNatives().id("header")
        }.id("modal.container")
    }.frame(width: bw, height: bh)
    """

    private func grow(protected: Bool = false) throws -> (modal: LoomDocumentModal, control: LoomView, pixel: (CGFloat, CGFloat) throws -> [UInt8]) {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        func solid(_ color: String, _ frame: CGRect) throws -> LoomView { try hosted("Rect().fill(\"\(color)\").fillWidth().fillHeight()", frame) }
        let page = try solid("#00ff00", CGRect(origin: .zero, size: size)), control = try solid("#ff0000", CGRect(x: 20, y: 500, width: 60, height: 40))
        control.preventsCapture = protected
        page.addSubview(control)
        try show(page)
        let modal = LoomDocumentModal(content: Card(try solid("#0000ff", .zero), try LoomCompiler.compile(Self.growing)), window: window, morphSource: { control })
        modal.show()
        stageFrames(size, step: 0)
        return (modal, control, { [unowned self] x, y in
            let root = try XCTUnwrap(stage.screen.runtime.root), image = try XCTUnwrap(stage.screen.picture(of: root, scale: 1))
            return Array(image.pixels[(Int(y) * image.bytesPerRow + Int(x) * 4)...].prefix(4))
        })
    }

    func testAModalGrowsOutOfThePictureOfItsControlAndGoesBack() throws {
        let (modal, control, pixel) = try grow(), green: [UInt8] = [0, 255, 0, 255], red: [UInt8] = [0, 0, 255, 255], blue: [UInt8] = [255, 0, 0, 255], yellow: [UInt8] = [0, 255, 255, 255]
        XCTAssertEqual([try pixel(50, 520), try pixel(200, 300)], [red, green])
        stageFrames(size, step: 0.1)
        let bubble = try XCTUnwrap(modal.rootView.containerHost.superview?.superview).frame
        XCTAssertGreaterThan(bubble.width, 60)
        XCTAssertLessThan(bubble.midY, 519)
        XCTAssertNotEqual(try pixel(bubble.midX, bubble.midY), green)
        settle()
        XCTAssertEqual([try pixel(200, 320), try pixel(200, 245), try pixel(50, 520)], [blue, yellow, green])
        modal.dismiss()
        stageFrames(size, step: 0)
        XCTAssertEqual([try pixel(200, 320), try pixel(200, 245), try pixel(50, 520)], [blue, yellow, green])
        settle()
        XCTAssertEqual([try pixel(200, 320), try pixel(50, 520)], [green, red])
        XCTAssertEqual(control.alphaValue, 1)
        XCTAssertNil(modal.rootView.window)
    }

    func testAModalGrowsWithoutAPictureOfAProtectedControl() throws {
        for protected in [false, true] {
            let bubble = try XCTUnwrap(grow(protected: protected).modal.rootView.containerHost.superview?.superview as? LoomNativeContainerView)
            XCTAssertEqual(bubble.subviews.compactMap { ($0 as? LoomLayerView)?.hosted.contents }.isEmpty, protected)
        }
    }

    private func openMenu(context: LoomUIContext, consumeOutsideClick: Bool) throws -> LoomMenuPresenter {
        let menu = try makeMenu(["Reply", "Copy"].map { LoomMenuEntry(title: $0) }, context: context, consumeOutsideClick: consumeOutsideClick)
        menu.show(event: stage.pointerEvent(at: CGPoint(x: 20, y: 20), like: nil), from: window.root)
        draw(after: 0.05)
        return menu
    }

    func testAMenuIsDrawnOverThePageAndPicksWithTheMouse() throws {
        let root = try startList()
        var picked: [[Int]] = [], menu: LoomMenuPresenter?, now = LoomHostMotion.now()
        root.document.onHostSecondaryPointer = { event, _ in
            menu = try? self.makeMenu(["Reply", "Copy"].map { LoomMenuEntry(title: $0) }, context: root.document.context)
            menu?.onPick = { picked.append($0) }
            menu?.show(event: event, from: root.document)
            return true
        }
        LoomHostMotion.now = { now }
        for (seconds, scale) in [(0.04, 0.58), (1, 1)] {
            mouse(1, 60, 200, 1, 1, 0)
            now += seconds
            settle()
            let view = try XCTUnwrap(menu?.levels.first?.content)
            XCTAssertTrue(stage.screen.nestedScreens.contains { $0 === view.surface })
            XCTAssertEqual((stage.screen.runtime.value(of: "views")?.asList ?? []).compactMap { $0.fields?["scaleX"]?.asDouble }.min() ?? 0, scale, accuracy: 0.01)
            let row = view.convert(view.rect(of: try XCTUnwrap(view.element(id: "menu.1"))), to: nil)
            for (kind, button) in [(1, 0), (0, 1)] as [(UInt32, UInt32)] { mouse(kind, Float(row.midX), Float(row.midY), button, 1, 0) }
            XCTAssertNil((view.surface as? Screen)?.painter.leftPress, "a press that stays on its row")
            try click("menu.1", in: view)
            XCTAssertEqual(picked, [[1]], "a row takes a click where it rests, also while the menu grows")
            now += 1
            settle()
            XCTAssertFalse(stage.screen.nestedScreens.contains { $0 === view.surface })
            picked = []
        }
    }

    private func fieldView(_ source: String, keys: [String] = [], onEmit: ((String, [Value]) -> Void)? = nil) throws -> LoomView {
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries())
        libraries.declare(LoomLibrary(name: "ui", summary: "", functions: [LoomFunction("pass", [], kind: .action, access: .app, summary: "")]))
        libraries.implementAction("ui.pass") { _, call in (call.origin as? LoomView)?.passEvent() }
        let document = try LoomCompiler.compile("import ui\n" + source, libraries: libraries)
        let view = LoomView(document: document, context: context(libraries), frame: CGRect(origin: .zero, size: size), trust: .app)
        try show(view)
        XCTAssertTrue(view.focusField(id: "field"))
        settle()
        XCTAssertTrue(stage.screen.editing)
        for key in keys {
            let code = try XCTUnwrap(LoomKeyNames.code(of: key))
            let name = key == "tab" ? key : try XCTUnwrap(LoomKeyNames.navigation(code))
            LoomView.windowBridge.setKeyHandler(window, view, code, .modal, nil) { [weak view] event in
                guard let view else { return .rejected }
                if view.fieldKey(name, send: name == "return") { return .invoked }
                return view.handleTaking("key", [.string(name), LoomView.keyModifiers(event.eventModifiers), .bool(event.isARepeat)]) ? .invoked : .rejected
            }
        }
        view.onEmit = onEmit
        return view
    }

    func testWindowKeysReachTheScreenWithAFocusedField() throws {
        let keys = ["down", "up", "tab", "enter", "pageup", "pagedown", "home", "end", "left", "right"]
        for (field, typed) in [("TextField(text: $query).onTap { emit(\"submit\") }", "ab"), ("TimePicker(time: [\"hours\": 9, \"minutes\": 5])", "")] {
            var heard: [String] = []
            let view = try fieldView("""
            state query = ""
            on key(name, modifiers, repeated) { emit("got", name, repeated) }
            \(field).id("field").frame(width: 200, height: 40)
            """, keys: keys) { name, args in heard.append((args.first?.text ?? name) + (args.last == .bool(true) ? "*" : "")) }
            stage.screen.type("ab")
            for key in keys { try press(key) }
            view.routesKeys = false
            draw()
            try press("down", 32)
            XCTAssertEqual(heard, ["down", "up", "tab", "return", "pageUp", "pageDown", "home", "end", "left", "right", "down*"], field)
            XCTAssertEqual(view.focusedFieldId, "field")
            XCTAssertEqual(view.runtime.value(of: "query"), .string(typed))
        }
    }

    func testWindowKeysPassedByBothHandlersEditOnlyOnce() throws {
        var heard: [String] = []
        let view = try fieldView("""
        state query = ""
        on fieldKey(name, id, send) { emit("field", name); if name != "up" { ui.pass() } }
        on key(name) { emit("got", name); if name != "down" { ui.pass() } }
        VStack {
            TextField(text: $query).id("field").frame(width: 200, height: 40).onTap { emit("submit") }
            TextField("Next").id("next").frame(width: 200, height: 40)
        }
        """, keys: ["up", "down", "backspace", "enter", "tab"]) { name, args in heard.append(([name] + args.map(\.text)).joined(separator: " ")) }
        stage.screen.type("ab")
        for key in ["up", "down", "backspace", "enter", "tab"] { try press(key) }
        XCTAssertEqual(heard, ["field up", "field down", "got down", "field delete", "got delete", "field return", "got return", "submit", "field tab", "got tab"])
        XCTAssertEqual(view.runtime.value(of: "query"), .string("a"))
        XCTAssertEqual(view.focusedFieldId, "next")
    }

    private func composingField(_ source: String = "state query = \"\"\non key(name, modifiers, repeated) { emit(\"got\", name, repeated) }\nSearchField(\"Find\", text: $query).id(\"field\").frame(width: 200, height: 40)", keys: [String] = ["down"], onEmit: ((String, [Value]) -> Void)? = nil) throws -> (view: LoomView, screen: Screen, field: Field) {
        let view = try fieldView(source, keys: keys, onEmit: onEmit), screen = try XCTUnwrap(view.surface as? Screen), field = try XCTUnwrap(screen.painter.field)
        screen.edit(1, session: field.session, range: nil, text: "に", selected: nil)
        XCTAssertNotNil(field.edit.marked)
        return (view, screen, field)
    }

    func testHeldDownStaysWithTheFieldAfterComposition() throws {
        var heard: [String] = []
        let (view, _, _) = try composingField { name, _ in heard.append(name) }
        for modifiers: UInt32 in [0, 32, 32, 32] { try press("down", modifiers) }
        keyUp("down")
        XCTAssertEqual(heard, [])
        XCTAssertEqual(view.focusedFieldId, "field")
    }

    func testDownReachesTheScreenAgainAfterRelease() throws {
        var heard: [[Value]] = []
        _ = try composingField { _, args in heard.append(args) }
        try press("down")
        keyUp("down")
        for modifiers: UInt32 in [0, 32] { try press("down", modifiers) }
        keyUp("down")
        XCTAssertEqual(heard, [[.string("down"), .bool(false)], [.string("down"), .bool(true)]])
    }

    func testWindowKeysLeaveMarkedTextAndMenusToTheField() throws {
        var heard: [String] = []
        let (_, screen, field) = try composingField("on key(name) { emit(\"got\", name) }\nTextField(\"Name\").id(\"field\").frame(width: 200, height: 40)", keys: ["down", "enter"]) { name, args in heard.append(args.first?.text ?? name) }
        try press("down")
        XCTAssertEqual(heard, [])
        screen.edit(2, session: field.session, range: nil, text: "", selected: nil)
        press(try screen.tapPoint("field"), button: 1)
        XCTAssertTrue(stage.screen.showsMenu)
        try press("down")
        XCTAssertEqual(heard, [])
        try press("escape")
        XCTAssertFalse(stage.screen.showsMenu)
        try press("enter")
        XCTAssertEqual(heard, ["return"])
    }

    func testWindowKeysWithoutAHandlerStayInTheFocusedView() throws {
        var heard: [String] = []
        let view = try fieldView("""
        state text = ""
        state code = "12"
        on key(name) { emit("got", name) }
        VStack {
            TextField(text: $text).lineLimit(4).id("field").frame(width: 200, height: 100).onTap { emit("submit") }
            CodeField(count: 4, code: $code).id("code")
        }
        """) { name, _ in heard.append(name) }
        let screen = try XCTUnwrap(view.surface as? Screen), field = try XCTUnwrap(screen.painter.field)
        for shortcuts in [false, true] {
            view.routesShortcutKeys = shortcuts
            draw()
            XCTAssertTrue(screen.routesKeys)
            stage.screen.type("abc")
            for key in ["home", "right", "delete", "end", "left", "backspace"] { try press(key) }
            XCTAssertEqual(field.edit.text, "c")
            for (key, modifiers) in [("end", 0), ("enter", 1)] as [(String, UInt32)] { try press(key, modifiers) }
            stage.screen.type("d")
            try press("up")
            XCTAssertEqual(field.edit.caret, 1)
            try press("down")
            XCTAssertEqual(field.edit.caret, 3)
            for (key, modifiers) in [("enter", 0), ("a", 18), ("backspace", 0)] as [(String, UInt32)] { try press(key, modifiers) }
        }
        XCTAssertEqual(heard, ["submit", "submit"])
        let pane = Pane(frame: CGRect(x: 0, y: 400, width: 100, height: 50))
        window.root.addSubview(pane)
        settle()
        try press("tab")
        XCTAssertTrue(pane.steps.isEmpty)
        XCTAssertEqual(view.focusedFieldId, "code")
        var beeps = 0
        hold(Screen.beep, { beeps += 1 }) { Screen.beep = $0 }
        for key in ["up", "down"] { try press(key) }
        XCTAssertEqual(beeps, 2)
        XCTAssertEqual(view.runtime.value(of: "code"), .string("12"))
        XCTAssertEqual(heard, ["submit", "submit"])
    }

    func testWindowKeysDeclinedByTheAppReachTheFieldHandler() throws {
        var heard: [String] = []
        let view = try fieldView("""
        on fieldKey(name, id) { emit("field", name, id) }
        on key(name) { emit("got", name) }
        TextField("Name").id("field").frame(width: 200, height: 40)
        """) { name, args in heard.append(([name] + args.map(\.text)).joined(separator: " ")) }
        LoomView.windowBridge.setKeyHandler(window, view, 125, .modal, nil) { _ in
            heard.append("window")
            return .rejected
        }
        for shortcuts in [false, true] {
            view.routesShortcutKeys = shortcuts
            draw()
            try press("down")
            try press("l", 18)
        }
        XCTAssertEqual(heard, ["window", "field down field", "window", "field down field", "field l field"])
    }

    func testAPassedKeyReachesTheWindowOnlyOnce() throws {
        _ = try startList()
        var heard: [String] = []
        let monitor = LoomPortableInput.shared.monitor([.keyDown]) { event in
            heard.append("\(event.keyCode) \(event.eventModifiers.contains(.option)) \(event.isARepeat)")
            return false
        }
        defer { monitor.cancel() }
        for modifiers: UInt32 in [4, 4 | 32, 0] { try press("left", modifiers) }
        XCTAssertEqual(heard, ["123 true false", "123 true true", "123 false false"])
    }

    func testEveryKeyReachesTheHandlersOfTheWindowWithItsModifiers() throws {
        _ = try startList()
        var seen: [String] = []
        let owner = NSObject()
        for (name, code) in [("w", UInt16(13)), ("tab", 48), ("escape", 53)] {
            LoomView.windowBridge.setKeyHandler(window, owner, code, .supreme, nil) { event in seen.append("\(name) \(event.eventModifiers.rawValue >> 17) \(event.characters ?? "-")"); return .invoked }
        }
        for (name, modifiers, taken) in [("w", 2, true), ("tab", 1, true), ("escape", 0, true), ("q", 2, false), ("w", 18, true), ("tab", 18, true)] as [(String, UInt32, Bool)] {
            XCTAssertEqual(stage.takesKey(name, modifiers: modifiers), taken)
        }
        XCTAssertEqual(seen, ["w 2 w", "tab 1 -", "escape 0 -", "w 8 w", "tab 2 -"], "Ctrl is Command off the Mac, except in Ctrl+Tab")
    }

    func testF11ReachesTheHandlersOfTheWindow() throws {
        _ = try startList()
        var seen: [Bool] = []
        LoomView.windowBridge.setKeyHandler(window, self, 103, .low, nil) { event in seen.append(event.isARepeat); return .invoked }
        for modifiers: UInt32 in [0, 32] { try press("f11", modifiers) }
        XCTAssertEqual(seen, [false, true])
    }

    func testAClickOpensAPageThatSlidesInAndTheBarGoesBack() throws {
        let root = try startList()
        XCTAssertTrue(root.document.surface is Screen)
        try click("second", in: root.document)
        let next = try XCTUnwrap(navigation.controller as? Page)
        XCTAssertEqual(next.barTitle, "second")
        draw(after: 0.05)
        let x = try XCTUnwrap(next.page?.view.shownFrame.minX)
        XCTAssertGreaterThan(x, 0)
        XCTAssertLessThan(x, 400)
        XCTAssertTrue(stage.screen.nestedScreens.contains { $0 === next.document.surface })
        XCTAssertTrue(stage.screen.nestedScreens.contains { $0 === root.document.surface })
        settle()
        XCTAssertFalse(stage.screen.nestedScreens.contains { $0 === root.document.surface })
        XCTAssertEqual(root.events, ["shown", "hidden"])
        try click("back", in: try XCTUnwrap(next.navigationBarSurface))
        settle()
        XCTAssertTrue(navigation.controller === root)
        XCTAssertFalse(stage.screen.nestedScreens.contains { $0 === next.document.surface })
        XCTAssertEqual(next.events, ["shown", "hidden"])
    }

    func testTheCodeEditorTypesCompletesAndSearchesInItsWindow() throws {
        try start(Page("Code", try LoomCompiler.compile("Rect()"), context(.standard)))
        let editor = LoomCodeEditorView(frame: CGRect(origin: .zero, size: size))
        window.root.addSubview(editor)
        editor.setText("Text(\"a\")\n", language: .loom)
        var saves = 0
        editor.onSave = { saves += 1 }
        settle()
        let screen = try XCTUnwrap(editor.view.surface as? Screen)
        func type(_ text: String) { for character in text { screen.edit(0, session: screen.editorSession ?? 0, range: nil, text: String(character), selected: nil) } }
        press(CGPoint(x: 200, y: 300))
        XCTAssertTrue(screen.editing)
        type("VStac")
        XCTAssertEqual(editor.text, "Text(\"a\")\nVStac")
        try press("tab")
        XCTAssertTrue(editor.text.hasPrefix("Text(\"a\")\nVStack"), editor.text)
        for (name, modifiers) in [("home", 18), ("down", 0)] as [(String, UInt32)] { try press(name, modifiers) }
        type("// ")
        XCTAssertTrue(editor.text.hasPrefix("Text(\"a\")\n// VStack"), editor.text)
        try press("z", 18)
        XCTAssertFalse(editor.text.contains("//"), editor.text)
        try press("s", 18)
        XCTAssertEqual(saves, 1)
        try pressAndSettle("f", 18)
        type("text")
        XCTAssertEqual(editor.view.runtime.value(of: "found"), "1 of 1")
        try pressAndSettle("escape")
        type("Rect")
        XCTAssertTrue(editor.text.hasPrefix("Rect(\"a\")"), editor.text)
    }

    func testEscapeReachesTheNewestModalHandlerBeforeThePage() throws {
        let source = """
        state count = 0
        on key(name) { if name == "escape" { count = count + 1 } }
        Rect().fillWidth().fillHeight()
        """
        let page = try shownView(source)
        XCTAssertTrue(window.makeFirstResponder(page))
        let escape = try XCTUnwrap(LoomKeyNames.code(of: "escape")), calendar = NSObject()
        var heard: [String] = []
        window.router.setKey(escape, with: self, priority: .modal) { _ in heard.append("sheet"); return .rejected }
        window.router.setKey(escape, with: calendar, priority: .modal) { _ in heard.append("calendar"); return .invoked }
        try press("escape")
        XCTAssertEqual(heard, ["calendar"])
        XCTAssertEqual(page.runtime.value(of: "count"), .int(0))
        window.router.removeKey(escape, of: calendar)
        try press("escape")
        XCTAssertEqual(heard, ["calendar", "sheet"])
        XCTAssertEqual(page.runtime.value(of: "count"), .int(1))
        page.routesKeys = false
        draw()
        try press("escape")
        XCTAssertEqual(heard, ["calendar", "sheet", "sheet"])
    }

    func testEscapeCancelsMarkedTextBeforeTheModalHandler() throws {
        let view = try shownView("Rect()"), editor = LoomTypesetEditor()
        editor.attach(to: view)
        XCTAssertTrue(window.makeFirstResponder(view))
        editor.mark("ni", selecting: NSRange(location: 2, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(view.isComposingText)
        var heard = 0
        window.router.setKey(try XCTUnwrap(LoomKeyNames.code(of: "escape")), with: self, priority: .modal) { _ in heard += 1; return .invoked }
        try press("escape")
        XCTAssertFalse(view.isComposingText)
        XCTAssertEqual(heard, 0)
        try press("escape")
        XCTAssertEqual(heard, 1)
    }

    private func openSecond() throws {
        if navigation == nil { _ = try startList() }
        let p = try XCTUnwrap(Desktop.holder(of: "second")).tapPoint("second")
        for kind: UInt32 in 0...2 { mouse(kind, Float(p.x), Float(p.y), 0, 1, 0) }
        settle()
        XCTAssertEqual(navigation.controller.barTitle, "second")
    }

    private func pressAndSettle(_ name: String, _ modifiers: UInt32 = 0) throws {
        try press(name, modifiers)
        settle()
    }

    private func pressMouse(_ button: UInt32, at p: CGPoint = CGPoint(x: 5, y: 5)) {
        for kind: UInt32 in 1...2 { mouse(kind, Float(p.x), Float(p.y), button, 1, 0) }
        settle()
    }

    func testTheBackButtonOfTheMouseGoesBackOnPressAndNoNavigationButtonIsAClick() throws {
        _ = try startList()
        let row = try XCTUnwrap(Desktop.holder(of: "second")).tapPoint("second")
        for button: UInt32 in 3...4 { pressMouse(button, at: row) }
        XCTAssertEqual(navigation.controller.barTitle, "Chats")
        try openSecond()
        pressMouse(4)
        mouse(1, 300, 300, 0, 1, 0)
        pressMouse(3)
        mouse(2, 300, 300, 0, 1, 0)
        XCTAssertEqual(navigation.controller.barTitle, "second", "forward does nothing, back waits for the held button")
        mouse(1, 5, 5, 3, 1, 0)
        settle()
        XCTAssertEqual(navigation.controller.barTitle, "Chats")
        try openSecond()
        mouse(1, 300, 300, 1, 1, 0)
        mouse(0, 300, 300, 0, 0, 0)
        pressMouse(3)
        XCTAssertEqual(navigation.controller.barTitle, "Chats", "a release that never came does not hold back")
    }

    func testCtrlBracketAndAltLeftGoBack() throws {
        for (name, modifiers) in [("[", UInt32(18)), ("left", 4)] {
            try openSecond()
            try pressAndSettle(name, modifiers)
            XCTAssertEqual(navigation.controller.barTitle, "Chats", name)
        }
    }

    private func pushPage(_ name: String, _ source: String) throws -> (root: Page, page: Page, screen: Screen) {
        let root = try startList(), page = Page(name, try LoomCompiler.compile(source), context(.standard))
        navigation.push(page)
        settle()
        return (root, page, try XCTUnwrap(page.document.surface as? Screen))
    }

    func testTheKeysStayWithAFieldAndTheBackButtonClosesItsMenuFirst() throws {
        let (_, _, screen) = try pushPage("Field", "VStack { TextField(\"Name\").id(\"name\").frame(width: 200, height: 40) }")
        XCTAssertTrue(screen.focus(on: "name"))
        try press("left", 4)
        typeText(0, session: 0, text: "a")
        try pressAndSettle("[", 18)
        XCTAssertEqual(screen.painter.field?.edit.text, "a")
        XCTAssertEqual(navigation.controller.barTitle, "Field", "Ctrl+[ stays while a text is written")
        press(try screen.tapPoint("name"), button: 1)
        XCTAssertTrue(stage.screen.showsMenu)
        pressMouse(3)
        XCTAssertFalse(stage.screen.showsMenu)
        XCTAssertEqual(navigation.controller.barTitle, "Field")
    }

    func testBackIsEscapeWhileSomethingModalTakesIt() throws {
        try openSecond()
        var heard = 0
        window.router.setKey(53, with: self, priority: .modal) { _ in heard += 1; return .invoked }
        pressMouse(3)
        XCTAssertEqual(heard, 1)
        XCTAssertEqual(navigation.controller.barTitle, "second")
    }

    func testEscapeCancelsADragBeforeTheHostedPageGoesBack() throws {
        let source = """
        state on = false
        state moves = 0
        VStack(spacing: 0, alignment: .leading) {
            Toggle(isOn: $on).id("toggle")
            for row in ["a", "b", "c"] key row { Rect().frame(width: 200, height: 40).onTap {}.id(row) }.onMove { moves = moves + 1 }
        }
        """
        let (root, page, screen) = try pushPage("Rows", source)
        func drag(_ id: String, _ dx: CGFloat, _ dy: CGFloat, isActive: () -> Bool) throws {
            let p = try screen.tapPoint(id), end = CGPoint(x: p.x + dx, y: p.y + dy)
            mouse(1, Float(p.x), Float(p.y), 0, 1, 0)
            mouse(0, Float(end.x), Float(end.y), 1, 1, 0)
            XCTAssertTrue(isActive(), id)
            try press("escape")
            XCTAssertFalse(isActive(), id)
            mouse(2, Float(end.x), Float(end.y), 0, 1, 0)
            settle()
            XCTAssertTrue(navigation.controller === page, id)
        }
        try drag("toggle", 14, 0) { screen.painter.toggleDrag != nil }
        try drag("a", 0, 60) { screen.reorder?.drag.isActive == true }
        XCTAssertEqual([page.document.runtime.value(of: "on"), page.document.runtime.value(of: "moves")], [.bool(false), .int(0)])
        try pressAndSettle("escape")
        XCTAssertTrue(navigation.controller === root)
    }

    func testAShortcutWithASignReachesTheWindowOnceAndLeavesTheFieldAlone() throws {
        let page = Page("Signs", try LoomCompiler.compile("""
        state name = "ab"
        state keys = []
        on key(name) { keys = keys + [name] }
        on fieldKey(name) { keys = keys + [name] }
        TextField("Name", text: $name).frame(width: 200, height: 30).id("field")
        """), context(.standard))
        page.document.routesKeys = true
        try start(page)
        var heard: [String] = []
        for sign in LoomKeyNames.signs {
            window.router.setKey(try XCTUnwrap(LoomKeyNames.code(of: sign)), with: self, priority: .modal) { event in
                heard.append(sign + (event.eventModifiers.contains(.shift) ? " shift" : "") + (event.isARepeat ? " again" : ""))
                return .invoked
            }
        }
        for focuses in [false, true] {
            if focuses { XCTAssertTrue(page.document.focusField(id: "field")) }
            settle()
            XCTAssertEqual(stage.screen.editing, focuses)
            for sign in LoomKeyNames.signs {
                for modifiers: UInt32 in [18, 19, 50] { try press(sign, modifiers) }
                XCTAssertEqual(heard, [sign, sign + " shift", sign + " again"])
                heard = []
            }
        }
        XCTAssertEqual(page.document.runtime.value(of: "name"), "ab")
        XCTAssertEqual(page.document.runtime.value(of: "keys"), .list([]))
    }

    func testTheBarShowsWhatAClickInTheListCounted() throws {
        for inRust in [false, true] {
            hold(RustHostedPage.isOn, inRust) { RustHostedPage.isOn = $0 }
            let page = Page("0", try LoomCompiler.compile("state count = \"0\"\nstate box = nil\nScrollView { Rect().fillWidth().frame(height: 200).onTap { count = count == \"0\" ? \"1\" : \"2\" }.id(\"row\") }.geometry($box)"), context(.standard))
            try start(page)
            page.document.onUpdate = { [unowned page] _ in page.barTitle = page.document.value(of: "count")?.asString ?? "" }
            for title in ["1", "2"] {
                try click("row", in: page.document)
                settle()
                XCTAssertEqual(page.navigationBarSurface?.element(id: "title")?.style.text, title, "in Rust: \(inRust)")
            }
        }
    }

    func testTheAppHearsOnceOfADroppedRow() throws {
        let source = """
        state rows = ["a", "b", "c"]
        state moves = []
        VStack(spacing: 0) {
            for row in rows key row { HStack { Media(row).frame(width: 30, height: 30).id(row) }.frame(width: 200, height: 40) }
                .onMove { rows = ["b", "c", "a"]; moves = moves + [str(from) + str(to)] }
        }
        """
        for (inRust, isBack) in [(false, false), (false, true), (true, false), (true, true)] {
            hold(RustHostedPage.isOn, inRust) { RustHostedPage.isOn = $0 }
            var hosts: [String: LoomHostView] = [:], heard: [Value?] = []
            let moves: Value = .list(isBack ? [] : ["02"]), name = "in Rust: \(inRust), back: \(isBack)"
            let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(origin: .zero, size: size), media: { element, _ in
                let host = LoomHostView(frame: .zero)
                hosts[element.style.image] = host
                return LoomViewSlot(host)
            }, trust: .app)
            try show(view)
            settle()
            let start = view.convert(view.rect(of: try XCTUnwrap(view.element(id: "a"))).origin, to: nil)
            view.onUpdate = { [unowned view] _ in heard.append(view.value(of: "moves")) }
            mouse(1, Float(start.x), Float(start.y), 0, 1, 0)
            for step in (1...12).map({ Float($0) * 7 }) + (isBack ? [30, 15] : []) {
                mouse(0, Float(start.x), Float(start.y) + step, 1, 1, 0)
                draw()
            }
            mouse(2, Float(start.x), Float(start.y) + (isBack ? 15 : 84), 0, 1, 0)
            settle()
            XCTAssertEqual(view.value(of: "moves"), moves, name)
            XCTAssertEqual(heard.last, moves, name)
            for (id, host) in hosts { XCTAssertEqual(host.frame.minY, view.rect(of: try XCTUnwrap(view.element(id: id))).minY, accuracy: 0.5, "\(id) \(name)") }
        }
    }

    func testEscapeAndASwipeGoBackAndAShortSwipeDoesNot() throws {
        let root = try startList()
        try click("first", in: root.document)
        settle()
        try pressAndSettle("escape")
        XCTAssertTrue(navigation.controller === root)

        try click("first", in: root.document)
        settle()
        let page = navigation.controller
        for dx in [5, 20, 20] as [Float] { scroll(200, 300, dx, 0, true); draw(after: 0.05) }
        draw(after: 0.3)
        _ = stage.endScroll(.ended)
        settle()
        XCTAssertTrue(navigation.controller === page)
        for dx in [5, 120, 120] as [Float] { scroll(200, 300, dx, 0, true); draw(after: 0.05) }
        _ = stage.endScroll(.ended)
        settle()
        XCTAssertTrue(navigation.controller === root)
    }

    func testAPressScalesTheWholeHostUntilItsActionRan() throws {
        _ = try startList()
        let source = "ZStack { Rect().fill(.accent).fillWidth().fillHeight() Media(\"slot\").frame(width: 20, height: 10) }.fillWidth().fillHeight().pressScale(0.5).onTap { emit(\"open\") }.id(\"avatar\")"
        let rest = CGRect(x: 100, y: 200, width: 40, height: 40), slot = LoomViewSlot(LoomHostView(frame: .zero))
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: rest, media: { _, _ in slot }, trust: .app)
        slot.view.backgroundColor = LoomColor(red: 0, green: 0, blue: 0, alpha: 1)
        window.root.addSubview(view)
        settle()
        var scales: [CGFloat] = []
        view.onEmit = { [unowned view] _, _ in scales.append(view.pressScale) }
        let screen = try XCTUnwrap(view.surface as? Screen), corner = CGPoint(x: 102, y: 202)
        func press(_ kind: UInt32) { mouse(kind, Float(corner.x), Float(corner.y), 0, 1, 0) }
        func slotWidth() -> Value? { shown("fill").last { $0["fill"] == .string("#000000ff") }?["width"] }

        press(0)
        press(1)
        draw(after: 0.4)
        XCTAssertEqual(view.pressScale, 1, "a view scales its own element unless it is told otherwise")
        XCTAssertFalse(screen.painter.presses.isEmpty)
        press(2)
        settle()
        XCTAssertTrue(screen.painter.presses.isEmpty)

        view.scalesHostLayerOnPress = true
        press(1)
        draw(after: 0.05)
        XCTAssertGreaterThan(view.pressScale, 0.5)
        XCTAssertLessThan(view.pressScale, 1)
        draw(after: 0.4)
        XCTAssertEqual(view.shownFrame, CGRect(x: 110, y: 210, width: 20, height: 20))
        XCTAssertEqual(slotWidth(), .double(10), "what the view hosts shrinks with it")
        XCTAssertTrue(screen.painter.presses.isEmpty)
        press(2)
        settle()
        XCTAssertEqual(scales, [1, 0.5], "a click at the edge counts, and the view is still small when its action runs")
        XCTAssertEqual(view.shownFrame, rest)
        XCTAssertEqual(slotWidth(), .double(20))

        press(1)
        draw(after: 0.4)
        mouse(0, 10, 10, 1, 1, 0)
        draw(after: 0.4)
        XCTAssertEqual(view.shownFrame, rest, "the pointer left")
        mouse(2, 10, 10, 0, 1, 0)

        hold(LoomView.allowsPressScaling, false) { LoomView.allowsPressScaling = $0 }
        for host in [true, false] {
            view.scalesHostLayerOnPress = host
            press(1)
            draw(after: 0.4)
            XCTAssertEqual(view.pressScale, 1)
            XCTAssertTrue(screen.painter.presses.isEmpty)
            press(2)
        }
        XCTAssertEqual(scales, [1, 0.5, 1, 1])
    }

    private func show(_ view: LoomHostView) throws {
        try openWindow("Loom", with: view)
        settle()
    }

    private final class Zoom: LoomHostView {
        var takes = true, forwards = false, heard: [String] = []
        override func magnify(with event: LoomInputEvent) {
            heard.append(DesktopStageTests.text(event))
            if forwards { nextResponder?.magnify(with: event) } else if !takes { super.magnify(with: event) }
        }
        var turns: [String] = []
        override func rotate(with event: LoomInputEvent) {
            turns.append("\(event.eventKind == .rotate) \(event.eventPhase.rawValue) \(event.rotation)")
            if !takes { super.rotate(with: event) }
        }
    }

    private static func text(_ event: LoomInputEvent) -> String {
        "\(event.eventPhase.rawValue) \(event.magnification) at \(Int(event.locationInWindow.x)),\(Int(event.locationInWindow.y))"
    }

    private func pinch(from start: CGPoint, to end: CGPoint, _ last: Screen.Pinch = .ended, afterBegan: () -> Void = {}) {
        stage.screen.pinch(start, by: 0, .began)
        afterBegan()
        stage.screen.pinch(end, by: 0.5, .changed)
        stage.screen.pinch(end, by: 0, last)
    }

    private func pinched() throws -> (outer: LoomView, inner: LoomView) {
        func view(_ name: String, _ y: CGFloat) throws -> LoomView {
            try hosted(#"VStack(spacing: 0) { Rect().frame(width: 200, height: 100).onMagnify { emit("\#(name)", magnification, ended, x, y, cancelled) }; Rect().frame(width: 200, height: 100) }"#, CGRect(x: 0, y: y, width: 200, height: 200))
        }
        let outer = try view("outer", 0), inner = try view("inner", 50)
        try show(outer)
        outer.addSubview(inner)
        draw()
        return (outer, inner)
    }

    private func wrap(_ child: LoomHostView, in parent: LoomHostView, inside outer: LoomHostView) {
        child.removeFromSuperview()
        outer.addSubview(parent)
        parent.addSubview(child)
        draw()
    }

    func testAPinchReachesTheElementThenTheHostAndThenTheViewAround() throws {
        let (outer, inner) = try pinched()
        var heard: [String] = [], takes = true
        for view in [outer, inner] { view.onEmit = { name, arguments in heard.append(([name] + arguments.map(\.text)).joined(separator: " ")) } }
        inner.onHostMagnify = { heard.append("inner host " + Self.text($0)); return takes }
        outer.onHostMagnify = { heard.append("outer host " + Self.text($0)); return true }
        pinch(from: CGPoint(x: 20, y: 60), to: CGPoint(x: 30, y: 180))
        XCTAssertEqual(heard, ["inner 0 false 20 10 false", "inner 0.5 false 30 130 false", "inner 0 true 30 130 false"])
        heard = []
        pinch(from: CGPoint(x: 20, y: 160), to: CGPoint(x: 30, y: 60), .cancelled)
        XCTAssertEqual(heard, ["inner host 1 0.0 at 20,160", "inner host 4 0.5 at 30,60", "inner host 16 0.0 at 30,60"])
        (heard, takes) = ([], false)
        pinch(from: CGPoint(x: 20, y: 160), to: CGPoint(x: 30, y: 170))
        XCTAssertEqual(heard, ["1 0.0 at 20,160", "4 0.5 at 30,170", "8 0.0 at 30,170"].flatMap { ["inner host " + $0, "outer host " + $0] })
        heard = []
        inner.frame.origin.y = -60
        draw()
        pinch(from: CGPoint(x: 20, y: 70), to: CGPoint(x: 20, y: 80))
        XCTAssertEqual(heard, ["inner host 1 0.0 at 20,70", "outer 0 false 20 70 false", "inner host 4 0.5 at 20,80", "outer 0.5 false 20 80 false", "inner host 8 0.0 at 20,80", "outer 0 true 20 80 false"])
        stage.screen.pinch(CGPoint(x: 20, y: 70), by: 0.5, .changed)
        XCTAssertEqual(heard.count, 6)
    }

    func testATurnReachesAHostedViewThenTheViewThatTurnsAroundIt() throws {
        let outer = try hosted(#"Rect().frame(width: 200, height: 200).onRotate { emit("outer", degrees, ended, x, y, cancelled) }"#, CGRect(x: 0, y: 0, width: 200, height: 200))
        let inner = try hosted(#"Rect().frame(width: 200, height: 100).onMagnify { emit("inner", magnification) }"#, CGRect(x: 0, y: 100, width: 200, height: 100))
        let hosted = Zoom(frame: CGRect(x: 0, y: 0, width: 200, height: 100))
        hosted.takes = false
        try show(outer)
        outer.addSubview(inner)
        inner.addSubview(hosted)
        draw()
        var heard: [String] = []
        for view in [outer, inner] { view.onEmit = { name, arguments in heard.append(([name] + arguments.map(\.text)).joined(separator: " ")) } }
        stage.screen.twist(CGPoint(x: 20, y: 160), by: 0, .began)
        stage.screen.twist(CGPoint(x: 30, y: 170), by: -12, .changed)
        inner.removeFromSuperview()
        draw()
        stage.screen.twist(CGPoint(x: 30, y: 170), by: 3, .changed)
        XCTAssertEqual(hosted.turns, ["true 1 0.0", "true 4 -12.0", "true 16 0.0"])
        XCTAssertEqual(hosted.heard, [])
        XCTAssertEqual(heard, ["outer 0 false 20 160 false", "outer -12 false 30 170 false", "outer 0 true 30 170 true"])
    }

    func testAPinchOfARemovedViewIsCancelledOnceForItAndTheViewAround() throws {
        for (chosen, between) in [(false, false), (true, false), (false, true)] {
            let (outer, inner) = try pinched(), holder = LoomHostView(frame: outer.bounds)
            if between { wrap(inner, in: holder, inside: outer) }
            if chosen { inner.nextResponder = outer }
            var heard: [String] = []
            inner.onHostMagnify = { heard.append("inner " + Self.text($0)); return false }
            outer.onHostMagnify = { heard.append("outer " + Self.text($0)); return true }
            stage.screen.pinch(CGPoint(x: 20, y: 160), by: 0, .began)
            XCTAssertEqual(heard.map { $0.prefix(7) }, ["inner 1", "outer 1"])
            heard = []
            (between ? holder : inner).removeFromSuperview()
            draw()
            XCTAssertEqual(heard.map { $0.prefix(8) }, ["inner 16", "outer 16"], "chosen \(chosen), between \(between)")
            stage.screen.pinch(CGPoint(x: 20, y: 160), by: 0.5, .changed)
            XCTAssertEqual(heard.count, 2)
        }
    }

    func testARemovedViewThatTookThePinchIsTheOnlyOneToHearItsEnd() throws {
        let (outer, inner) = try pinched()
        var heard: [String] = []
        inner.onHostMagnify = { heard.append("inner " + Self.text($0)); return true }
        outer.onHostMagnify = { heard.append("outer " + Self.text($0)); return true }
        stage.screen.pinch(CGPoint(x: 20, y: 160), by: 0, .began)
        stage.screen.pinch(CGPoint(x: 20, y: 160), by: 0.5, .changed)
        XCTAssertEqual(heard.map { $0.prefix(7) }, ["inner 1", "inner 4"])
        heard = []
        inner.removeFromSuperview()
        draw()
        XCTAssertEqual(heard.map { $0.prefix(8) }, ["inner 16"])
    }

    func testARemovedHostViewThatTookThePinchKeepsItToItself() throws {
        let (outer, inner) = try pinched(), zoom = Zoom(frame: CGRect(x: 0, y: 100, width: 200, height: 100))
        var heard: [String] = []
        for view in [outer, inner] { view.onHostMagnify = { heard.append(Self.text($0)); return true } }
        for last in [Screen.Pinch.ended, .cancelled] {
            inner.addSubview(zoom)
            draw()
            pinch(from: CGPoint(x: 20, y: 160), to: CGPoint(x: 20, y: 170), last) { zoom.removeFromSuperview() }
        }
        XCTAssertEqual(zoom.heard, ["1 0.0 at 20,160", "4 0.5 at 20,170", "8 0.0 at 20,170", "1 0.0 at 20,160", "4 0.5 at 20,170", "16 0.0 at 20,170"])
        XCTAssertEqual(heard, [])
    }

    func testAHostViewAroundThatTookThePinchHearsItsEndWhenTheViewInsideIsRemoved() throws {
        let (outer, inner) = try pinched(), zoom = Zoom(frame: outer.bounds)
        wrap(inner, in: zoom, inside: outer)
        var heard: [String] = []
        outer.onHostMagnify = { heard.append(Self.text($0)); return true }
        stage.screen.pinch(CGPoint(x: 20, y: 160), by: 0, .began)
        inner.removeFromSuperview()
        draw()
        XCTAssertEqual(zoom.heard.map { $0.prefix(2) }, ["1 ", "16"])
        XCTAssertEqual(heard, [])
    }

    func testAPinchAHostViewForwardsByItselfStillEndsForTheViewAround() throws {
        let (_, inner) = try pinched(), zoom = Zoom(frame: CGRect(x: 0, y: 100, width: 200, height: 100))
        inner.addSubview(zoom)
        draw()
        zoom.forwards = true
        var heard: [String] = []
        inner.onHostMagnify = { heard.append(Self.text($0)); return true }
        stage.screen.pinch(CGPoint(x: 20, y: 160), by: 0, .began)
        zoom.removeFromSuperview()
        stage.screen.pinch(CGPoint(x: 20, y: 170), by: 0, .ended)
        XCTAssertEqual(heard, ["1 0.0 at 20,160", "8 0.0 at 20,170"])
    }

    func testAPinchStartsAtTheHostViewUnderIt() throws {
        let (_, inner) = try pinched(), zoom = Zoom(frame: CGRect(x: 0, y: 100, width: 200, height: 100))
        inner.addSubview(zoom)
        draw()
        var heard: [String] = []
        inner.onHostMagnify = { heard.append(Self.text($0)); return true }
        let phases = ["1 0.0 at 20,160", "4 0.5 at 20,170", "8 0.0 at 20,170"]
        pinch(from: CGPoint(x: 20, y: 160), to: CGPoint(x: 20, y: 170))
        XCTAssertEqual(zoom.heard, phases)
        XCTAssertEqual(heard, [])
        zoom.takes = false
        pinch(from: CGPoint(x: 20, y: 160), to: CGPoint(x: 20, y: 170))
        XCTAssertEqual(zoom.heard, phases + phases)
        XCTAssertEqual(heard, phases)
        (zoom.heard, heard) = ([], [])
        pinch(from: CGPoint(x: 20, y: 160), to: CGPoint(x: 20, y: 170)) { zoom.removeFromSuperview() }
        XCTAssertEqual(zoom.heard, phases)
        XCTAssertEqual(heard, phases)
    }

    func testAHostedViewKnowsWhichOfItsElementsAreShown() throws {
        let view = try shownView(#"""
        state isHidden = false
        VStack(spacing: 0) {
            VStack { Text("note").id("note") }.frame(height: 20).hidden(isHidden)
            ScrollView { List(spacing: 0) { for i in range(0, 1000) key i { Rect().fillWidth().frame(height: 50).id("row" + str(i)) } } }.id("feed").fillWidth().fillHeight()
        }
        """#)
        let feed = try XCTUnwrap(view.scrollElement(id: "feed")), note = try XCTUnwrap(view.element(id: "note")), first = try XCTUnwrap(view.element(id: "row0"))
        XCTAssertTrue(view.isRendered(note) && view.isRendered(first))
        view.runtime.set("isHidden", .bool(true))
        view.scroll(feed, toOffset: 20000, animated: false)
        draw(after: 0.01)
        XCTAssertFalse(view.isRendered(note))
        XCTAssertNil(view.element(id: "row0"))
        XCTAssertTrue(view.isRendered(try XCTUnwrap(view.element(id: "row400"))))
    }

    func testAHostedViewHearsWhenTheUserScrollsAndGlides() throws {
        let view = try shownView(#"Scroll { VStack { for i in range(40) key i { Rect().fillWidth().frame(height: 50) } } }.id("feed").fillWidth().fillHeight()"#)
        let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
        var heard: [String] = []
        view.addLiveScrollObserver { heard.append($1 ? "started" : "ended \($0 === feed)") }
        view.onGlidePath = { _ in heard.append("glides") }
        for _ in 0..<3 { scroll(200, 300, 0, -20, true); draw(after: 0.01) }
        XCTAssertGreaterThan(feed.scrollOffset.y, 0)
        XCTAssertEqual(heard, ["started"])
        XCTAssertTrue(view.isScrollTouched(feed))
        XCTAssertFalse(view.isGliding(feed))
        XCTAssertNil(view.animatedScrollOffset(of: feed))
        _ = stage.endScroll(.ended)
        _ = stage.screen.lift()
        XCTAssertFalse(view.isScrollTouched(feed))
        for _ in 0..<3 {
            XCTAssertTrue(stage.screen.glide(CGPoint(x: 200, y: 300), dx: 0, dy: -20))
            draw(after: 0.01)
        }
        XCTAssertTrue(view.isGliding(feed))
        XCTAssertEqual(view.animatedScrollOffset(of: feed), feed.scrollOffset.y)
        XCTAssertFalse(view.isScrollTouched(feed))
        let offset = feed.scrollOffset.y
        view.scrollByUser(feed, by: 30)
        XCTAssertEqual(feed.scrollOffset.y, offset + 30, accuracy: 0.5)
        XCTAssertFalse(view.isGliding(feed))
        XCTAssertEqual(heard, ["started", "glides", "ended true"])
    }

    func testAWheelTellsTheDocumentButNotTheHostThatItScrolls() throws {
        let view = try shownView(#"""
        state phases = []
        on liveScroll(phase) { phases = phases + [phase] }
        Scroll { VStack { for i in range(40) key i { Rect().fillWidth().frame(height: 50) } } }.id("feed").fillWidth().fillHeight()
        """#)
        let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
        var heard: [Bool] = []
        view.addLiveScrollObserver { heard.append($1) }
        func phases() -> [String] { view.runtime.value(of: "phases")?.asList?.compactMap(\.asString) ?? [] }
        for _ in 0..<2 { scroll(200, 300, 0, -40, false); draw(after: 0.01) }
        XCTAssertEqual(feed.scrollOffset.y, 80, accuracy: 0.5)
        XCTAssertEqual(phases(), ["began", "changed", "changed"])
        XCTAssertEqual(heard, [])
        XCTAssertFalse(view.isScrollTouched(feed))
        scroll(200, 300, 0, -20, true)
        XCTAssertEqual(phases(), ["began", "changed", "changed", "ended", "began", "changed"])
        XCTAssertEqual(heard, [true])
        XCTAssertTrue(view.isScrollTouched(feed))
        XCTAssertNil(view.animatedScrollOffset(of: feed))
        scroll(200, 300, 0, -40, false)
        XCTAssertEqual(heard, [true, false])
        XCTAssertFalse(view.isScrollTouched(feed))
    }

    private func startSpokenViews(_ names: [String]) throws -> [LoomView] {
        let views = try names.enumerated().map { index, name in
            LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight().onTap { emit(\"tap\") }.accessibilityLabel(\"\(name)\").accessibility(role: \"button\")"),
                     context: context(.standard), frame: CGRect(x: 0, y: index * 40, width: 100, height: 30), trust: .app)
        }
        let root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        views.forEach(root.addSubview)
        try show(root)
        return views
    }

    private func spoken() -> [String] { stage.screen.accessNodes().filter { !$0.label.isEmpty }.map(\.label) }

    func testAViewInASlotFollowsTheAccessibilityRoleOfItsElement() throws {
        func read(_ role: String, onSlot: Bool, holds content: (LoomView) -> LoomHostView = { $0 }) throws -> [[String]] {
            let inner = LoomView(document: try LoomCompiler.compile("Text(\"amber leaf\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
            let slot = "Media(\"slot\").frame(width: 80, height: 40)", role = ".accessibility(role: \"\(role)\")", held = content(inner)
            let source = "VStack { VStack { \(onSlot ? slot + role : slot) }\(onSlot ? "" : role); Text(\"own\") }"
            try show(LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), media: { _, _ in LoomViewSlot(held) }, trust: .app))
            return [false, true].map { readsSensitive in stage.screen.accessNodes(readsSensitive: readsSensitive).map(\.label).filter { !$0.isEmpty } }
        }
        func boxed(_ view: LoomView) -> LoomHostView {
            let box = LoomHostView(frame: view.frame)
            box.addSubview(view)
            return box
        }
        for onSlot in [true, false] {
            XCTAssertEqual(try read("groupWithChildren", onSlot: onSlot), [["own", "amber leaf"], ["own", "amber leaf"]])
            XCTAssertEqual(try read("sensitive", onSlot: onSlot), [["own"], ["own", "amber leaf"]])
            XCTAssertEqual(try read("sensitive", onSlot: onSlot, holds: boxed), [["own"], ["own", "amber leaf"]])
            XCTAssertEqual(try read("none", onSlot: onSlot), [["own"], ["own"]])
        }
    }

    private func read(sensitive: Bool = false) -> [String] { stage.screen.accessNodes(readsSensitive: sensitive).map(\.label).filter { !$0.isEmpty } }

    private func document(_ source: String, _ slots: [String: LoomHostView] = [:], height: CGFloat = 40) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: height),
                 media: { element, _ in slots[element.style.image].map { LoomViewSlot($0) } }, trust: .app)
    }

    func testNestedSlotsFollowTheRolesOfEveryElementAroundThem() throws {
        for (role, whileReading) in [("sensitive", ["top", "middle", "deep"]), ("none", ["top"])] {
            let deep = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 20))
            deep.addSubview(try document("Text(\"deep\")"))
            let middle = try document("VStack { Text(\"middle\"); Media(\"deep\").frame(width: 80, height: 20) }", ["deep": deep])
            let top = try document("VStack { Text(\"top\"); VStack { Media(\"middle\").frame(width: 80, height: 40) }.accessibility(role: \"\(role)\") }", ["middle": middle], height: 100)
            try show(top)
            XCTAssertEqual(read(), ["top"])
            XCTAssertEqual(read(sensitive: true), whileReading)
        }
        let deep = try document("Text(\"deep\")")
        let middle = try document("VStack { Text(\"middle\"); Media(\"deep\").frame(width: 80, height: 20).accessibility(role: \"sensitive\") }", ["deep": deep])
        try show(try document("Media(\"middle\").frame(width: 80, height: 40)", ["middle": middle], height: 100))
        XCTAssertEqual(read(), ["middle"])
    }

    func testTheDocumentOfALayerFollowsTheRoleOfItsElement() throws {
        for (role, quiet, reading) in [("group", ["amber leaf"], ["amber leaf"]), ("sensitive", [], ["amber leaf"]), ("none", [], [])] {
            let host = LoomLayerHost(document: try LoomCompiler.compile("Text(\"amber leaf\")"), size: CGSize(width: 60, height: 40), trust: .app)
            let view = LoomView(document: try LoomCompiler.compile("VStack { Media(\"layer\").frame(width: 60, height: 40) }.accessibility(role: \"\(role == "group" ? "groupWithChildren" : role)\")"),
                                context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), layers: { _ in LoomHostedArtwork(host.layer) }, trust: .app)
            try show(view)
            XCTAssertEqual(read(), quiet, role)
            XCTAssertEqual(read(sensitive: true), reading, role)
        }
    }

    private func layerHost(_ source: String) throws -> LoomLayerHost { LoomLayerHost(document: try LoomCompiler.compile(source), size: CGSize(width: 60, height: 20), trust: .app) }

    private func layerView(_ host: LoomLayerHost) -> LoomLayerView {
        let layer = LoomDocumentLayer()
        layer.anchorPoint = .zero
        layer.frame = CGRect(x: 0, y: 0, width: 60, height: 20)
        layer.host = host
        return LoomLayerView(layer)
    }

    func testAReleasedViewKeepsTheRoleOfItsSlotUntilItLeaves() throws {
        for (role, reading) in [("sensitive", ["own", "amber leaf"]), ("none", ["own"])] {
            let inner = try document("Text(\"amber leaf\")"), root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 200))
            let outer = try document("state wide = false\nVStack { VStack { Media(\"slot\").frame(width: 80, height: 40).id(\"slot\") }.accessibility(role: \"\(role)\"); Text(\"own\").padding(wide ? 4 : 0) }", ["slot": inner], height: 100)
            root.addSubview(outer)
            try show(root)
            XCTAssertIdentical(outer.releaseNative(for: try XCTUnwrap(outer.element(id: "slot"))), inner)
            XCTAssertIdentical(inner.superview, outer)
            XCTAssertEqual(read(), ["own"], role)
            outer.runtime.set("wide", .bool(true))
            settle()
            XCTAssertEqual(read(), ["own"], role)
            XCTAssertEqual(Set(read(sensitive: true)), Set(reading), role)
            root.addSubview(inner)
            settle()
            XCTAssertEqual(Set(read()), ["own", "amber leaf"], role)
        }
    }

    func testADocumentInALayerInsideAnotherOneFollowsTheRolesAroundBoth() throws {
        for (role, quiet, reading) in [("groupWithChildren", ["middle", "deep"], ["middle", "deep"]), ("sensitive", [], ["middle", "deep"]), ("none", [], [])] as [(String, Set<String>, Set<String>)] {
            let deep = LoomHostView(frame: CGRect(x: 0, y: 0, width: 60, height: 20)), middle = try layerHost("Text(\"middle\")")
            let held = layerView(try layerHost("Text(\"deep\")"))
            deep.layer?.addSublayer(held.hosted)
            middle.view.addSubview(deep)
            try show(try document("VStack { Media(\"slot\").frame(width: 80, height: 40).accessibility(role: \"\(role)\") }", ["slot": layerView(middle)]))
            XCTAssertEqual(Set(read()), quiet, role)
            XCTAssertEqual(Set(read(sensitive: true)), reading, role)
        }
    }

    func testAViewAddedToASensitiveDocumentIsOnlyReadToAScreenReader() throws {
        for (role, quiet) in [("sensitive", []), ("groupWithChildren", ["added", "page"])] as [(String, Set<String>)] {
            let page = try document("VStack { Text(\"page\") }.accessibility(role: \"\(role)\")")
            page.addSubview(try document("Text(\"added\")"))
            try show(page)
            XCTAssertEqual(Set(read()), quiet, role)
            XCTAssertEqual(Set(read(sensitive: true)), ["added", "page"], role)
        }
    }

    func testNothingInsideAViewHiddenFromAccessibilityIsRead() throws {
        for isLayer in [false, true] {
            let page = try document("Text(\"page\")"), inner = try document("Text(\"inner\")")
            page.addSubview(isLayer ? layerView(try layerHost("Text(\"inner\")")) : inner)
            try show(page)
            XCTAssertEqual(Set(read()), ["page", "inner"])
            page.hideFromAccessibility()
            settle()
            XCTAssertEqual(read(), [])
            XCTAssertEqual(read(sensitive: true), [])
        }
        let shown = try document("Text(\"page\")"), kept = try document("Text(\"kept\")")
        shown.addSubview(layerView(try layerHost("Text(\"inner\")")))
        shown.addSubview(kept)
        try show(shown)
        shown.hostAccessibilityChildren = { _ in [kept] }
        XCTAssertEqual(read(), ["kept"])
        shown.isAccessibilityHidden = true
        settle()
        XCTAssertEqual(read(), ["kept"])
        let page = try document("Text(\"page\")"), inner = try document("Text(\"inner\")"), root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        root.addSubview(page)
        page.addSubview(inner)
        page.hideFromAccessibility()
        inner.hostAccessibilityParent = { _ in root }
        try show(root)
        XCTAssertEqual(read(), ["inner"])
    }

    func testTheEndOfWorkInASensitiveSlotIsOnlyToldToAScreenReader() throws {
        func words(_ role: String, readsSensitive: Bool) throws -> [String] {
            let inner = try document("state busy = true\nVStack { Text(\"amber leaf\") }.busy(busy)")
            try show(try document("VStack { Media(\"slot\").frame(width: 80, height: 40) }.accessibility(role: \"\(role)\")", ["slot": inner]))
            return (0..<4).flatMap { step -> [String] in
                if step == 2 { inner.runtime.set("busy", .bool(false)); settle() }
                return stage.screen.busyNodes(at: 100 + Double(step), frame: UInt32(step + 1), readsSensitive: readsSensitive).nodes.map(\.label)
            }
        }
        for (role, readsSensitive, isTold) in [("groupWithChildren", false, true), ("sensitive", true, true), ("sensitive", false, false), ("none", true, false)] {
            XCTAssertEqual(try words(role, readsSensitive: readsSensitive).contains("Done"), isTold, role)
        }
    }

    func testAViewThatMovesOutOfASensitiveSlotIsReadAgain() throws {
        let inner = try document("Text(\"amber leaf\")"), root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 200))
        let outer = try document("VStack { Media(\"slot\").frame(width: 80, height: 40).accessibility(role: \"sensitive\") }", ["slot": inner])
        root.addSubview(outer)
        try show(root)
        XCTAssertEqual(read(), [])
        inner.removeFromSuperview()
        root.addSubview(inner)
        settle()
        XCTAssertEqual(read(), ["amber leaf"])
        inner.removeFromSuperview()
        outer.media = { _, _ in LoomViewSlot(inner) }
        settle()
        XCTAssertEqual(read(), [])
    }

    func testMembersUnderACoverAreSilentUntilItGoes() throws {
        let views = try Dictionary(uniqueKeysWithValues: ["history", "composer", "cover"].map { ($0, try document("Text(\"\($0)\")") as LoomHostView) })
        let page = try document("""
        state covered = false
        ZStack(alignment: .topLeading) {
            for id in ["history", "composer"] key id { Media(id).frame(width: 80, height: 40).accessibility(role: covered ? "none" : "").id(id) }
            if covered { Media("cover").frame(width: 80, height: 40).id("cover") }
        }
        """, views, height: 100)
        try show(page)
        for (covered, heard) in [(false, ["history", "composer"]), (true, ["cover"]), (false, ["history", "composer"])] {
            page.runtime.set("covered", .bool(covered))
            settle()
            XCTAssertEqual(read(), heard)
            XCTAssertEqual(read(sensitive: true), heard)
        }
    }

    func testADocumentIsReadWithTheAccessibilityParentOfItsHost() throws {
        let views = try startSpokenViews(["page", "footer", "block", "rows"])
        XCTAssertEqual(spoken(), ["page", "footer", "block", "rows"])
        views[2].hostAccessibilityParent = { _ in views[0] }
        views[3].hostAccessibilityParent = { [weak page = views[0]] fallback in page ?? fallback() }
        XCTAssertEqual(spoken(), ["page", "block", "rows", "footer"])
        views[2].hostAccessibilityParent = { fallback in fallback() }
        XCTAssertEqual(spoken(), ["page", "rows", "footer", "block"])
        views[2].hostAccessibilityParent = { _ in nil }
        XCTAssertEqual(spoken(), ["page", "rows", "footer"])
    }

    func testADocumentWithoutAnAccessibilityHitHasNoPlaceUnderThePointer() throws {
        let views = try startSpokenViews(["page", "cover"])
        func frames() -> [CGRect] { stage.screen.accessNodes().filter { !$0.label.isEmpty }.map(\.frame) }
        let placed = [CGRect(x: 0, y: 0, width: 100, height: 30), CGRect(x: 0, y: 40, width: 100, height: 30)]
        XCTAssertEqual(frames(), placed)
        var asked: [CGPoint] = []
        views[1].hostAccessibilityHitTest = { point, fallback in asked.append(point); return fallback() }
        XCTAssertEqual(frames(), placed)
        XCTAssertEqual(asked, [window.convertPoint(toScreen: CGPoint(x: 50, y: 55))])
        views[1].hostAccessibilityHitTest = { _, _ in nil }
        XCTAssertEqual(frames(), [placed[0], .zero])
        XCTAssertEqual(spoken(), ["page", "cover"])
    }

    private final class SpokenRow {
        var read = LoomHostAccessibility()
        init(_ label: String, frame: CGRect? = nil, children: [Any] = []) { (read.role, read.label, read.screenFrame, read.children) = ("group", label, frame, children) }
    }

    private func readSpokenRows() {
        hold(LoomView.readHostAccessibility, { ($0 as? SpokenRow)?.read }) { LoomView.readHostAccessibility = $0 }
    }

    private func perform(_ action: Access.Action, on label: String, value: Double = 0) throws {
        let screen = stage.screen, nodes = screen.accessNodes(), node = try XCTUnwrap(nodes.first { $0.label == label })
        screen.described = Dictionary(nodes.map { (Screen.Described(id: $0.id, part: $0.part), $0) }, uniquingKeysWith: { first, _ in first })
        XCTAssertEqual(screen.described.count, nodes.count)
        screen.perform(node.id, part: node.part, action: action.rawValue, value: value, text: "")
    }

    func testAHostedListGivesItsRowsToTheScreenReaderInPlaceOfItsDocument() throws {
        readSpokenRows()
        let views = try startSpokenViews(["page", "history", "footer"]), extra = LoomHostView(frame: CGRect(x: 0, y: 0, width: 50, height: 10))
        let drawn = LoomView(document: try LoomCompiler.compile("Text(\"drawn\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 50, height: 10), trust: .app)
        let button = LoomView(document: try LoomCompiler.compile("Text(\"button\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 50, height: 10), trust: .app)
        views[1].addSubview(drawn)
        views[1].addSubview(extra)
        extra.addSubview(button)
        settle()
        XCTAssertEqual(spoken(), ["page", "history", "drawn", "button", "footer"])
        window.origin = CGPoint(x: 1000, y: 500)
        var heard: [String] = []
        let link = SpokenRow("link"), first = SpokenRow("Ann, hello", frame: CGRect(x: 1000, y: 545, width: 100, height: 10), children: [link]), second = SpokenRow("Bob, hi", frame: CGRect(x: 1000, y: 700, width: 100, height: 10))
        first.read.value = "10:15"
        first.read.isSelected = true
        first.read.press = { heard.append("press"); return true }
        first.read.showMenu = { heard.append("menu"); return true }
        first.read.adjust = { heard.append($0 ? "up" : "down"); return true }
        first.read.actions = [("Reply", { heard.append("reply"); return true }), ("Forward", { heard.append("forward"); return true })]
        second.read.isEnabled = false
        second.read.press = { heard.append("wrong"); return true }
        second.read.reveal = { heard.append("reveal"); return true }
        var isEnabled = true
        views[1].hostedAccessibilityList = LoomHostedAccessibilityList(isEnabled: { isEnabled }, rows: { [first, second] }, supplementaryViews: { [extra] })
        XCTAssertEqual(spoken(), ["page", "Ann, hello", "link", "Bob, hi", "button", "footer"])
        let nodes = stage.screen.accessNodes(), row = try XCTUnwrap(nodes.first { $0.label == "Ann, hello" }), far = try XCTUnwrap(nodes.first { $0.label == "Bob, hi" })
        XCTAssertEqual(row.frame, CGRect(x: 0, y: 45, width: 100, height: 10))
        XCTAssertEqual([row.value] + row.names, ["10:15", "Reply", "Forward"])
        XCTAssertEqual(row.selected, true)
        XCTAssertEqual(row.allowed, [.press, .menu, .adjust])
        XCTAssertEqual(far.frame, .zero)
        XCTAssertFalse(far.enabled)
        XCTAssertEqual(far.allowed, .reveal)
        for action in [Access.Action.press, .menu, .increment, .decrement] { try perform(action, on: "Ann, hello") }
        try perform(.named, on: "Ann, hello", value: 1)
        try perform(.named, on: "Ann, hello", value: 2)
        try perform(.press, on: "Bob, hi")
        try perform(.reveal, on: "Bob, hi")
        XCTAssertEqual(heard, ["press", "menu", "up", "down", "forward", "reveal"])
        isEnabled = false
        XCTAssertEqual(spoken(), ["page", "history", "drawn", "button", "footer"])
    }

    func testAHostedViewSpeaksForItselfAndChoosesWhatIsReadInside() throws {
        readSpokenRows()
        let views = try startSpokenViews(["page", "preview", "footer"])
        let inner = LoomView(document: try LoomCompiler.compile("Text(\"inner\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 50, height: 10), trust: .app)
        views[1].addSubview(inner)
        settle()
        var isElement = true, heard: [String] = []
        views[1].hostAccessibilityIsElement = { isElement }
        views[1].setAccessibilityLabel("Ann, hello")
        views[1].setAccessibilityHelp("Message")
        views[1].accessibility.role = "button"
        views[1].accessibility.press = { heard.append("press"); return true }
        views[1].accessibility.showMenu = { heard.append("menu"); return true }
        XCTAssertEqual(spoken(), ["page", "Ann, hello", "preview", "inner", "footer"])
        let node = try XCTUnwrap(stage.screen.accessNodes().first { $0.label == "Ann, hello" })
        XCTAssertEqual(node.role, .button)
        XCTAssertEqual(node.help, "Message")
        XCTAssertEqual(node.frame, CGRect(x: 0, y: 40, width: 100, height: 30))
        try perform(.press, on: "Ann, hello")
        try perform(.menu, on: "Ann, hello")
        XCTAssertEqual(heard, ["press", "menu"])
        views[1].hostAccessibilityChildren = { _ in [] }
        XCTAssertEqual(spoken(), ["page", "Ann, hello", "footer"])
        views[1].hostAccessibilityChildren = { [link = SpokenRow("link")] defaults in [link] + (defaults() ?? []) + [inner] }
        XCTAssertEqual(spoken(), ["page", "Ann, hello", "link", "preview", "inner", "footer"])
        isElement = false
        views[1].hostAccessibilityChildren = { _ in nil }
        XCTAssertEqual(spoken(), ["page", "footer"])
        views[1].hostAccessibilityChildren = nil
        views[1].hideFromAccessibility()
        settle()
        XCTAssertEqual(spoken(), ["page", "footer"])
    }

    func testThePageIsReadAfterItsNavigationBar() throws {
        let page = Page("Night", try LoomCompiler.compile("VStack { Text(\"Hello\") }"), context(.standard))
        try start(page)
        let content = try XCTUnwrap(page.document.superview), bar = try XCTUnwrap(page.navigationBarSurface)
        let drawn = content.subviews.map(ObjectIdentifier.init)
        XCTAssertGreaterThan(try XCTUnwrap(drawn.firstIndex(of: ObjectIdentifier(bar))), try XCTUnwrap(drawn.firstIndex(of: ObjectIdentifier(page.document))))
        let read = spoken()
        XCTAssertLessThan(try XCTUnwrap(read.firstIndex(of: "Night"), "\(read)"), try XCTUnwrap(read.firstIndex(of: "Hello"), "\(read)"))
    }

    func testAHostedRowKeepsItsPlaceForTheScreenReader() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), first = SpokenRow("Ann"), second = SpokenRow("Bob")
        var rows = [first, second]
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { rows })
        func ids() -> [String: UInt64] { Dictionary(uniqueKeysWithValues: stage.screen.accessNodes().map { ($0.label, $0.id) }) }
        let start = ids()
        XCTAssertEqual(Set(start.values).count, 2)
        first.read.label = "Ann, edited"
        rows = [SpokenRow("new"), first, second]
        let moved = ids()
        XCTAssertEqual([moved["Ann, edited"], moved["Bob"]], [start["Ann"], start["Bob"]])
        XCTAssertFalse(start.values.contains(try XCTUnwrap(moved["new"])))
        rows = [SpokenRow("Photo"), SpokenRow("Photo"), SpokenRow("Photo")]
        let made = stage.screen.accessNodes().map(\.id)
        XCTAssertEqual(Set(made).count, 3)
        rows = [rows[1], rows[2], SpokenRow("Photo")]
        let next = stage.screen.accessNodes().map(\.id)
        XCTAssertEqual(Array(next.prefix(2)), Array(made.suffix(2)))
        XCTAssertFalse(made.contains(next[2]))
        var seen = Set(made)
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [SpokenRow("Photo")] })
        for _ in 0..<2000 { XCTAssertTrue(seen.insert(try XCTUnwrap(stage.screen.accessNodes().first?.id)).inserted) }
    }

    func testAnActionOnAHostedRowThatIsGoneDoesNothingAndTheRowIsLetGo() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first)
        var heard: [String] = [], row: SpokenRow? = SpokenRow("Ann"), rows = [row].compactMap { $0 }
        weak var held = row
        row?.read.press = { heard.append("press"); return true }
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { rows })
        try perform(.press, on: "Ann")
        let node = try XCTUnwrap(stage.screen.accessNodes().first)
        rows = []
        stage.screen.perform(node.id, part: node.part, action: Access.Action.press.rawValue, value: 0, text: "")
        XCTAssertEqual(heard, ["press"])
        row = nil
        XCTAssertNotNil(held)
        stage.screen.described = [:]
        withExtendedLifetime(node) {}
        weak var gone: LoomView?
        func addAndRemove() throws {
            let other = LoomView(document: try LoomCompiler.compile("Text(\"other\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 50, height: 10), trust: .app)
            gone = other
            view.addSubview(other)
            let strong = SpokenRow("strong")
            strong.read.press = { [other] in other.isHidden }
            other.hostAccessibilityChildren = { [weak strong] _ in strong.map { [$0] } }
            settle()
            _ = stage.screen.accessNodes()
            other.removeFromSuperview()
            settle()
        }
        try addAndRemove()
        XCTAssertNil(gone)
    }

    func testAnActionRunsOnlyOnTheRowTheReaderWasShown() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first)
        var heard: [String] = []
        func row(_ name: String) -> SpokenRow {
            let row = SpokenRow("Photo")
            (row.read.press, row.read.actions) = ({ heard.append(name); return true }, [("Reply", { heard.append("reply " + name); return true })])
            return row
        }
        let one = row("1"), two = row("2"), three = row("3")
        var rows = [one, two]
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { rows })
        func show() -> [Access.Node] {
            let nodes = stage.screen.accessNodes()
            stage.screen.described = Dictionary(uniqueKeysWithValues: nodes.map { (Screen.Described(id: $0.id, part: $0.part), $0) })
            return nodes
        }
        func act(on node: Access.Node) {
            for action in [Access.Action.press, .named] { stage.screen.perform(node.id, part: node.part, action: action.rawValue, value: 0, text: "") }
        }
        let shown = show()
        rows = [two, three]
        act(on: shown[0])
        XCTAssertEqual(heard, [])
        act(on: shown[1])
        XCTAssertEqual(heard, ["2", "reply 2"])
        heard = []
        let next = show()
        act(on: shown[0])
        XCTAssertEqual(heard, [])
        act(on: next[1])
        XCTAssertEqual(heard, ["3", "reply 3"])
        heard = []
        rows = [row("4")]
        for node in next { act(on: node) }
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row("new")] })
        for node in show() { act(on: node) }
        XCTAssertEqual(heard, [])
    }

    func testAPressOnAViewThatIsGoneNeverRunsANewOne() throws {
        let root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        try show(root)
        let screen = stage.screen
        var heard: [Int] = [], seen: [UInt64] = []
        for index in 0..<40 {
            var view: LoomView? = try document("Rect()")
            view?.hostAccessibilityIsElement = { true }
            view?.accessibility.press = { heard.append(index); return true }
            view?.setAccessibilityLabel("Photo")
            try root.addSubview(XCTUnwrap(view))
            settle()
            let node = try XCTUnwrap(screen.accessNodes().first)
            XCTAssertEqual(screen.accessNodes().map(\.id), [node.id])
            screen.described = [Screen.Described(id: node.id, part: node.part): node]
            for id in seen { screen.perform(id, part: node.part, action: Access.Action.press.rawValue, value: 0, text: "") }
            XCTAssertEqual(heard, [])
            screen.perform(node.id, part: node.part, action: Access.Action.press.rawValue, value: 0, text: "")
            XCTAssertEqual(heard, [index])
            seen.append(node.id)
            heard = []
            screen.described = [:]
            view?.removeFromSuperview()
            view = nil
            settle()
        }
        XCTAssertEqual(Set(seen).count, 40)
    }

    func testANamedActionOnlyRunsWhileTheRowOffersTheSameOnes() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), row = SpokenRow("Ann")
        var heard: [String] = []
        func offer(_ names: [String]) { row.read.actions = names.map { name in (name, { heard.append(name); return true }) } }
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        offer(["Reply", "Delete"])
        let node = try XCTUnwrap(stage.screen.accessNodes().first)
        stage.screen.described = [Screen.Described(id: node.id, part: node.part): node]
        func act() { stage.screen.perform(node.id, part: node.part, action: Access.Action.named.rawValue, value: 0, text: "") }
        act()
        XCTAssertEqual(heard, ["Reply"])
        offer(["Delete"])
        act()
        XCTAssertEqual(heard, ["Reply"])
    }

    func testACoveredRowHasNoPlace() throws {
        readSpokenRows()
        let view = try document("Rect()"), row = SpokenRow("under", frame: CGRect(x: 0, y: 0, width: 50, height: 20))
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        try show(view)
        XCTAssertEqual(stage.screen.accessNodes().map(\.frame.isEmpty), [false])
        view.hostAccessibilityHitTest = { _, _ in nil }
        XCTAssertEqual(stage.screen.accessNodes().map(\.frame.isEmpty), [true])
    }

    func testNothingInsideAnOuterSecureViewIsRead() throws {
        let outer = try document("Text(\"4321\")"), box = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 40))
        outer.addSubview(box)
        box.addSubview(try document("Text(\"inner\")"))
        box.addSubview(layerView(try layerHost("Text(\"layer\")")))
        try show(outer)
        XCTAssertEqual(Set(read()), ["4321", "inner", "layer"])
        outer.accessibility.isSecure = true
        for readsSensitive in [false, true] { XCTAssertEqual(read(sensitive: readsSensitive), []) }
    }

    func testAPressArrivesAfterAFrameThatDescribesNothing() throws {
        readSpokenRows()
        let views = try startSpokenViews(["button", "history"]), row = SpokenRow("Ann")
        var heard: [String] = []
        views[0].onEmit = { name, _ in heard.append(name) }
        row.read.press = { heard.append("press"); return true }
        views[1].hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        let nodes = stage.screen.accessNodes()
        stage.screen.described = Dictionary(uniqueKeysWithValues: nodes.map { (Screen.Described(id: $0.id, part: $0.part), $0) })
        XCTAssertFalse(loom_access_active())
        for time in [0, 1] as [Double] {
            XCTAssertNil(stage.screen.describe(at: time))
            for node in nodes { stage.screen.perform(node.id, part: node.part, action: Access.Action.press.rawValue, value: 0, text: "") }
        }
        XCTAssertEqual(nodes.map(\.label), ["button", "Ann"])
        XCTAssertEqual(heard, ["tap", "press", "tap", "press"])
    }

    func testASensitiveRowOrViewIsOnlyReadToAScreenReaderAndASilentOneNever() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), button = try document("Text(\"button\")")
        view.addSubview(button)
        settle()
        let word = SpokenRow("amber leaf", children: [SpokenRow("inner"), button]), other = SpokenRow("other")
        word.read.value = "river"
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [word, other] })
        for (role, quiet, reading) in [("group", ["amber leaf", "inner", "button", "other"], ["amber leaf", "inner", "button", "other"]), ("sensitive", ["other"], ["amber leaf, river", "inner", "button", "other"]), ("none", ["other"], ["other"])] {
            word.read.role = role
            XCTAssertEqual(read(), quiet)
            XCTAssertEqual(read(sensitive: true), reading)
        }
        view.hostedAccessibilityList = nil
        view.hostAccessibilityIsElement = { true }
        view.setAccessibilityLabel("seed")
        for (role, quiet, reading) in [("group", ["seed", "page", "button"], ["seed", "page", "button"]), ("sensitive", [], ["seed", "page", "button"]), ("none", [], [])] {
            view.accessibility.role = role
            XCTAssertEqual(read(), quiet)
            XCTAssertEqual(read(sensitive: true), reading)
        }
        view.hostAccessibilityIsElement = nil
        view.accessibility.role = "sensitive"
        XCTAssertEqual(read(), [])
        view.hostAccessibilityChildren = { _ in [other] }
        XCTAssertEqual(read(), [])
    }

    func testNothingInsideASecureRowOrViewIsRead() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), button = try document("Text(\"4321\")")
        view.addSubview(button)
        settle()
        let row = SpokenRow("Passcode", children: [SpokenRow("4321", children: [SpokenRow("4321")]), button])
        (row.read.isSecure, row.read.value, row.read.help) = (true, "4321", "Four digits")
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        for readsSensitive in [false, true] { XCTAssertEqual(stage.screen.accessNodes(readsSensitive: readsSensitive).map { [$0.label, $0.value, $0.help] }, [["Passcode", "", "Four digits"]]) }
        view.hostedAccessibilityList = nil
        (view.accessibility.isSecure, view.accessibility.label, view.accessibility.value) = (true, "Passcode", "4321")
        for isElement in [true, false] {
            view.hostAccessibilityIsElement = { isElement }
            for readsSensitive in [false, true] {
                XCTAssertEqual(stage.screen.accessNodes(readsSensitive: readsSensitive).map { [$0.label, $0.value] }, isElement ? [["Passcode", ""]] : [])
            }
        }
        view.hostAccessibilityIsElement = nil
        XCTAssertEqual(read(sensitive: true), [])
        view.usesAppKitAccessibility = true
        settle()
        XCTAssertEqual(read(sensitive: true), [])
    }

    func testRowsInASensitiveSlotAreSilentUntilTheyMoveOut() throws {
        readSpokenRows()
        let row = SpokenRow("amber leaf"), inner = try document("Text(\"drawn\")"), root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 200))
        let other = try document("Text(\"other\")")
        inner.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        for (role, reading) in [("sensitive", ["amber leaf"]), ("none", [])] {
            let outer = try document("VStack { VStack { Media(\"slot\").frame(width: 80, height: 40) }.accessibility(role: \"\(role)\") }", ["slot": inner])
            outer.hostAccessibilityChildren = { $0() }
            for view in root.subviews { view.removeFromSuperview() }
            root.addSubview(outer)
            root.addSubview(other)
            other.hostedAccessibilityList = nil
            try show(root)
            XCTAssertEqual(read(), ["other"])
            XCTAssertEqual(read(sensitive: true), reading + ["other"])
            other.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
            XCTAssertEqual(read(), ["amber leaf"])
        }
    }

    func testAHostThatFiltersWhatItsDocumentSaysIsReadOnce() throws {
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), other = try document("Text(\"beside\")")
        view.addSubview(other)
        settle()
        view.hostAccessibilityChildren = { [weak view] defaults in (defaults() ?? []) + (defaults() ?? []) + (view?.subviews ?? []) }
        XCTAssertEqual(read(), ["page", "beside"])
        view.hostAccessibilityChildren = { [weak view] defaults in (view?.subviews ?? []) + (defaults() ?? []) }
        XCTAssertEqual(read(), ["beside", "page"])
        view.hostAccessibilityChildren = nil
        view.usesAppKitAccessibility = true
        view.hostAccessibilityIsElement = { true }
        view.setAccessibilityLabel("itself")
        settle()
        XCTAssertEqual(read(), ["itself", "beside"])
        view.setAccessibilityValue(NSAttributedString(string: "hello"))
        XCTAssertEqual(stage.screen.accessNodes().first?.value, "hello")
    }

    func testTheRowsOfAHostedListStaySilentInASecretField() throws {
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), row = SpokenRow("Ann, hello")
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        XCTAssertEqual(spoken(), ["Ann, hello"])
        row.read.isSecure = true
        row.read.value = "1234"
        XCTAssertEqual(stage.screen.accessNodes().map { [$0.label, $0.value] }, [["Ann, hello", ""]])
        XCTAssertEqual(stage.screen.accessNodes().first?.role, .secret)
        view.setAccessibilitySubrole(.secureTextField)
        settle()
        XCTAssertEqual(spoken(), [])
        let inner = LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 50, height: 10), trust: .app)
        view.addSubview(inner)
        for part in [view, inner] {
            part.hostAccessibilityIsElement = { true }
            part.setAccessibilityLabel(part === view ? "Password" : "label 1234")
            part.setAccessibilityValue("value 1234")
            part.setAccessibilityHelp("Your password")
        }
        view.hostedAccessibilityList = nil
        settle()
        XCTAssertEqual(stage.screen.accessNodes().map { [$0.label, $0.value, $0.help] }.filter { $0 != ["", "", ""] }, [["Password", "", "Your password"], ["page", "", ""]])
    }

    func testReadingAHundredRowsIsShort() throws {
        guard ProcessInfo.processInfo.environment["LOOM_BENCH"] != nil else { throw XCTSkip("only with LOOM_BENCH") }
        readSpokenRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first)
        for count in [50, 100, 200, 400] {
            let root = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 4000))
            for index in 0..<count {
                let row = try document("Text(\"\(index)\")", height: 10)
                row.frame.origin.y = CGFloat(index * 10)
                (row.hostAccessibilityIsElement, row.hostAccessibilityChildren) = ({ true }, { _ in [] })
                root.addSubview(row)
            }
            size = CGSize(width: 200, height: 4000)
            try show(root)
            let start = LoomHostMotion.now()
            for _ in 0..<20 { _ = stage.screen.accessNodes() }
            print("BENCH", count, "views", (LoomHostMotion.now() - start) * 50, "ms a tree")
        }
        try show(view)
        for count in [0, 100, 300] {
            let rows = (0..<count).map { SpokenRow("Ann, message \($0)") }
            view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { rows })
            let start = LoomHostMotion.now()
            for _ in 0..<100 { _ = stage.screen.accessNodes() }
            print("BENCH", count, "rows", (LoomHostMotion.now() - start) * 10, "ms a tree")
        }
    }

    #if LOOM_PLATFORM_SERVICES
    private final class PlatformRow: PlatformAccessibilityNode {
        var heard: [PlatformAccessibilityCommand] = []
        var role: PlatformAccessibilityRole { .group }
        var label: String? { "Ann, hello" }
        var value: Any? { "10:15" }
        var parent: Any? { nil }
        var screenFrame: CGRect { CGRect(x: 0, y: 5, width: 100, height: 20) }
        var commands: [PlatformAccessibilityCommand] { [.press, .showMenu, .reveal] }
        func perform(_ command: PlatformAccessibilityCommand) -> Bool { heard.append(command); return true }
    }

    private func readPlatformRows() {
        hold(LoomView.readHostAccessibility, LoomView.readHostAccessibility) { LoomView.readHostAccessibility = $0 }
        Desktop.readPlatformRows()
    }

    func testAMessagePreviewIsReadOnce() throws {
        readPlatformRows()
        let nested = try document("Text(\"photo\")")
        let view = try document("VStack { Text(\"hello\"); Text(\"10:15\"); Button { Text(\"Open\") }.onTap { emit(\"open\") }; Text(spans: [[\"text\": \"see \"], [\"text\": \"site\", \"link\": \"https://example.com\"], [\"text\": \" and \"], [\"text\": \"more\", \"link\": \"https://example.org\"]]) }", height: 160)
        view.addSubview(nested)
        try show(view)
        XCTAssertEqual(read(), ["hello", "10:15", "Open", "see site and more", "site", "more", "photo"])
        let spoken = "Ann, hello, photo, see site and more"
        view.hostAccessibilityIsElement = { true }
        view.setAccessibilityLabel(spoken)
        view.hostAccessibilityChildren = { defaults in
            let accessibility = Platform.current.accessibility
            return defaults()?.filter { child in
                guard accessibility.role(of: child) == .staticText, let text = accessibility.spokenText(of: child), !text.isEmpty, spoken.contains(text) else { return true }
                return accessibility.children(of: child).contains { accessibility.role(of: $0) == .link }
            }
        }
        XCTAssertEqual(read(), [spoken, "10:15", "Open", "see site and more", "site", "more"])
    }

    func testARowOfThePlatformServicesIsReadAsItIs() throws {
        readPlatformRows()
        let view = try XCTUnwrap(startSpokenViews(["page"]).first), row = PlatformRow()
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [row] })
        let node = try XCTUnwrap(stage.screen.accessNodes().first { $0.label == "Ann, hello" })
        XCTAssertEqual(node.value, "10:15")
        XCTAssertEqual(node.frame, CGRect(x: 0, y: 5, width: 100, height: 20))
        XCTAssertEqual(node.allowed, [.press, .menu, .reveal])
        for action in [Access.Action.press, .menu, .reveal, .increment] { try perform(action, on: "Ann, hello") }
        XCTAssertEqual(row.heard, [.press, .showMenu, .reveal])
    }
    #endif

    func testALayerDrawsItsPictureInsideItsClip() throws {
        let parent = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), child = SimpleLayer(frame: CGRect(x: 30, y: 10, width: 20, height: 20))
        parent.masksToBounds = true
        parent.addSublayer(child)
        child.contents = LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 128, count: 16))
        child.opacity = 0.5
        let view = LoomLayerView(parent)
        view.frame = CGRect(x: 100, y: 200, width: 40, height: 40)
        try show(view)
        let drawn = shown("picture")
        XCTAssertEqual(drawn.count, 1)
        XCTAssertEqual(drawn.first?["x"], .double(130))
        XCTAssertEqual(drawn.first?["y"], .double(210))
        XCTAssertEqual(drawn.first?["clipWidth"], .double(10))
        XCTAssertEqual(drawn.first?["pictureWidth"], .double(20))
        XCTAssertEqual(drawn.first?["opacity"], .double(0.5))
        child.isHidden = true
        draw()
        XCTAssertTrue(shown("picture").isEmpty)
    }

    func testAPictureMaskIsDrawnInTheFillOfItsLayer() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), mask = SimpleLayer(frame: CGRect(x: 10, y: 10, width: 20, height: 20))
        layer.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        layer.mask = mask
        mask.contents = LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 255, count: 16))
        try show(LoomLayerView(layer))
        let drawn = try XCTUnwrap(shown("picture").first)
        XCTAssertEqual(drawn["fill"], .string(""))
        XCTAssertNotEqual(drawn["tint"], .null)
        XCTAssertEqual(drawn["pictureX"], .double(10))
        XCTAssertEqual(drawn["pictureWidth"], .double(20))
    }

    func testADocumentWithARaisedContentLayerIsDrawnOverItsSubviews() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app), layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        layer.contents = LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 128, count: 16))
        view.addSubview(LoomLayerView(layer))
        try show(view)
        func order() -> [Bool] { shown("id").filter { $0["hosts"] == .bool(true) || $0["picture"] != .string("") }.map { $0["hosts"] == .bool(true) } }
        XCTAssertEqual(order(), [true, false])
        view.contentLayer.zPosition = 1
        draw()
        XCTAssertEqual(order(), [false, true])
    }

    func testAPartRaisedOverAHostedViewTakesThePressBeforeIt() throws {
        let source = "ZStack(alignment: .topLeading) { Media(\"slot\").frame(width: 80, height: 80); Rect().frame(width: 10, height: 80).offset(x: 40).dragThreshold(0).onDrag { emit(\"drag\", dx) }.aboveNatives() }.fillWidth().fillHeight()"
        let content = LoomView(document: try LoomCompiler.compile("Rect().fill(\"#0000ff\").fillWidth().fillHeight().onTap { emit(\"content\") }"), context: context(.standard), trust: .app)
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        var heard: [String] = []
        content.onEmit = { name, _ in heard.append(name) }
        view.onEmit = { name, _ in heard.append(name) }
        view.media = { _, _ in LoomViewSlot(content) }
        try show(view)
        settle()
        for x in [Float(20), 45, 60] {
            mouse(0, x, 40, 0, 0, 0)
            mouse(1, x, 40, 0, 1, 0)
            mouse(0, x + 1, 40, 1, 0, 0)
            mouse(2, x + 1, 40, 0, 1, 0)
        }
        XCTAssertEqual(heard.filter { $0 == "content" }.count, 2)
        XCTAssertTrue(heard.contains("drag"))
        XCTAssertEqual([heard.first, heard.last], ["content", "content"])
    }

    private func showDrops(_ source: String, over hosted: String, _ inner: String = "Rect()") throws -> (view: LoomView, hear: (() -> Void) -> [String], drag: (CGFloat, CGFloat) -> [String], drop: (CGFloat, CGFloat) -> [String], leave: () -> [String]) {
        var heard: [String] = []
        func load(_ name: String, _ source: String, _ media: LoomView?) throws -> LoomView {
            let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
            view.onEmit = { heard.append(([name, $0] + $1.map(\.text)).joined(separator: " ")) }
            view.media = { _, _ in media.map { LoomViewSlot($0) } }
            return view
        }
        let view = try load("page", source, try load("hosted", hosted, try load("inner", inner, nil)))
        try show(view)
        settle()
        let screen = stage.screen
        func hear(_ body: () -> Void) -> [String] {
            heard = []
            body()
            settle()
            return heard
        }
        func at(_ x: CGFloat, _ y: CGFloat, _ body: (CGPoint) -> Void) -> [String] {
            hear {
                if screen.files.isEmpty { screen.files = ["/tmp/a", "/tmp/b"] }
                body(CGPoint(x: x, y: y))
            }
        }
        return (view, hear, { at($0, $1) { screen.dragFiles(to: $0) } }, { at($0, $1) { screen.dropFiles(at: $0) } }, { hear { screen.dragFiles(to: nil) } })
    }

    private static let dropTarget = ".fillWidth().fillHeight().onDropHover { emit(\"over\", hovering) }.onDrop { emit(\"drop\", files) }"

    func testARaisedDropTargetTakesFilesBeforeAHostedView() throws {
        let page = """
        state cards = false
        ZStack {
            Media("list").fillWidth().fillHeight()
            ZStack { if cards { Rect().frame(width: 40, height: 20).onDropHover { emit("card", hovering) }.onDrop { emit("drop", files) } } }
                .fillWidth().fillHeight().hitThrough().aboveNatives().onDropHover { emit("zone", hovering, count(files)); cards = hovering }
        }.fillWidth().fillHeight()
        """
        for hosted in ["Rect().fillWidth().fillHeight().onTap { emit(\"tap\") }", "Rect()" + Self.dropTarget, "Media(\"inner\").fillWidth().fillHeight()"] {
            let drops = try showDrops(page, over: hosted, "Rect().aboveNatives()" + Self.dropTarget)
            XCTAssertEqual(drops.drag(10, 10), ["page zone true 2"])
            XCTAssertEqual(drops.drag(40, 40), ["page card true"])
            XCTAssertEqual(drops.drag(10, 10), ["page card false"])
            XCTAssertEqual(drops.leave(), ["page zone false 2"])
            XCTAssertEqual(drops.drag(40, 40), ["page zone true 2", "page card true"])
            XCTAssertEqual(drops.drop(40, 40), ["page drop [/tmp/a, /tmp/b]", "page card false", "page zone false 2"])
            XCTAssertEqual(drops.leave(), [])
            if hosted.contains("onTap") {
                for kind: UInt32 in 1...2 { mouse(kind, 40, 40, 0, 1, 0) }
                XCTAssertEqual(drops.leave(), [])
            }
        }
    }

    func testARaisedDropTargetCoversOnlyItsFrameAndOnlyWhileItTakesFiles() throws {
        let page = """
        state shown = true
        state off = false
        state kinds = "files"
        ZStack(alignment: .topLeading) {
            Media("field").fillWidth().fillHeight()
            if shown { Rect().frame(width: 80, height: 40).aboveNatives().dropKinds(kinds).disabled(off).onDropHover { emit("over", hovering) }.onDrop { emit("drop", files) } }
        }.fillWidth().fillHeight()
        """
        for hosted in ["Rect()" + Self.dropTarget, "Media(\"inner\").fillWidth().fillHeight()"] {
            let drops = try showDrops(page, over: hosted, "Rect()" + Self.dropTarget), field = hosted.hasPrefix("Media") ? "inner" : "hosted"
            XCTAssertEqual(drops.drag(40, 20), ["page over true"])
            XCTAssertEqual(drops.drag(40, 60), ["page over false", "\(field) over true"])
            XCTAssertEqual(drops.drag(40, 20), ["\(field) over false", "page over true"])
            XCTAssertEqual(drops.drop(40, 60), ["page over false", "\(field) over true", "\(field) drop [/tmp/a, /tmp/b]", "\(field) over false"])
            for (slot, value) in [("off", Value.bool(true)), ("kinds", .string("image,text")), ("shown", .bool(false))] {
                XCTAssertEqual(drops.drag(40, 20), ["page over true"], slot)
                let before = drops.view.runtime.value(of: slot)!
                drops.view.runtime.set(slot, value)
                settle()
                XCTAssertEqual(drops.drag(40, 20).filter { $0.hasPrefix(field) }, ["\(field) over true"], slot)
                XCTAssertEqual(drops.drop(40, 20), ["\(field) drop [/tmp/a, /tmp/b]", "\(field) over false"], slot)
                drops.view.runtime.set(slot, before)
                settle()
            }
        }
    }

    func testOnlyRaisedDropTargetsThatAreShownShieldAHostedView() throws {
        func page(_ parts: String) -> String { "ZStack(alignment: .topLeading) { Media(\"field\").fillWidth().fillHeight(); \(parts) }.fillWidth().fillHeight()" }
        func target(_ width: Int, _ height: Int, _ rest: String = "") -> String { "Rect().frame(width: \(width), height: \(height)).onDropHover { emit(\"over\", hovering) }.aboveNatives()\(rest)" }
        func takes(_ parts: String, _ x: CGFloat, _ y: CGFloat, _ prepare: (LoomView) -> Void = { _ in }) throws -> [String] {
            let drops = try showDrops(page(parts), over: "Rect()" + Self.dropTarget)
            prepare(drops.view)
            defer { _ = drops.leave() }
            return drops.drag(x, y)
        }
        XCTAssertEqual(try takes("ZStack { \(target(40, 40)) }.aboveNatives()", 20, 20), ["page over true"])
        XCTAssertEqual(try takes("ViewThatFits { ZStack(alignment: .topLeading) { \(target(40, 40)) }.frame(width: 120, height: 40); Rect().frame(width: 20, height: 20) }", 5, 5), ["hosted over true"])
        XCTAssertEqual(try takes("ViewThatFits { \(target(60, 40)); Rect().frame(width: 20, height: 20) }", 40, 20), ["page over true"])
        XCTAssertEqual(try takes(target(40, 40, ".hidden()"), 20, 20), ["hosted over true"])
        XCTAssertEqual(try takes("ZStack { \(target(40, 40)) }.hidden()", 20, 20), ["hosted over true"])
        let corners = target(10, 10) + "; " + target(10, 10, ".margin(leading: 50, top: 50)")
        XCTAssertEqual(try takes(corners, 55, 55), ["page over true"])
        XCTAssertEqual(try takes(corners, 30, 30), [])
        XCTAssertEqual(try takes(corners, 70, 70), ["hosted over true"])
        XCTAssertEqual(try takes(target(40, 10, ".rotation(90)"), 20, 20), ["page over true"])
        XCTAssertEqual(try takes(target(40, 10, ".rotation(90)"), 5, 5), ["hosted over true"])
        for list in ["ScrollView { List { \(target(80, 40)) } }", "ScrollView { \(target(80, 40)) }"] {
            XCTAssertEqual(try takes(list + ".fillWidth().fillHeight()", 20, 20), ["hosted over true"])
            XCTAssertEqual(try takes(list + ".fillWidth().fillHeight()", 20, 20) { ($0.aboveNativesInScrolls, $0.liftsContentOverMedia, $0.mediaFollowsScroll) = (true, true, true) }, ["page over true"])
        }
    }

    func testARaisedDropTargetTakesFilesBeforeAFieldUnderIt() throws {
        let field = "SearchField(\"Find\").fillWidth().onDrop { emit(\"field\") }", raised = "Rect()" + Self.dropTarget + ".aboveNatives()"
        for under in [field, "Media(\"list\").fillWidth().fillHeight()"] {
            let drops = try showDrops("ZStack { \(under); \(raised) }.fillWidth().fillHeight()", over: "ZStack { \(field) }.fillWidth().fillHeight()")
            XCTAssertEqual(drops.drop(40, 40), ["page over true", "page drop [/tmp/a, /tmp/b]", "page over false"])
        }
        let bare = try showDrops("ZStack { Media(\"list\").fillWidth().fillHeight() }.fillWidth().fillHeight()", over: "ZStack { \(field) }.fillWidth().fillHeight()")
        XCTAssertEqual(bare.drop(40, 40), ["hosted field"])
    }

    func testADropTargetThatIsNotRaisedGetsWhatTheHostedViewDoesNotTake() throws {
        let page = "ZStack { Media(\"canvas\").fillWidth().fillHeight() }" + Self.dropTarget
        let plain = try showDrops(page, over: "Rect().fillWidth().fillHeight().onTap { emit(\"tap\") }")
        XCTAssertEqual(plain.drop(40, 40), ["page over true", "page drop [/tmp/a, /tmp/b]", "page over false"])
        let taking = try showDrops(page, over: "Rect()" + Self.dropTarget)
        XCTAssertEqual(taking.drop(40, 40), ["hosted over true", "hosted drop [/tmp/a, /tmp/b]", "hosted over false"])
        let refusing = try showDrops(page, over: "ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).onDrop { emit(\"drop\") } }.fillWidth().fillHeight()")
        XCTAssertEqual(refusing.drop(60, 60), [])
        stage.screen.files = ["/tmp/a"]
        XCTAssertFalse(stage.screen.dropFiles(at: CGPoint(x: 60, y: 60)))
        XCTAssertTrue(stage.screen.files.isEmpty)
    }

    func testAViewThatDeclinesThePointerStillTakesFilesAsOnTheMac() throws {
        var heard: [String] = []
        let holder = LoomHostView(frame: CGRect(origin: .zero, size: size))
        for name in ["below", "cover"] {
            let view = LoomView(document: try LoomCompiler.compile("Rect()" + Self.dropTarget), context: context(.standard), frame: holder.bounds, trust: .app)
            view.onEmit = { event, _ in heard.append("\(name) \(event)") }
            if name == "cover" { view.hostHitTest = { _, _ in nil } }
            holder.addSubview(view)
        }
        try show(holder)
        let screen = stage.screen
        screen.files = ["/tmp/a"]
        XCTAssertTrue(screen.dropFiles(at: CGPoint(x: 40, y: 40)))
        settle()
        XCTAssertEqual(heard, ["cover over", "cover drop", "cover over"])
    }

    func testAPictureAndATextFromAnotherProgramReachThePlacesThatTakeThem() throws {
        var written: [DraggedContent?] = []
        hold(Screen.dragBoard, ("drag", { files, content in
            XCTAssertEqual(files, [])
            written.append(content)
        })) { Screen.dragBoard = $0 }
        func place(_ name: String) -> String {
            "Rect().frame(width: 80, height: 20).dropKinds(\"\(name)\").onDropHover { emit(\"\(name)\", hovering, kinds, text) }.onDrop { emit(\"\(name) drop\", kinds, files, text, pasteboard) }"
        }
        let page = "VStack(spacing: 0) { \(place("files")); \(place("image")); \(place("text")); Media(\"hosted\").frame(width: 80, height: 20) }"
        let hear = try showDrops(page, over: "Rect().fillWidth().fillHeight().dropKinds(\"text\").onDrop { emit(\"drop\", kinds, text) }").hear, screen = stage.screen
        func drag(_ content: DraggedContent, _ y: CGFloat) -> [String] {
            hear {
                screen.carry(content)
                screen.dragFiles(to: CGPoint(x: 40, y: y))
            }
        }
        func drop(_ content: DraggedContent, _ y: CGFloat, taken: Bool) -> [String] {
            hear {
                screen.carry(content)
                XCTAssertEqual(screen.dropFiles(at: CGPoint(x: 40, y: y)), taken)
            }
        }
        let offered = DraggedContent(text: "", picture: .unread)
        let read = DraggedContent(text: "a cat", picture: .init(mimeType: "image/png", data: Data([1, 2])))
        XCTAssertEqual(drag(offered, 10), [])
        XCTAssertEqual(drag(offered, 30), ["page image true [image, text] "])
        XCTAssertEqual(drag(offered, 50), ["page image false [image, text] ", "page text true [image, text] "])
        XCTAssertEqual(hear { screen.dragFiles(to: nil) }, ["page text false [image, text] "])
        XCTAssertFalse(screen.drops.isTaken)
        XCTAssertEqual(written.last, .some(nil))

        for (y, name) in [(CGFloat(30), "image"), (50, "text")] {
            XCTAssertEqual(drag(offered, y), ["page \(name) true [image, text] "])
            XCTAssertEqual(drop(read, y, taken: true), ["page \(name) drop [image, text] [] a cat drag", "page \(name) false [image, text] a cat"])
            XCTAssertEqual(written.suffix(2), [read, nil])
        }
        XCTAssertEqual(drop(read, 70, taken: true), ["hosted drop [image, text] a cat"])
        XCTAssertEqual(drop(read, 10, taken: false), [])
        XCTAssertEqual(drag(offered, 30), ["page image true [image, text] "])
        XCTAssertEqual(drop(DraggedContent(text: "a cat"), 30, taken: false), ["page image false [text] a cat"])
        XCTAssertEqual(hear { screen.dragFiles(to: CGPoint(x: 40, y: 30)) }, [])
        XCTAssertEqual(screen.files, [])
    }

    func testARaisedDropShieldAndAnImageDropBeatExternalTextInAnEditor() throws {
        var heard: [String] = []
        let box = CGRect(x: 0, y: 0, width: 80, height: 80), (editorView, editor) = try hostedEditor(box, text: "hello")
        func drop(_ source: String, _ content: DraggedContent) throws {
            heard = []
            let view = try hosted(source, box)
            view.media = { _, _ in LoomViewSlot(editorView) }
            view.onEmit = { heard.append(([$0] + $1.map(\.text)).joined(separator: " ")) }
            try show(view)
            stage.screen.carry(content)
            XCTAssertTrue(stage.screen.dropFiles(at: CGPoint(x: 40, y: 40)))
            settle()
            XCTAssertEqual(editor.string, "hello")
        }
        try drop("""
        ZStack {
            Media("editor").fillWidth().fillHeight()
            Rect().fillWidth().fillHeight().aboveNatives().dropKinds("text,image").onDrop { emit("shield", kinds, text) }
        }.fillWidth().fillHeight()
        """, DraggedContent(text: "note"))
        XCTAssertEqual(heard, ["shield [text] note"])
        XCTAssertNil(editor.dropCaretIndex)
        try drop("""
        ZStack {
            Media("editor").fillWidth().fillHeight()
        }.fillWidth().fillHeight().dropKinds("files,image").onDrop { emit("chat", kinds) }
        """, DraggedContent(text: "https://example.com", picture: .init(mimeType: "image/png", data: Data([1, 2]))))
        XCTAssertEqual(heard, ["chat [image, text]"])
    }

    func testAPictureHasTheBoardTypeOfItsFormat() {
        func type(_ name: String) -> String? { DraggedContent.Picture(mimeType: name, data: Data([1]))?.type }
        XCTAssertEqual(["image/png", "image/jpeg", "image/svg+xml", ""].map(type), ["public.png", "public.jpeg", nil, nil])
    }

    func testADropHandsOverTheBoardThatHoldsItsFilesUntilTheDragIsOver() throws {
        var written: [[String]] = []
        hold(Screen.dragBoard, ("drag", { files, _ in written.append(files) })) { Screen.dragBoard = $0 }
        let page = "ZStack { Media(\"list\").fillWidth().fillHeight(); ZStack {}.fillWidth().fillHeight().aboveNatives().onDrop { emit(\"drop\", pasteboard) } }.fillWidth().fillHeight()"
        let drops = try showDrops(page, over: "Rect()" + Self.dropTarget)
        _ = drops.drag(10, 10)
        _ = drops.drag(20, 10)
        XCTAssertEqual(written, [["/tmp/a", "/tmp/b"]])
        _ = drops.leave()
        XCTAssertEqual(written, [["/tmp/a", "/tmp/b"], []])
        XCTAssertEqual(drops.drop(10, 10), ["page drop drag"])
        XCTAssertEqual(written, [["/tmp/a", "/tmp/b"], [], ["/tmp/a", "/tmp/b"], []])
        _ = drops.drag(10, 10)
        let other = try Screen(document: LoomCompiler.compile("Rect()"), title: "", size: size, state: [:])
        other.files = ["/tmp/c"]
        other.dragFiles(to: CGPoint(x: 10, y: 10))
        _ = drops.leave()
        XCTAssertEqual(written.last, ["/tmp/c"])
        let window = HostWindow(id: 77)
        window.screen = other
        window.ended()
        XCTAssertEqual(written.last, [])
    }

    #if LOOM_PLATFORM_SERVICES
    func testTheDragBoardOfThePlatformHoldsTheFiles() {
        let board = Desktop.dragBoard(named: "drop.test"), files = ["/tmp/a b", "/tmp/c\nd.png"]
        #if os(macOS)
        Platform.current.pasteboard(named: board.name).writeFileURLs(files.map { URL(fileURLWithPath: $0) })
        board.write([], nil)
        XCTAssertEqual(Platform.current.pasteboard(named: board.name).filePaths, files)
        #else
        board.write(files, nil)
        XCTAssertEqual(Platform.current.pasteboard(named: board.name).filePaths, files)
        XCTAssertEqual(Platform.current.pasteboard(named: board.name).string(forType: .fileURL), "file:///tmp/a%20b")
        board.write([], nil)
        XCTAssertNil(Platform.current.pasteboard(named: board.name).filePaths)
        let dragged = Platform.current.pasteboard(named: board.name), bytes = Data([1, 2])
        board.write([], DraggedContent(text: "", picture: .unread))
        XCTAssertEqual(dragged.types, [.png, .string])
        XCTAssertNil(dragged.data(forType: .png))
        board.write([], DraggedContent(text: "a cat", picture: .init(mimeType: "image/png", data: bytes)))
        XCTAssertEqual(dragged.data(forType: .png), bytes)
        XCTAssertEqual(dragged.string(forType: .string), "a cat")
        XCTAssertNil(dragged.filePaths)
        board.write([], nil)
        XCTAssertNil(dragged.data(forType: .png))
        XCTAssertNil(dragged.string(forType: .string))
        #endif
    }
    #endif

    private func sampledColors(at points: [(Int, Int)], settled: Bool = false) throws -> [[UInt8]] {
        let shot = try XCTUnwrap(TestPNG.decode(paintedData(size) { _ in settled ? self.settle() : self.draw() }))
        return points.map { x, y in
            let i = (y * shot.width + x) * 4
            return [shot.rgba[i + 2], shot.rgba[i + 1], shot.rgba[i], shot.rgba[i + 3]]
        }
    }

    func testRaisedPartsAreDrawnOverAHostedViewThatHasTheCornersOfItsPlace() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let source = """
        state title = true
        state corner = 20
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                if title { ZStack(alignment: .topLeading) { Rect().fill("#ff0000").frame(width: 80, height: 20).aboveNatives().zIndex(1) }.id("title") }
                Media("slot").id("slot").frame(width: 80, height: 80)
                Rect().fill("#00ff00").frame(width: 80, height: 10).margin(top: 70)
            }.frame(width: 80, height: 80).cornerRadius(corner, curve: "continuous").clip()
        }.fillWidth().fillHeight()
        """
        let content = LoomView(document: try LoomCompiler.compile("Rect().fill(\"#0000ff\").fillWidth().fillHeight()"), context: context(.standard), trust: .app)
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        view.media = { _, _ in LoomViewSlot(content) }
        try show(view)
        XCTAssertEqual([content.cornerRadius, content.masksToBounds ? 1 : 0], [20, 1])
        let points = [(1, 1), (40, 10), (40, 40), (40, 75), (1, 78)]
        let paper: [UInt8] = [255, 255, 255, 255], red: [UInt8] = [0, 0, 255, 255], blue: [UInt8] = [255, 0, 0, 255]
        for _ in 0 ..< 2 { XCTAssertEqual(try sampledColors(at: points, settled: true), [paper, red, blue, blue, paper]) }
        view.runtime.set("title", .bool(false))
        settle()
        XCTAssertEqual(try sampledColors(at: points, settled: true), [paper, blue, blue, blue, paper])
        view.runtime.set("corner", .double(0))
        settle()
        XCTAssertEqual(content.cornerRadius, 0)
        XCTAssertEqual(try sampledColors(at: points, settled: true), [blue, blue, blue, blue, blue])
    }

    func testADocumentIsDrawnOverAViewSunkUnderItAndItsLoweredPartsStayBelow() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack { Rect().fill("#ffff00").frame(width: 80, height: 80) }.belowNatives()
            ZStack(alignment: .topLeading) {
                Rect().fill("#ff0000").frame(width: 80, height: 20).onTap { emit("header") }
                Media("sunk").frame(width: 60, height: 80)
                Media("field").frame(width: 80, height: 20).margin(top: 60)
                Rect().fill("#00ffff").frame(width: 20, height: 10).margin(top: 70).aboveNatives()
            }.frame(width: 80, height: 80).clip()
        }.fillWidth().fillHeight()
        """
        func page(_ ink: String, _ name: String) throws -> LoomView {
            LoomView(document: try LoomCompiler.compile("Rect().fill(\"\(ink)\").fillWidth().fillHeight().onTap { emit(\"\(name)\") }"), context: context(.standard), trust: .app)
        }
        let sunk = try page("#0000ff", "history"), field = try page("#00ff00", "field")
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        var heard: [String] = []
        for each in [sunk, field, view] { each.onEmit = { name, _ in heard.append(name) } }
        view.media = { slot, _ in LoomViewSlot(slot.style.image == "sunk" ? sunk : field) }
        try show(view)
        let points = [(10, 10), (10, 40), (70, 40), (70, 65), (10, 75)]
        let red: [UInt8] = [0, 0, 255, 255], blue: [UInt8] = [255, 0, 0, 255], yellow: [UInt8] = [0, 255, 255, 255], green: [UInt8] = [0, 255, 0, 255], cyan: [UInt8] = [255, 255, 0, 255]
        XCTAssertEqual(try sampledColors(at: points, settled: true), [blue, blue, yellow, green, cyan])
        sunk.layer?.zPosition = -1
        for _ in 0 ..< 2 { XCTAssertEqual(try sampledColors(at: points, settled: true), [red, blue, yellow, green, cyan]) }
        for y in [Float(10), 40, 65] { press(40, y) }
        XCTAssertEqual(heard, ["header", "history", "field"])
    }

    private enum Hosting: CaseIterable { case view, layer, document }

    private func isBlue<Part: BinaryInteger>(_ color: some Collection<Part>) -> Bool {
        let parts = Array(color)
        return parts[0] > 220 && parts[1] < 80 && parts[2] < 60 && parts.dropFirst(3).allSatisfy { $0 == 255 }
    }

    private func checkBlue(_ source: String, _ expected: [Bool], at points: [(Int, Int)], hosts: [Hosting] = Hosting.allCases,
                            of page: String = "Rect().fill(\"#0000ff\").fillWidth().fillHeight()", overflows: Bool = false, scroll: CGFloat? = nil) throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        for hosting in hosts {
            let view = try hosted("ZStack(alignment: .topLeading) {\n\(source)\n}.fillWidth().fillHeight()", CGRect(x: 0, y: 0, width: 200, height: 200))
            let content = LoomView(document: try LoomCompiler.compile(page), context: context(.standard), trust: .app)
            switch hosting {
            case .view: view.media = { _, _ in LoomViewSlot(content) }
            case .layer:
                let wash = LoomHostedArtwork()
                wash.layer.backgroundColor = LoomColor(red: 0, green: 0, blue: 1, alpha: 1)
                view.hostedLayers = { $0.kind == .media ? wash : nil }
            case .document:
                let host = LoomLayerHost(document: content.runtime.document, trust: .app)
                if overflows { (host.view.masksToBounds, host.view.backgroundColor) = (false, LoomColor(red: 0, green: 0, blue: 1, alpha: 1)) }
                view.hostedLayers = { e in
                    host.size = e.frame.size
                    return e.kind == .media ? LoomHostedArtwork(host.layer, playsMedia: false) : nil
                }
            }
            try show(view)
            if let scroll { _ = view.scroll(id: "list", toOffset: scroll, animated: false) }
            XCTAssertEqual(try sampledColors(at: points, settled: true).map { isBlue($0) }, expected, "\(hosting) \(source)")
            window.root.subviews.forEach { $0.removeFromSuperview() }
        }
    }

    func testAHostedDocumentThatDoesNotClipKeepsItsColorInItsFrame() throws {
        let slot = "Media(\"slot\").frame(width: 80, height: 80).margin(leading: 20, top: 20)", part = "ZStack(alignment: .topLeading) { Rect().fill(\"#0000ff\").frame(width: 20, height: 20).margin(leading: 90) }.fillWidth().fillHeight()"
        try checkBlue(slot, [false, true, true, true, false], at: [(10, 10), (30, 30), (90, 90), (120, 30), (120, 90)], hosts: [.document], of: part, overflows: true)
    }

    func testAHostedLayerLiesWhereThePageNamesIt() throws {
        let source = """
        Rect().fill("#00ff00").frame(width: 60, height: 60)
        Media("slot").frame(width: 80, height: 80).margin(leading: 20, top: 20)
        Rect().fill("#00ff00").frame(width: 20, height: 20).margin(leading: 50, top: 50)
        """
        try checkBlue(source, [false, true, false, true, false], at: [(10, 10), (30, 30), (60, 60), (90, 90), (110, 110)], hosts: [.layer, .document])
    }

    func testARoundedCardCutsTheCornersOfAHostedViewThatCoversOnlyItsTop() throws {
        let source = ##"VStack(spacing: 0, alignment: .leading) { Media("slot").id("slot").frame(width: 80, height: 50); Rect().fill("#00ff00").frame(width: 80, height: 30) }.frame(width: 80, height: 80).cornerRadius(20).clip()"##
        try checkBlue(source, [false, false, true, true, true, true, false], at: [(1, 1), (78, 1), (40, 1), (1, 25), (1, 48), (78, 48), (40, 55)])
    }

    func testEachCornerOfACardCutsAHostedViewByItsOwnRadius() throws {
        let source = ##"ZStack { Media("slot").id("slot").frame(width: 80, height: 80) }.frame(width: 80, height: 80).cornerRadius(topLeading: 30, topTrailing: 0, bottomLeading: 0, bottomTrailing: 12).clip()"##
        try checkBlue(source, [false, true, true, true, false, true], at: [(5, 5), (12, 12), (78, 1), (1, 78), (78, 78), (74, 74)])
    }

    func testAHostedViewIsCutByTwoRoundedCardsAtOnce() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Media("slot").id("slot").frame(width: 100, height: 100) }.frame(width: 100, height: 60).cornerRadius(topLeading: 0, topTrailing: 0, bottomLeading: 20, bottomTrailing: 20).clip()
        }.frame(width: 80, height: 80).cornerRadius(20).clip()
        """
        try checkBlue(source, [false, false, false, true, true, false], at: [(1, 1), (78, 1), (1, 58), (78, 58), (40, 30), (40, 70)])
    }

    func testARoundedListCutsAHostedViewAsItScrollsUnderTheEdge() throws {
        let source = """
        ScrollView(axis: .vertical) {
            VStack(spacing: 0, alignment: .leading) { Rect().fill("#00ff00").frame(width: 80, height: 30); Media("slot").id("slot").frame(width: 80, height: 50); Rect().fill("#00ff00").frame(width: 80, height: 100) }
        }.id("list").frame(width: 80, height: 80).cornerRadius(20).clip()
        """
        let points = [(1, 1), (1, 31), (1, 78), (40, 78), (40, 1), (40, 45)]
        try checkBlue(source, [false, true, false, true, false, true], at: points)
        try checkBlue(source, [false, true, false, false, true, false], at: points, scroll: 40)
    }

    func testAHostedViewKeepsItsOwnCornersWhilePartOfItIsScrolledAway() throws {
        let source = """
        ScrollView(axis: .vertical) {
            VStack(spacing: 0, alignment: .leading) { Media("slot").id("slot").frame(width: 80, height: 60).cornerRadius(20).clip(); Rect().fill("#00ff00").frame(width: 80, height: 100) }
        }.id("list").frame(width: 80, height: 80)
        """
        try checkBlue(source, [false, true, false, false], at: [(1, 1), (1, 30), (1, 58), (78, 58)])
        try checkBlue(source, [true, true, false, false, true], at: [(1, 1), (78, 1), (1, 38), (78, 38), (40, 38)], scroll: 20)
    }

    func testARoundedHostViewCutsAViewThatFillsOnlyItsTop() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let card = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 80)), top = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 40))
        (card.cornerRadius, top.backgroundColor) = (20, LoomColor(red: 0, green: 0, blue: 1, alpha: 1))
        card.addSubview(top)
        try show(card)
        let points = [(1, 1), (78, 1), (1, 38), (40, 1), (40, 50)]
        XCTAssertEqual(try sampledColors(at: points, settled: true).map { isBlue($0) }, [false, false, true, true, false])
        card.maskedCorners = [.layerMaxXMinYCorner]
        XCTAssertEqual(try sampledColors(at: points, settled: true).map { isBlue($0) }, [true, false, true, true, false])
        (card.masksToBounds, card.maskedCorners) = (false, .all)
        XCTAssertEqual(try sampledColors(at: points, settled: true).map { isBlue($0) }, [true, true, true, true, false])
    }

    private func filmPage(_ source: String, heard: @escaping (String) -> Void) throws -> LoomView {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let inks = ["film": "#0000ff", "bar": "#00ff00"]
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        view.onEmit = { name, _ in heard(name) }
        let context = context(.standard)
        view.media = { slot, _ in
            let name = slot.style.image
            guard let document = try? LoomCompiler.compile("Rect().fill(\"\(inks[name] ?? "")\").fillWidth().fillHeight().onTap { emit(\"\(name)\") }") else { return nil }
            let content = LoomView(document: document, context: context, trust: .app)
            content.onEmit = { name, _ in heard(name) }
            return LoomViewSlot(content)
        }
        try show(view)
        return view
    }

    private func press(_ x: Float, _ y: Float) { for kind: UInt32 in 0...2 { mouse(kind, x, y, 0, kind == 0 ? 0 : 1, 0) } }

    func testContentOverAHostedViewOfAScrollLiesOverItAndTakesItsPresses() throws {
        var heard: [String] = []
        let view = try filmPage("""
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Rect().fill("#ffff00").frame(width: 80, height: 10)
                    ZStack(alignment: .topLeading) {
                        Media("film").frame(width: 80, height: 50)
                        Rect().fill("#ff0000").frame(width: 20, height: 20).onTap { emit("label") }
                        Rect().fill("#ff00ff").frame(width: 20, height: 20).margin(top: 30)
                    }.frame(width: 80, height: 50)
                    Rect().fill("#ffff00").frame(width: 80, height: 100)
                }
            }.id("page").frame(width: 80, height: 60).margin(top: 10)
            Media("bar").frame(width: 80, height: 15).margin(top: 55)
        }.fillWidth().fillHeight()
        """) { heard.append($0) }
        let points = [(10, 30), (40, 30), (10, 52), (10, 62)]
        XCTAssertEqual(try colors(points, settled: true), ["blue", "blue", "blue", "green"])
        press(10, 30)
        XCTAssertEqual(heard, ["film"])
        view.mediaFollowsScroll = true
        XCTAssertEqual(try colors(points, settled: true), ["blue", "blue", "blue", "green"])
        view.liftsContentOverMedia = true
        XCTAssertEqual(try colors(points, settled: true), ["red", "blue", "pink", "green"])
        heard = []
        for (x, y) in [(10, 30), (40, 30), (10, 52), (10, 62)] as [(Float, Float)] { press(x, y) }
        XCTAssertEqual(heard, ["label", "film", "bar"])
        view.scroll(id: "page", toOffset: 15, animated: false)
        XCTAssertEqual(try colors([(10, 5), (10, 15), (10, 30), (10, 40), (10, 62)], settled: true), ["paper", "red", "blue", "pink", "green"])
        heard = []
        press(10, 5)
        press(10, 15)
        press(10, 30)
        XCTAssertEqual(heard, ["label", "film"])
        view.scroll(id: "page", toOffset: 0, animated: false)
        view.liftsContentOverMedia = false
        XCTAssertEqual(try colors(points, settled: true), ["blue", "blue", "blue", "green"])
    }

    func testRowsDrawnBeforeAreLiftedOverTheirHostedViewsToo() throws {
        let view = try filmPage("""
        state rows = [1, 2, 3, 4]
        state shown = true
        ScrollView {
            List(spacing: 0) {
                for r in rows key r {
                    ZStack(alignment: .topLeading) {
                        if shown { Media("film").frame(width: 80, height: 30) }
                        Rect().fill("#ff0000").frame(width: 20, height: 10)
                    }.frame(width: 80, height: 40)
                }
            }
        }.id("page").frame(width: 80, height: 80)
        """) { _ in }
        let points = [(10, 5), (40, 5), (10, 45), (40, 45)]
        XCTAssertEqual(try colors(points, settled: true), ["blue", "blue", "blue", "blue"])
        view.mediaFollowsScroll = true
        view.liftsContentOverMedia = true
        XCTAssertEqual(try colors(points, settled: true), ["red", "blue", "red", "blue"])
        view.scroll(id: "page", toOffset: 20, animated: false)
        XCTAssertEqual(try colors([(10, 5), (10, 25), (10, 65)], settled: true), ["blue", "red", "red"])
        view.runtime.set("shown", .bool(false))
        XCTAssertEqual(try colors([(10, 25), (40, 25)], settled: true), ["red", "paper"])
        view.runtime.set("shown", .bool(true))
        XCTAssertEqual(try colors([(10, 25), (40, 25)], settled: true), ["red", "blue"])
    }

    func testAPartAboveTheNativesOfAScrollIsRaisedOnlyWhenTheViewAllowsIt() throws {
        var heard: [String] = []
        let view = try filmPage("""
        ZStack(alignment: .topLeading) {
            Media("film").frame(width: 80, height: 80)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Rect().fill("#ff0000").frame(width: 20, height: 20).onTap { emit("label") }.aboveNatives()
                    Spacer().frame(width: 80, height: 100)
                }
            }.id("page").frame(width: 80, height: 60).margin(top: 10)
            Media("bar").frame(width: 80, height: 10)
            Rect().fill("#ff00ff").frame(width: 10, height: 10).margin(leading: 70).aboveNatives()
        }.fillWidth().fillHeight()
        """) { heard.append($0) }
        let points = [(10, 15), (40, 15), (10, 5), (75, 5)]
        XCTAssertEqual(try colors(points, settled: true), ["blue", "blue", "green", "pink"])
        press(10, 15)
        view.aboveNativesInScrolls = true
        XCTAssertEqual(try colors(points, settled: true), ["red", "blue", "green", "pink"])
        press(10, 15)
        press(40, 15)
        XCTAssertEqual(heard, ["film", "label", "film"])
        view.scroll(id: "page", toOffset: 10, animated: false)
        XCTAssertEqual(try colors([(10, 5), (10, 15), (10, 25)], settled: true), ["green", "red", "blue"])
    }

    func testAViewRoundsOnlyTheCornersItsMaskNames() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let view = LoomView(document: try LoomCompiler.compile("Rect().fill(\"#0000ff\").fillWidth().fillHeight()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        view.cornerRadius = 20
        view.maskedCorners = [.layerMinXMinYCorner, .layerMaxXMinYCorner]
        try show(view)
        let placed = try XCTUnwrap(shown("id").first { $0["hosts"] == .bool(true) })
        XCTAssertEqual([placed["radiusTL"], placed["radiusTR"], placed["radiusBR"], placed["radiusBL"]], [.double(20), .double(20), .double(0), .double(0)])
        let points = [(1, 1), (78, 1), (1, 78), (78, 78), (40, 40)]
        let clear: [UInt8] = [0, 0, 0, 0], blue: [UInt8] = [255, 0, 0, 255]
        XCTAssertEqual(try sampledColors(at: points), [clear, clear, blue, blue, blue])
        view.maskedCorners = .all
        settle()
        XCTAssertEqual(try sampledColors(at: points), [clear, clear, clear, clear, blue])
        view.maskedCorners = []
        settle()
        XCTAssertEqual(try sampledColors(at: points), [blue, blue, blue, blue, blue])
    }

    func testALayerRoundsOnlyTheCornersItsMaskNames() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        layer.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
        layer.cornerRadius = 10
        layer.maskedCorners = [.layerMinXMaxYCorner]
        layer.contents = LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 128, count: 16))
        try show(LoomLayerView(layer))
        let drawn = try XCTUnwrap(shown("picture").first)
        XCTAssertEqual([drawn["radiusTL"], drawn["radiusTR"], drawn["radiusBR"], drawn["radiusBL"]], [.double(0), .double(0), .double(0), .double(10)])
    }

    func testTheRoleOfAViewReachesTheTreeOfTheScreenReader() throws {
        let view = try shownView("Rect().fillWidth().fillHeight()", CGRect(x: 0, y: 0, width: 80, height: 60))
        func groups() -> [Access.Node] { stage.screen.accessNodes().filter { $0.role == .group } }
        XCTAssertTrue(groups().isEmpty)
        view.setAccessibilityRole(.group)
        settle()
        let node = try XCTUnwrap(groups().first)
        XCTAssertEqual(groups().count, 1)
        XCTAssertEqual(node.frame.size, CGSize(width: 80, height: 60))
        XCTAssertEqual(node.label, "")
        view.setAccessibilityLabel("Photo")
        settle()
        XCTAssertEqual(groups().map(\.label), ["Photo"])
        view.setAccessibilityRole(.image)
        settle()
        XCTAssertTrue(groups().isEmpty)
        XCTAssertEqual(stage.screen.accessNodes().filter { $0.role == .image }.count, 1)
        view.setAccessibilityRole(nil)
        settle()
        XCTAssertTrue(stage.screen.accessNodes().isEmpty)
    }

    func testTheSnapshotOfAnElementIsWhatTheScreenDraws() throws {
        let view = try shownView("VStack(alignment: .leading, spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 30, height: 10).id(\"head\"); Rect().fill(\"#0000ff\").frame(width: 30, height: 20).id(\"body\") }", CGRect(x: 0, y: 0, width: 80, height: 60))
        let proxy = try XCTUnwrap(view.interactionView(id: "body") as? LoomInteractionView)
        let image = try XCTUnwrap(proxy.elementSnapshot)
        XCTAssertEqual([image.width, image.height], [30, 20])
        XCTAssertEqual(Array(image.pixels[(10 * image.bytesPerRow + 15 * 4)...].prefix(4)), [255, 0, 0, 255])
        let head = try XCTUnwrap((view.interactionView(id: "head") as? LoomInteractionView)?.elementSnapshot)
        XCTAssertEqual(Array(head.pixels[0..<4]), [0, 0, 255, 255])
    }

    private func presented(_ extra: String = "", around: String = "", states: String = "", inside: String = "") throws -> (view: LoomView, content: LoomView, element: Element) {
        let source = """
        state left = 10
        state protects = false
        state log = 0
        \(states)
        ZStack(alignment: .topLeading) {
            Rect().fill("#ffff00").frame(width: 200, height: 200)
            ZStack(alignment: .topLeading) {
                Media("slot").frame(width: 20, height: 40).margin(leading: 20)
                Rect().fill("#ff0000").frame(width: 40, height: 10).aboveNatives().onTap { log += 1 }
                \(inside)
            }.frame(width: 40, height: 40).background("#00ff00").preventsCapture(protects)\(extra).margin(leading: left, top: 10).id("part")
        }.frame(width: 200, height: 200, alignment: .topLeading)\(around)
        """
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let content = LoomView(document: try LoomCompiler.compile("Rect().fill(\"#0000ff\").fillWidth().fillHeight()"), context: context(.standard), trust: .app)
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        view.media = { element, _ in element.style.image == "slot" ? LoomViewSlot(content) : nil }
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 300))
        page.backgroundColor = .white
        page.addSubview(view)
        try show(page)
        settle()
        return (view, content, try XCTUnwrap(view.element(id: "part")))
    }

    private func colors(_ points: [(x: Int, y: Int)], settled: Bool = false) throws -> [String] {
        let names: [[UInt8]: String] = [[0, 0, 255, 255]: "red", [255, 0, 0, 255]: "blue", [0, 255, 0, 255]: "green", [0, 255, 255, 255]: "yellow", [255, 0, 255, 255]: "pink", [255, 255, 255, 255]: "paper"]
        return try sampledColors(at: points, settled: settled).map { names[$0] ?? "\($0)" }
    }

    @discardableResult
    private func present(_ part: Element, in view: LoomView, _ order: LoomHostView.Order = .above, frame: CGRect = CGRect(x: 100, y: 210, width: 40, height: 40)) throws -> LoomPresentationHost {
        let host = LoomPresentationHost(frame: frame)
        try XCTUnwrap(view.superview).addSubview(host, positioned: order, relativeTo: view)
        view.setPresentationHosts([(part, host)])
        return host
    }

    func testAPresentedElementIsDrawnOnceInItsHostWithItsHostedViewUnderItsForeground() throws {
        let (view, content, part) = try presented()
        let here = [(x: 15, y: 40), (x: 15, y: 15), (x: 40, y: 40), (x: 40, y: 15)], there = here.map { (x: $0.x + 90, y: $0.y + 200) }
        XCTAssertEqual(try colors(here + there), ["green", "red", "blue", "red", "paper", "paper", "paper", "paper"])
        let host = try present(part, in: view)
        XCTAssertTrue(content.superview?.superview === host || content.superview === host)
        XCTAssertEqual(try colors(here + there), ["yellow", "yellow", "yellow", "yellow", "green", "red", "blue", "red"])
        host.frame.origin.x = 60
        XCTAssertEqual(try colors([(x: 65, y: 240), (x: 120, y: 240)]), ["green", "paper"])
        host.isHidden = true
        XCTAssertEqual(try colors(here), ["yellow", "yellow", "yellow", "yellow"])
        host.isHidden = false
        view.setPresentationHosts([])
        XCTAssertEqual(try colors(here + there), ["green", "red", "blue", "red", "paper", "paper", "paper", "paper"])
    }

    func testTheFrontPartsOfAHostedPageAreDrawnWhereItsForegroundIs() throws {
        let front = "Rect().fill(\"#0000ff\").frame(width: 20, height: 20).aboveNatives()"
        let host = try layerHost("ZStack(alignment: .topLeading) { Rect().fill(\"#ff0000\").frame(width: 60, height: 20)\n\(front) }")
        let root = LoomHostView(frame: CGRect(origin: .zero, size: size)), cover = SimpleLayer(frame: CGRect(x: 10, y: 10, width: 40, height: 20))
        let slots = [LoomLayerHostSlot(plane: .content, name: "back"), LoomLayerHostSlot(plane: .foreground, name: "front")], points = [(x: 20, y: 20), (x: 40, y: 20), (x: 60, y: 20)]
        cover.backgroundColor = LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)
        for layer in [slots[0].layer, cover, slots[1].layer] { try XCTUnwrap(root.layer).addSublayer(layer) }
        for slot in slots { (slot.layer.frame, slot.host) = (CGRect(x: 10, y: 10, width: 60, height: 20), host) }
        try show(root)
        XCTAssertEqual(try colors(points), ["blue", "green", "red"])
        slots[1].host = nil
        XCTAssertEqual(try colors(points), ["green", "green", "red"])
    }

    func testAViewInARaisedPartIsInFrontOfTheRaisedPartsBeforeItAndUnderThoseAfterIt() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 60, height: 20).aboveNatives()
            ZStack(alignment: .topLeading) { Media("page").frame(width: 40, height: 20) }.aboveNatives()
            Rect().fill("#0000ff").frame(width: 20, height: 20).aboveNatives()
        }
        """
        let inner = LoomView(document: try LoomCompiler.compile("Rect().fill(\"#00ff00\").fillWidth().fillHeight()"), context: context(.standard), trust: .app)
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 60, height: 20), trust: .app)
        view.media = { _, _ in LoomViewSlot(inner) }
        try show(view)
        XCTAssertEqual(try colors([(x: 10, y: 10), (x: 30, y: 10), (x: 50, y: 10)]), ["blue", "green", "red"])
    }

    func testAnElementOverOrBesideASunkViewIsStillDrawnOnlyInItsHost() throws {
        for extra in ["", ".aboveNatives()"] {
            let (view, _, part) = try presented(extra), sunk = LoomHostView(frame: CGRect(x: 150, y: 150, width: 10, height: 10))
            sunk.wantsLayer = true
            sunk.layer?.zPosition = -1
            view.addSubview(sunk)
            try present(part, in: view)
            settle()
            XCTAssertEqual(try colors([(x: 15, y: 40), (x: 15, y: 15), (x: 105, y: 240), (x: 105, y: 215)]), ["yellow", "yellow", "green", "red"], extra)
        }
    }

    func testAHostOverTheOldPlaceShowsTheSamePicture() throws {
        for extra in ["", ".cornerRadius(8).clip()", ".shadow(4)", ".rotation(20)", ".opacity(0.5)"] {
            let (view, _, part) = try presented(extra), screen = stage.screen, root = try XCTUnwrap(screen.runtime.root)
            stageFrames(size, step: 0)
            let before = try XCTUnwrap(screen.picture(of: root, scale: 1)).pixels
            let host = LoomPresentationHost(frame: view.layoutFrame(of: part))
            view.addSubview(host)
            view.setPresentationHosts([(part, host)])
            stageFrames(size, step: 0)
            XCTAssertTrue(try XCTUnwrap(screen.picture(of: root, scale: 1)).pixels == before, extra)
        }
    }

    func testAHostBelowItsViewAndAHostWhoseViewIsHiddenAreDrawnToo() throws {
        let (view, _, part) = try presented()
        try present(part, in: view, .below)
        let points = [(x: 105, y: 240), (x: 105, y: 215), (x: 130, y: 240)]
        XCTAssertEqual(try colors(points), ["green", "red", "blue"])
        view.isHidden = true
        XCTAssertEqual(try colors(points), ["green", "red", "blue"])
    }

    private func presentedCounter(_ text: String, _ order: LoomHostView.Order) throws -> (view: LoomView, screen: Screen, word: Element) {
        prepareDesktopText()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let view = LoomView(document: try LoomCompiler.compile("""
        state open = "a1234"
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { \(text).counter().id("word") }.frame(width: 100, height: 40).background("#00ff00").id("part")
        }.frame(width: 200, height: 200, alignment: .topLeading)
        """), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 300))
        page.addSubview(view)
        try show(page)
        try present(XCTUnwrap(view.element(id: "part")), in: view, order, frame: CGRect(x: 50, y: 210, width: 100, height: 40))
        settle()
        return (view, try XCTUnwrap(view.surface as? Screen), try XCTUnwrap(view.element(id: "word")))
    }

    private func texts(of view: LoomView, showing secret: String?, _ draw: () -> Void) throws -> [UInt32] {
        let screen = try XCTUnwrap(view.surface as? Screen)
        view.setSecretText(secret, for: "code")
        draw()
        return screen.privateBlocks
    }

    private func kept(_ texts: [UInt32]) -> Int { texts.filter { loom_text_ascent($0) > 0 }.count }

    private func finishesRolling(_ word: Element, of view: LoomView, on screen: Screen, _ order: String) {
        XCTAssertTrue(isRolling(word, on: screen), order)
        view.isHidden = true
        draw(after: 0.02)
        XCTAssertTrue(isRolling(word, on: screen), order)
        settle()
        XCTAssertFalse(isRolling(word, on: screen), order)
    }

    private func isRolling(_ word: Element, on screen: Screen) -> Bool { word.style.secretText.isEmpty ? screen.hostedPage?.observe([.string("counterRolling"), .string(word.style.id)])?.firstFlag == true : screen.rolling(word, at: screen.painter.time) }

    func testASecretInAPresentedElementRollsBeforeItIsForgotten() throws {
        for order in [LoomHostView.Order.above, .below] {
            let (view, screen, word) = try presentedCounter("Text(\"\").secretText(\"code\")", order)
            let old = try texts(of: view, showing: "a1234", settle)
            XCTAssertGreaterThan(kept(old), 0, "\(order)")
            let new = try texts(of: view, showing: "a1734") { draw(after: 0.02) }
            XCTAssertGreaterThan(kept(new), 0, "\(order)")
            for _ in 0..<3 {
                XCTAssertTrue(isRolling(word, on: screen), "\(order)")
                draw(after: 0.02)
            }
            settle()
            XCTAssertFalse(isRolling(word, on: screen), "\(order)")
            XCTAssertEqual(kept(old), 0, "\(order)")
            XCTAssertGreaterThan(kept(new), 0, "\(order)")
            _ = try texts(of: view, showing: nil, settle)
            settle()
            XCTAssertEqual(kept(new), 0, "\(order)")
        }
    }

    func testASecretInAPresentedElementIsForgottenWhileItsViewIsHidden() throws {
        for order in [LoomHostView.Order.above, .below] {
            let (view, screen, word) = try presentedCounter("Text(\"\").secretText(\"code\")", order)
            let old = try texts(of: view, showing: "a1234", settle), next = try texts(of: view, showing: "a1734") { draw(after: 0.02) }
            finishesRolling(word, of: view, on: screen, "\(order)")
            XCTAssertEqual(kept(old), 0, "\(order)")
            let last = try texts(of: view, showing: "a1834", settle)
            XCTAssertEqual(kept(next), 0, "\(order)")
            XCTAssertGreaterThan(kept(last), 0, "\(order)")
            _ = try texts(of: view, showing: nil, settle)
            settle()
            XCTAssertEqual(kept(last), 0, "\(order)")
        }
    }

    func testARollInAPresentedElementGoesOnWhileItsViewIsHidden() throws {
        for order in [LoomHostView.Order.above, .below] {
            let (view, screen, word) = try presentedCounter("Text(open)", order)
            view.runtime.set("open", .string("a1734"))
            draw(after: 0.02)
            finishesRolling(word, of: view, on: screen, "\(order)")
        }
    }

    func testAnAnimationRunsInAHostThatIsDrawnBeforeItsDocumentOrWithoutIt() throws {
        let (view, _, part) = try presented(".opacity(log > 0 ? 0.2 : 1)")
        try present(part, in: view, .below)
        let painter = try XCTUnwrap(view.surface as? Screen).painter
        var asked: [Double] = []
        painter.asksFrame = { asked.append($0) }
        for (hides, value, from, to) in [(false, 1, 1.0, 0.2), (true, 0, 0.2, 1.0)] {
            view.isHidden = hides
            settle()
            view.runtime.set("log", .int(value))
            view.runtime.animateNextFlush(1, curve: LoomCurve(kind: .timing("linear"), duration: 1, delay: 0))
            view.updateNow()
            draw()
            XCTAssertEqual(try XCTUnwrap(view.shownOpacity(of: part)), from, accuracy: 0.1, "\(hides)")
            asked = []
            draw(after: 0.5)
            XCTAssertEqual(try XCTUnwrap(view.shownOpacity(of: part)), 0.6, accuracy: 0.15, "\(hides)")
            XCTAssertEqual(asked.min(), 1.0 / 60, "\(hides)")
            settle()
            asked = []
            draw()
            XCTAssertEqual(try XCTUnwrap(view.shownOpacity(of: part)), to, accuracy: 0.001, "\(hides)")
            XCTAssertEqual(asked, [], "\(hides)")
        }
    }

    private func forEachPlace(of part: Element, in view: LoomView, _ body: (String) throws -> Void) throws {
        for (place, order, hides) in [("above", LoomHostView.Order.above, false), ("below", .below, false), ("hidden", .above, true)] {
            try present(part, in: view, order)
            view.isHidden = hides
            settle()
            try body(place)
        }
    }

    func testATimerInAHostTellsItsDocumentWhatHappened() throws {
        let timer = "FireTimer(deadline: deadline, timeout: 20).onChange { emit(\"timer\", newValue) }.frame(width: 10, height: 10)"
        let (view, _, part) = try presented(states: "state deadline = 9999999999", inside: timer), painter = try XCTUnwrap(view.surface as? Screen).painter
        var wall = 1000.0, events: [String] = []
        painter.wall = { wall }
        view.onEmit = { events += $1.map(\.text) }
        try forEachPlace(of: part, in: view) { place in
            wall += 1000
            events = []
            view.runtime.set("deadline", .double(wall + 15))
            view.updateNow()
            draw()
            XCTAssertEqual(events, [], place)
            wall += 5.5
            draw()
            XCTAssertEqual(events, ["half"], place)
            wall += 10
            draw()
            draw()
            XCTAssertEqual(events, ["half", "timeout"], place)
        }
    }

    func testMediaInAHostTellsItsDocumentWhatItPlays() throws {
        let id = UUID().uuidString
        defer { LoomMediaData.remove(id: id) }
        LoomMediaData.register(Data(#"""
        {"v":"5.7.4","fr":24,"ip":0,"op":4,"w":8,"h":8,"layers":[
            {"ty":1,"ind":1,"sw":8,"sh":8,"sc":"#FF0000","ip":0,"op":4,"st":0,"sr":1,
             "ks":{"o":{"a":1,"k":[{"t":0,"s":[100],"o":{"x":[0.5],"y":[0.5]},"i":{"x":[0.5],"y":[0.5]}},{"t":4,"s":[0]}]},"r":{"k":0},"p":{"k":[0,0,0]},"a":{"k":[0,0,0]},"s":{"k":[100,100,100]}}}
        ]}
        """#.utf8), id: id)
        let media = "if shows { Media(\"\(LoomMediaData.source(id: id)):once\").frame(width: 10, height: 10).onChange { emit(\"media\", newValue.event) } }"
        let (view, _, part) = try presented(states: "state shows = false", inside: media)
        var events: [String] = []
        let (ahead, capturing) = (Desktop.ahead, GlassHost.capturing)
        defer { (Desktop.ahead, GlassHost.capturing) = (ahead, capturing) }
        try XCTUnwrap(view.surface as? Screen).painter.glass.keyWindow = { true }
        view.onEmit = { events += $1.map(\.text) }
        try forEachPlace(of: part, in: view) { place in
            events = []
            view.runtime.set("shows", .bool(true))
            view.updateNow()
            Desktop.ahead += LoomHostClock.now
            _ = try pictureData(stage.screen, ["--scale", "1", "--wait", "0.3", "--wait", "0.3"])
            XCTAssertEqual(events, ["load", "end"], place)
            view.runtime.set("shows", .bool(false))
            view.updateNow()
            settle()
        }
    }

    func testParticlesGoOnInAHostAndOverHostedViews() throws {
        for look in ["", ".aboveNatives()"] {
            let (view, _, part) = try presented(inside: "Rect().frame(width: 10, height: 10)\(look).particles(style: \"spoiler\")"), screen = try XCTUnwrap(view.surface as? Screen)
            func goesOn(_ place: String) throws {
                draw()
                let overlay = try XCTUnwrap(screen.hostedPage?.particleLayer, look + place)
                for _ in 0..<3 {
                    draw(after: 0.1)
                    XCTAssertEqual(screen.hostedPage?.particleLayer, overlay, look + place)
                }
            }
            try goesOn("document")
            try forEachPlace(of: part, in: view, goesOn)
        }
    }

    func testACheckmarkMovesInAHostWhoseDocumentIsHidden() throws {
        let (view, _, part) = try presented(states: "state checked = false", inside: "Image(\"box\").checkmark(\"tick\").selected(checked).frame(width: 10, height: 10)")
        let painter = try XCTUnwrap(view.surface as? Screen).painter
        var asked: [Double] = [], checked = false
        painter.asksFrame = { asked.append($0) }
        try forEachPlace(of: part, in: view) { place in
            checked.toggle()
            view.runtime.set("checked", .bool(checked))
            view.updateNow()
            draw()
            asked = []
            draw(after: 0.04)
            XCTAssertEqual(asked.min(), 1.0 / 60, place)
            settle()
            asked = []
            draw()
            XCTAssertEqual(asked, [], place)
        }
    }

    func testASceneGoesOnInAHostAndOverHostedViews() throws {
        for look in ["", ".aboveNatives()"] {
            let (view, _, part) = try presented(inside: """
            Scene3D(camera: .ortho(size: 12, position: [0, 10, 0]), shadows: false, fields: [.wind(vector: [2, 0, 1])], gust: 1, cloudShadows: true) {
                Mesh(.plane).size([16, 1, 16])
            }.frame(width: 10, height: 10)\(look)
            """)
            let scenes = try XCTUnwrap((view.surface as? Screen)?.scenes)
            func goesOn(_ place: String) {
                XCTAssertTrue(scenes.isRunning, look + place)
                XCTAssertEqual(scenes.images, 1, look + place)
            }
            goesOn("document")
            try forEachPlace(of: part, in: view, goesOn)
        }
    }

    func testAStripInAHostSlidesToItsRevealedChild() throws {
        let strip = """
        ScrollView(.horizontal, reveal: "tab-\\(tab)", justify: .center) {
            HStack(spacing: 0) { for i in range(20) key i { Rect().frame(width: 20, height: 10).id("tab-\\(i)") } }
        }.id("strip").frame(width: 40, height: 10)
        """
        let (view, _, part) = try presented(states: "state tab = 0", inside: strip), element = try XCTUnwrap(view.element(id: "strip"))
        var tab = 0
        try forEachPlace(of: part, in: view) { place in
            tab = 6 - tab
            view.runtime.set("tab", .int(tab))
            view.updateNow()
            draw()
            draw(after: 0.1)
            XCTAssertGreaterThan(element.scrollOffset.x, 1, place)
            XCTAssertLessThan(element.scrollOffset.x, 109, place)
            draw(after: 1)
            XCTAssertEqual(element.scrollOffset.x, tab == 0 ? 0 : 110, accuracy: 0.001, place)
        }
    }

    func testAProtectedPresentedElementKeepsTheWindowOutOfCaptures() throws {
        let (view, _, part) = try presented()
        for order in [LoomHostView.Order.above, .below] {
            let host = try present(part, in: view, order)
            draw()
            XCTAssertFalse(stage.screen.showsGuarded)
            view.runtime.set("protects", .bool(true))
            settle()
            XCTAssertTrue(stage.screen.showsGuarded, "\(order)")
            host.isHidden = true
            draw()
            XCTAssertFalse(stage.screen.showsGuarded)
            view.runtime.set("protects", .bool(false))
            settle()
        }
    }

    func testAPressOverThePresentedForegroundReachesTheDocumentThroughACover() throws {
        let (view, _, part) = try presented(), page = try XCTUnwrap(view.superview), cover = LoomView(document: try LoomCompiler.compile("Rect().fill(\"#ffffff\").fillWidth().fillHeight().onTap { emit(\"cover\") }"), context: context(.standard), frame: page.bounds, trust: .app)
        var covered = 0
        cover.onEmit = { _, _ in covered += 1 }
        page.addSubview(cover)
        func press(_ x: Float, _ y: Float) {
            for kind: UInt32 in 0 ... 2 { mouse(kind, x, y, 0, 1, 0) }
            settle()
        }
        settle()
        press(20, 14)
        XCTAssertEqual([covered, view.runtime.value(of: "log")?.asDouble.map { Int($0) }], [1, 0])
        let host = LoomPresentationHost(frame: view.layoutFrame(of: part))
        page.addSubview(host)
        view.setPresentationHosts([(part, host)])
        settle()
        press(20, 14)
        XCTAssertEqual([covered, view.runtime.value(of: "log")?.asDouble.map { Int($0) }], [1, 1])
        press(14, 40)
        XCTAssertEqual([covered, view.runtime.value(of: "log")?.asDouble.map { Int($0) }], [2, 1])
    }

    func testAHostThatFollowsAnAnimatedFlushMovesItsElementOnce() throws {
        let (view, _, part) = try presented(), host = LoomPresentationHost(frame: view.layoutFrame(of: part))
        view.addSubview(host)
        host.followsElementFrame = true
        view.setPresentationHosts([(part, host)])
        settle()
        view.runtime.set("left", .double(110))
        view.runtime.animateNextFlush(1, curve: LoomCurve(kind: .timing("linear"), duration: 1, delay: 0))
        view.updateNow()
        draw()
        let start = LoomHostMotion.now()
        draw(after: 0.5)
        let shown = host.shownFrame.minX, passed = LoomHostMotion.now() - start
        XCTAssertEqual(Double(shown), 10 + 100 * passed, accuracy: 15)
        XCTAssertEqual(try colors([(x: Int(shown) + 5, y: 40), (x: Int(shown) - 5, y: 40)]), ["green", "yellow"])
    }

    func testAFilmOfAPresentedElementIsDrawnOnceInItsHost() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill("#ffff00").frame(width: 200, height: 200)
            Media("film").frame(width: 40, height: 40).margin(leading: 10, top: 10).id("part")
        }.frame(width: 200, height: 200, alignment: .topLeading)
        """
        let film = SimpleLayer(), page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 200, height: 300))
        film.backgroundColor = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 0.5)
        page.backgroundColor = .white
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 200), layers: { $0.kind == .media ? LoomHostedArtwork(film) : nil }, trust: .app)
        page.addSubview(view)
        try show(page)
        settle()
        XCTAssertFalse(try ["yellow", "paper"].contains(colors([(x: 30, y: 30)])[0]))
        try present(XCTUnwrap(view.element(id: "part")), in: view)
        settle()
        draw()
        let image = try XCTUnwrap(stage.screen.picture(of: XCTUnwrap(stage.screen.runtime.root), scale: 1))
        for x in [102, 120, 138] {
            for (level, wanted) in zip(image.pixels[(230 * image.bytesPerRow + x * 4)...].prefix(3), [255, 128, 128]) { XCTAssertEqual(Int(level), wanted, accuracy: 2, "\(x)") }
        }
        XCTAssertEqual(try colors([(x: 30, y: 30), (x: 98, y: 230), (x: 142, y: 230)]), ["yellow", "paper", "paper"])
    }

    func testAPictureOfThePresentedElementStillShowsIt() throws {
        let (view, _, part) = try presented()
        try present(part, in: view)
        stageFrames(size, step: 0)
        let image = try XCTUnwrap(view.snapshot(id: "part"))
        XCTAssertEqual(Array(image.pixels[(30 * image.bytesPerRow + 5 * 4)...].prefix(4)), [0, 255, 0, 255])
    }

    func testAKeyItsDocumentPassesOnIsNotTaken() throws {
        let view = LoomView(document: try LoomCompiler.compile("on key(name) { if name == \"escape\" { emit(\"pass\") } }\nRect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        view.onEmit = { [weak view] name, _ in if name == "pass" { view?.passEvent() } }
        let screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertFalse(screen.offers("key", [.string("escape")]))
        XCTAssertTrue(screen.offers("key", [.string("enter")]))
    }

    func testALetterTypedWithoutAFieldIsAKeyOfTheWindow() throws {
        try show(LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app))
        var heard: [String] = []
        let monitor = LoomPortableInput.shared.monitor([.keyDown, .keyUp]) { event in
            heard.append("\(event.keyCode) \(event.characters ?? "") \(event.eventModifiers.contains(.shift)) \(event.isARepeat)")
            return event.characters != "h"
        }
        defer { DesktopStage.letterKey = { loom_host_letter_key() } }
        XCTAssertTrue(stage.takesText(0, session: 0, text: "g"))
        XCTAssertTrue(stage.takesText(9, session: 0, text: "G"))
        XCTAssertFalse(stage.takesText(0, session: 0, text: "h"))
        for text in ["@", "🙂", "+", "_"] { XCTAssertTrue(stage.takesText(0, session: 0, text: text)) }
        XCTAssertFalse(stage.takesText(1, session: 0, text: "g"))
        DesktopStage.letterKey = { Unicode.Scalar("f").value }
        XCTAssertTrue(stage.takesText(0, session: 0, text: "А"))
        XCTAssertTrue(stage.offersKeyUp("а"))
        XCTAssertEqual(heard, ["5 g false false", "5 G true true", "4 h false false"] + ["@", "🙂"].map { "\(LoomKeyNames.otherLetter) \($0) false false" } + ["24 + false false", "27 _ false false", "3 А true false", "3 а true false"])
        monitor.cancel()
    }

    func testAnActionKnowsTheElementThatWasActivatedByKey() throws {
        let view = try shownView("""
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onTap { emit("open") }.id("row")
            Button("Photo") { emit("photo") }.id("photo")
        }
        """, CGRect(x: 0, y: 0, width: 200, height: 120), context: LoomUIContext(theme: .light, localize: { $0 }))
        var activated: [String] = []
        view.onEmit = { [weak view] name, _ in activated.append(name + ":" + (view?.activeElement?.style.id ?? "")) }
        for key in ["tab", "enter", "tab", "space", "tab", "enter"] {
            try press(key)
        }
        XCTAssertEqual(activated, ["open:row", "photo:photo", "open:row"])
    }

    func testALetterTypedAtAControlGoesToTheNextFieldThatTakesText() throws {
        let view = try fieldView("""
        VStack(spacing: 0) {
            TextField("Name").id("field"); Button("Photo") { }.id("photo")
            TextField("Hidden").hidden(true).id("hidden"); TextField("Off").disabled(true).id("off")
            TextField("About").id("about"); Button("Done") { }.id("done")
        }
        """)
        window.router.setResponder(with: view, priority: .low) { [weak view] in view?.firstTextInputResponder() }
        for (control, field) in [("photo", "about"), ("done", "field")] {
            try press("tab")
            XCTAssertEqual(view.focused?.style.id, control)
            typeText(0, session: 0, text: "n")
            XCTAssertEqual([view.focusedFieldId, (view.surface as? Screen).flatMap { $0.drawsRustPage ? $0.activeEditor?.text : $0.painter.field?.edit.text }], [field, "n"])
        }
    }

    func testAHostGivesItsViewTooltipsWhileItKeepsThem() throws {
        let view = try shownView("Rect()", CGRect(x: 0, y: 0, width: 80, height: 80))
        let surface = try XCTUnwrap(view.surface as? Screen)
        var tooltip: AnyObject? = view.hostTooltips([CGRect(x: 10, y: 10, width: 20, height: 20)]) { "Yesterday" }
        XCTAssertTrue(surface.hostTooltip(CGPoint(x: 15, y: 15)) === tooltip)
        XCTAssertNil(surface.hostTooltip(CGPoint(x: 45, y: 15)))
        surface.tooltips.aim(at: tooltip, CGPoint(x: 15, y: 15))
        XCTAssertNil(surface.tooltip)
        surface.clock.advance(to: surface.clock.now + Tooltips.delay + 0.1)
        XCTAssertEqual(surface.tooltip?.text, "Yesterday")
        tooltip = nil
        XCTAssertNil(surface.tooltip)
        XCTAssertNil(surface.hostTooltip(CGPoint(x: 15, y: 15)))
    }

    func testATurnedLayerIsDrawnTurnedAroundItsCenter() throws {
        let layer = SimpleLayer(frame: CGRect(x: 50, y: 60, width: 20, height: 10))
        layer.backgroundColor = .white
        layer.setAffineTransform(LoomTransform(rotationAngle: .pi / 2))
        let parent = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        parent.addSublayer(layer)
        try show(LoomLayerView(parent))
        let piece = try XCTUnwrap(shown("fill").last)
        XCTAssertEqual(piece["x"], .double(50))
        XCTAssertEqual(piece["y"], .double(60))
        XCTAssertEqual(piece["width"], .double(20))
        XCTAssertEqual(try XCTUnwrap(piece["turn"]?.asDouble), 90, accuracy: 0.001)
    }

    private func picture(_ level: UInt8) -> LoomPixelImage? { LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: (0..<4).flatMap { _ in [0, 0, level, 255] }) }

    func testThePictureOfAViewIsDrawnUnderItsSubviews() throws {
        let page = LoomHostView(frame: CGRect(x: 20, y: 30, width: 40, height: 20)), below = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), image = picture(200)
        below.backgroundColor = .white
        page.addSubview(below)
        try show(page)
        XCTAssertTrue(shown("picture").isEmpty)
        page.layer?.contents = image
        draw()
        let drawn = try XCTUnwrap(shown("picture").first), views = shown("id")
        XCTAssertEqual([drawn["x"], drawn["y"], drawn["pictureWidth"], drawn["pictureHeight"]], [.double(20), .double(30), .double(40), .double(20)])
        XCTAssertEqual(views.last?["fill"], .string("#ffffffff"))
        XCTAssertEqual(shown("picture").count, 1)
    }

    func testANewPictureFadesInOverTheOneBefore() throws {
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), images = [picture(200), picture(100), picture(50)]
        page.layer?.contents = images[0]
        try show(page)
        XCTAssertTrue(shown("leaving").isEmpty)
        page.layer?.contents = images[1]
        page.layer?.animateContents()
        draw(after: 0.1)
        let fading = try XCTUnwrap(shown("leaving").first)
        XCTAssertNotEqual(fading["leaving"], fading["picture"])
        XCTAssertEqual(try XCTUnwrap(fading["arrival"]?.asDouble), 0.5, accuracy: 0.1)
        draw(after: 0.2)
        XCTAssertTrue(shown("leaving").isEmpty)
        XCTAssertEqual(shown("picture").first?["arrival"], .double(1))
        page.layer?.animateContents()
        draw(after: 0.1)
        XCTAssertTrue(shown("leaving").isEmpty)
        page.layer?.contents = images[2]
        draw(after: 0.05)
        XCTAssertTrue(shown("leaving").isEmpty)
    }

    func testAPictureThatArrivesDuringAFadeStartsItAgain() throws {
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), images = [picture(200), picture(100), picture(50)]
        func arrival() throws -> Double { try XCTUnwrap(shown("leaving").first?["arrival"]?.asDouble) }
        page.layer?.contents = images[0]
        try show(page)
        page.layer?.contents = images[1]
        page.layer?.animateContents()
        draw(after: 0.15)
        XCTAssertEqual(try arrival(), 0.75, accuracy: 0.1)
        page.layer?.contents = images[2]
        page.layer?.animateContents()
        draw(after: 0.05)
        XCTAssertEqual(try arrival(), 0.25, accuracy: 0.1)
        draw(after: 0.1)
        XCTAssertEqual(try arrival(), 0.75, accuracy: 0.1)
        draw(after: 0.1)
        XCTAssertTrue(shown("leaving").isEmpty)
        XCTAssertEqual(shown("picture").first?["arrival"], .double(1))
    }

    func testATurnedViewIsDrawnTurnedWithEverythingInIt() throws {
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 45)), video = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20)), corner = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 4))
        (video.backgroundColor, corner.backgroundColor) = (.black, .white)
        video.addSubview(corner)
        page.addSubview(video)
        video.frameCenterRotation = 90
        try show(page)
        let pieces = shown("fill")
        XCTAssertEqual(pieces.count, 2)
        let whole = try XCTUnwrap(pieces.first), part = try XCTUnwrap(pieces.last)
        XCTAssertEqual([whole["turn"], part["turn"]], [.double(90), .double(90)])
        XCTAssertEqual([whole["x"], whole["y"], whole["clipWidth"], whole["clipHeight"]], [.double(12.5), .double(17.5), .double(35), .double(20)])
        XCTAssertEqual([part["x"], part["y"], part["clipWidth"], part["clipHeight"]], [.double(33), .double(13), .double(10), .double(4)])
        video.frameCenterRotation = 0
        draw()
        XCTAssertEqual(shown("fill").map { $0["turn"] }, [.double(0), .double(0)])
    }

    private func colors(_ points: [(Int, Int)], _ steps: [(LoomHostView) -> Void]) throws -> [[Int]] {
        size = CGSize(width: 100, height: 100)
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100)), video = LoomHostView(frame: CGRect(x: 20, y: 30, width: 60, height: 40))
        page.backgroundColor = .white
        page.addSubview(video)
        try show(page)
        var left = steps[...]
        let picture = try XCTUnwrap(TestPNG.decode(paintedData(size) { _ in
            while let step = left.popFirst() {
                step(video)
                self.draw()
            }
            self.draw()
        }))
        return points.map { let color = picture.rgb($0, $1); return [color.r, color.g, color.b] }
    }

    private func halves(_ left: [UInt8], _ right: [UInt8]) -> LoomPixelImage? { LoomPixelImage.made(width: 2, height: 1, bytesPerRow: 8, pixels: left + right) }

    private func fade(to color: [UInt8], _ seconds: Double) -> (LoomHostView) -> Void {
        {
            $0.layer?.contents = self.halves(color, color)
            $0.layer?.animateContents()
            self.draw()
            Desktop.ahead += seconds
        }
    }

    private static func blackView(_ frame: CGRect = .zero, turn: CGFloat = 0) -> LoomHostView {
        let view = LoomHostView(frame: frame)
        view.backgroundColor = .black
        view.frameCenterRotation = turn
        return view
    }

    func testATurnedPictureAndAFadeReachTheScreen() throws {
        stopClock()
        let red: [UInt8] = [0, 0, 255, 255], green: [UInt8] = [0, 255, 0, 255]
        func turned(_ degrees: CGFloat) -> (LoomHostView) -> Void {
            {
                $0.layer?.contents = self.halves(red, green)
                $0.frameCenterRotation = degrees
            }
        }
        XCTAssertEqual(try colors([(23, 50), (77, 50), (50, 23)], [turned(0)]), [[255, 0, 0], [0, 255, 0], [255, 255, 255]])
        XCTAssertEqual(try colors([(50, 23), (50, 77), (23, 50)], [turned(90)]), [[255, 0, 0], [0, 255, 0], [255, 255, 255]])
        XCTAssertEqual(try colors([(50, 23), (50, 77)], [turned(-90)]), [[0, 255, 0], [255, 0, 0]])
        let half = try XCTUnwrap(colors([(50, 23)], [turned(90), fade(to: green, 0.1)]).first)
        XCTAssertEqual(half[0], 128, accuracy: 40)
        XCTAssertEqual(half[1], 128, accuracy: 40)
        XCTAssertEqual(try colors([(50, 23)], [turned(90), fade(to: green, 0.3)]), [[0, 255, 0]])
        let changed = try XCTUnwrap(colors([(50, 23)], [turned(90), fade(to: green, 0.1), { $0.layer?.contents = self.halves(green, green) }]).first)
        XCTAssertEqual(changed[0], 128, accuracy: 40)
    }

    func testATurnedViewInAMirroredContainerIsItsMirrorImage() throws {
        let grid = stride(from: 1, to: 100, by: 2).flatMap { y in stride(from: 1, to: 100, by: 2).map { x in (x, y) } }
        for degrees in [CGFloat(30), -30, 90, 120] {
            func shown(_ side: CGPoint, _ points: [(Int, Int)]) throws -> [[Int]] {
                try colors(points, [{
                    let container = LoomNativeContainerView(frame: $0.bounds), turned = LoomHostView(frame: CGRect(x: 8, y: 10, width: 36, height: 18)), half = LoomHostView(frame: CGRect(x: 0, y: 0, width: 18, height: 18))
                    (turned.backgroundColor, half.backgroundColor) = (LoomColor(red: 0, green: 1, blue: 0, alpha: 1), LoomColor(red: 1, green: 0, blue: 0, alpha: 1))
                    turned.addSubview(half)
                    turned.frameCenterRotation = degrees
                    container.addSubview(turned)
                    container.mirror = side
                    $0.addSubview(container)
                }])
            }
            for side in [CGPoint(x: -1, y: 1), CGPoint(x: 1, y: -1), CGPoint(x: -1, y: -1)] {
                let plain = try shown(CGPoint(x: 1, y: 1), grid.map { (side.x < 0 ? 99 - $0 : $0, side.y < 0 ? 99 - $1 : $1) }), mirrored = try shown(side, grid)
                XCTAssertGreaterThan(plain.filter { $0 != [255, 255, 255] }.count, 100)
                let wrong = zip(plain, mirrored).filter { zip($0, $1).contains { abs($0 - $1) > 128 } }.count
                XCTAssertLessThanOrEqual(wrong, 4, "turned by \(degrees), mirrored by \(side)")
            }
        }
    }

    func testATurnedMirroredContainerUndoesTheSameTurnOfItsView() throws {
        for degrees in [CGFloat(0), 30, -50, 90] {
            let shown = try colors([(40, 50), (60, 50), (50, 35), (50, 65), (40, 44), (60, 56)], [{
                let container = LoomNativeContainerView(frame: $0.bounds), turned = LoomHostView(frame: CGRect(x: 15, y: 12, width: 30, height: 16)), half = LoomHostView(frame: CGRect(x: 0, y: 0, width: 15, height: 16))
                (turned.backgroundColor, half.backgroundColor) = (LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1), LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1))
                turned.addSubview(half)
                container.addSubview(turned)
                (turned.frameCenterRotation, container.frameCenterRotation) = (degrees, degrees)
                container.mirror = CGPoint(x: -1, y: 1)
                $0.addSubview(container)
            }])
            XCTAssertEqual(shown, [[0, 255, 0], [255, 0, 0], [255, 255, 255], [255, 255, 255], [0, 255, 0], [255, 0, 0]], "\(degrees)")
        }
    }

    func testANamedCornerTurnsWithItsView() throws {
        let corners = [(31, 21), (68, 21), (68, 78), (31, 78)], names: [LoomPlatformCorners] = [.layerMinXMaxYCorner, .layerMinXMinYCorner, .layerMaxXMinYCorner, .layerMaxXMaxYCorner]
        for (index, name) in names.enumerated() {
            let shown = try colors(corners + [(50, 50)], [{
                $0.backgroundColor = .black
                ($0.cornerRadius, $0.maskedCorners) = (16, name)
                $0.frameCenterRotation = 90
            }])
            XCTAssertEqual(shown.map { $0 == [255, 255, 255] }, (0 ... corners.count).map { $0 == index })
        }
    }

    func testTheCornersOfATurnedViewAndOfTheCardAroundItStayWhereTheyAreSeen() throws {
        let blue = LoomColor(red: 0, green: 0, blue: 1, alpha: 1)
        let own = try colors([(88, 11), (88, 88), (55, 50), (20, 50)], [{
            $0.frame = CGRect(x: 10, y: 10, width: 80, height: 80)
            let top = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 40))
            top.backgroundColor = blue
            $0.addSubview(top)
            ($0.cornerRadius, $0.maskedCorners, $0.frameCenterRotation) = (20, .layerMaxXMinYCorner, 90)
        }])
        XCTAssertEqual(own.map { isBlue($0.reversed()) }, [true, false, true, false])
        let around = try colors([(88, 11), (88, 88), (55, 50), (55, 12), (20, 50)], [{
            $0.frame = CGRect(x: 10, y: 10, width: 80, height: 80)
            let turned = LoomHostView(frame: CGRect(x: 20, y: 20, width: 80, height: 40))
            (turned.backgroundColor, turned.frameCenterRotation) = (blue, 90)
            $0.addSubview(turned)
            $0.cornerRadius = 20
        }])
        XCTAssertEqual(around.map { isBlue($0.reversed()) }, [false, false, true, true, false])
    }

    func testAChildTakesTheNamedCornersOfTheViewItFills() throws {
        let shown = try colors([(31, 21), (68, 21), (68, 78), (31, 78)], [{
            $0.addSubview(Self.blackView($0.bounds))
            ($0.cornerRadius, $0.maskedCorners) = (16, .layerMinXMinYCorner)
            $0.frameCenterRotation = 90
        }])
        XCTAssertEqual(shown.map { $0 == [255, 255, 255] }, [false, true, false, false])
    }

    func testAChildAtOneEdgeTakesTheCornersItCovers() throws {
        let corners = [(21, 31), (78, 31), (21, 68), (78, 68)]
        for (child, inside) in [(CGRect(x: 0, y: 0, width: 60, height: 20), (50, 31)), (CGRect(x: 0, y: 20, width: 60, height: 20), (50, 68)), (CGRect(x: -5, y: -10, width: 70, height: 60), (50, 31))] {
            let shown = try colors(corners + [inside], [{
                $0.addSubview(Self.blackView(child))
                ($0.cornerRadius, $0.masksToBounds) = (16, true)
            }])
            XCTAssertEqual(shown.map { $0 == [255, 255, 255] }, [true, true, true, true, false], "\(child)")
        }
    }

    func testAChildKeepsItsCornersWhenTheViewAroundItDoesNotClip() throws {
        let shown = try colors([(21, 31), (78, 31), (21, 68), (78, 68)], [{
            $0.addSubview(Self.blackView(CGRect(x: 0, y: 0, width: 60, height: 20)))
            ($0.cornerRadius, $0.masksToBounds) = (16, false)
        }])
        XCTAssertEqual(shown.filter { $0 == [0, 0, 0] }.count, 2, "\(shown)")
    }

    func testATurnedChildLeavesTheNamedCornersOfItsParentWhereTheyAre() throws {
        for degrees in [CGFloat(90), 180, -90] {
            let shown = try colors([(31, 31), (68, 31), (68, 68), (31, 68)], [{
                $0.frame = CGRect(x: 30, y: 30, width: 40, height: 40)
                $0.addSubview(Self.blackView($0.bounds, turn: degrees))
                ($0.cornerRadius, $0.maskedCorners) = (16, .layerMinXMinYCorner)
            }])
            XCTAssertEqual(shown.map { $0 == [255, 255, 255] }, [true, false, false, false])
        }
    }

    func testATurnedViewIsCutToItsListOnTheScreen() throws {
        let shown = try colors([(50, 25), (50, 38), (50, 42), (50, 75)], [{
            $0.backgroundColor = .black
            $0.frameCenterRotation = 90
            $0.viewport = CGRect(x: 0, y: 0, width: 100, height: 40)
        }])
        XCTAssertEqual(shown, [[0, 0, 0], [0, 0, 0], [255, 255, 255], [255, 255, 255]])
    }

    func testAViewShrunkToNothingHidesWhatIsOutsideItsList() throws {
        let shown = try colors([(50, 50)], [{
            let child = LoomHostView(frame: $0.bounds), frames = LoomKeyframes(values: ["scale": [0, 0]], duration: 9, repeatCount: 1, autoreverse: false, delay: 0, timing: .named("linear"))
            (child.backgroundColor, child.viewport) = (.black, .null)
            $0.addSubview(child)
            $0.applyKeyframes(frames, LoomKeyframeMirrorOptions(maximumDuration: 60, maximumRepeats: 1), completion: nil)
        }])
        XCTAssertEqual(shown, [[255, 255, 255]])
    }

    func testABoxAsAMaskCutsAViewAndItsChildren() throws {
        let shown = try colors([(50, 10), (3, 23), (97, 23), (50, 23), (3, 97), (97, 97)], [{
            $0.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
            let mask = SimpleLayer(frame: CGRect(x: 0, y: 20, width: 100, height: 80))
            $0.addSubview(Self.blackView($0.bounds))
            (mask.backgroundColor, mask.cornerRadius, mask.maskedCorners) = (.black, 20, [.layerMinXMinYCorner, .layerMaxXMinYCorner])
            $0.layer?.mask = mask
        }])
        XCTAssertEqual(shown.map { $0 == [0, 0, 0] }, [false, false, false, true, true, true])
    }

    private func slotView(_ source: String) throws -> LoomView {
        let view = try hosted(source, CGRect(x: 0, y: 0, width: 80, height: 200)), slot = Self.blackView()
        view.media = { e, _ in e.style.image == "slot" ? LoomHostedControl(slot) : nil }
        try show(view)
        return view
    }

    func testAttachedMediaDoNotRequestAnotherPicture() throws {
        let view = try slotView("state other = \"before\"\nHStack { Media(\"slot\").frame(width: 30, height: 30) Media(other).frame(width: 30, height: 30) }")
        var requested = Set<String>()
        try XCTUnwrap(view.surface as? Screen).images.host = { name, _ in requested.insert(name); return nil }
        view.runtime.set("other", .string("art"))
        view.updateNow()
        settle()
        XCTAssertEqual(requested.intersection(["slot", "art"]), ["art"])
    }

    private func slotPiece(_ keys: String...) -> [Double] { shown("fill").dropFirst().flatMap { piece in keys.compactMap { piece[$0]?.asDouble } } }

    func testAHostedViewEntersAndLeavesWithItsTransition() throws {
        let view = try slotView("state on = false\nZStack(alignment: .topLeading) { if on { Media(\"slot\").frame(width: 20, height: 40).transition(\"slideRight@40/500/linear|fade/500/linear\") } }.fillWidth().fillHeight()")
        let steps: [(on: Bool, seconds: Double, shown: [Double])] = [(true, 0, [40, 10]), (true, 250, [20, 10]), (true, 251, [0, 10]), (false, 0, [0, 10]), (false, 250, [0, 5]), (false, 251, [])]
        for step in steps {
            view.runtime.set("on", .bool(step.on))
            view.updateNow()
            draw(after: step.seconds)
            XCTAssertEqual(zip(slotPiece("x", "opacity"), [1, 10]).map { ($0 * $1).rounded() }, step.shown)
        }
    }

    func testAHostedViewIsNotCutWhileItMovesWithItsCard() throws {
        let view = try slotView("state top = 0\nZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { Media(\"slot\").frame(width: 20, height: 40) }.frame(width: 40, height: 40).clip().margin(top: top) }.fillWidth().fillHeight()")
        func part() -> [Double] { slotPiece("x", "y", "clipWidth", "clipHeight").map { $0.rounded() } }
        XCTAssertEqual(part(), [0, 0, 20, 40])
        view.runtime.animateNextFlush(500, curve: LoomCurve(kind: .timing("linear"), duration: 500, delay: 0))
        view.runtime.set("top", .int(100))
        view.updateNow()
        for (seconds, top) in [(0.0, 0.0), (300, 60), (201, 100)] {
            draw(after: seconds)
            XCTAssertEqual(part(), [0, top, 20, 40])
        }
    }

    func testAFadeThatStartsAgainLeavesFromTheNewestPicture() throws {
        stopClock()
        let color = try XCTUnwrap(colors([(50, 50)], [{ $0.layer?.contents = self.halves([0, 0, 255, 255], [0, 0, 255, 255]) }, fade(to: [0, 255, 0, 255], 0.15), fade(to: [255, 0, 0, 255], 0.1)]).first)
        XCTAssertEqual(color[0], 0)
        XCTAssertEqual(color[1], 128, accuracy: 40)
        XCTAssertEqual(color[2], 128, accuracy: 40)
    }

    func testThePictureBeforeKeepsItsTintWhileItLeaves() throws {
        stopClock()
        let white: [UInt8] = [255, 255, 255, 255]
        let color = try XCTUnwrap(colors([(50, 50)], [
            {
                $0.layer?.contents = self.halves(white, white)
                $0.layer?.contentsTint = LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)
            },
            {
                $0.layer?.contents = self.halves(white, white)
                $0.layer?.animateContents()
                self.draw()
                Desktop.ahead += 0.05
            },
        ]).first)
        XCTAssertEqual(color, [255, 0, 0])
    }

    func testALayerFadesAndARaisedDocumentKeepsItsPicture() throws {
        stopClock()
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 40, height: 40)), images = [picture(200), picture(100)]
        layer.contents = images[0]
        try show(LoomLayerView(layer))
        layer.contents = images[1]
        layer.animateContents()
        draw(after: 0.1)
        XCTAssertEqual(try XCTUnwrap(shown("leaving").first?["arrival"]?.asDouble), 0.5, accuracy: 0.1)
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        view.contentLayer.zPosition = 1
        view.layer?.contents = images[0]
        try show(view)
        XCTAssertEqual(shown("id").filter { $0["hosts"] == .bool(true) || $0["picture"] != .string("") }.map { $0["hosts"] == .bool(true) }, [false, true])
    }

    func testTurnsOfNestedViewsAddUpOnTheScreen() throws {
        let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100)), video = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20)), corner = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 4))
        (video.backgroundColor, corner.backgroundColor) = (.black, .white)
        video.addSubview(corner)
        page.addSubview(video)
        (video.frameCenterRotation, corner.frameCenterRotation) = (90, 30)
        try show(page)
        XCTAssertEqual(shown("fill").map { $0["turn"] }, [.double(90), .double(120)])
    }

    func testAPictureAndATurnFollowTheScaleAndTheMirrorAroundThem() throws {
        let video = LoomHostView(frame: CGRect(x: 10, y: 20, width: 40, height: 20)), layer = LoomDocumentLayer()
        let host = LoomLayerHost(document: try LoomCompiler.compile("Rect()"), size: CGSize(width: 60, height: 60), trust: .app)
        let image = picture(200)
        video.layer?.contents = image
        video.frameCenterRotation = 90
        host.view.addSubview(video)
        layer.anchorPoint = .zero
        layer.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        layer.host = host
        layer.setAffineTransform(LoomTransform(a: 2, b: 0, c: 0, d: 2, tx: 0, ty: 0))
        let page = LoomLayerView(layer)
        page.masksToBounds = false
        try show(page)
        let scaled = try XCTUnwrap(shown("picture").first)
        XCTAssertEqual([scaled["pictureWidth"], scaled["pictureHeight"], scaled["x"], scaled["y"], scaled["turn"]], [.double(80), .double(40), .double(20), .double(40), .double(90)])
        let slot = LoomHostView(frame: .zero), turned = LoomHostView(frame: CGRect(x: 0, y: 0, width: 20, height: 10))
        turned.backgroundColor = .black
        turned.frameCenterRotation = 30
        slot.addSubview(turned)
        let view = LoomView(document: try LoomCompiler.compile("Media(\"slot\").frame(width: 80, height: 80).scaleX(-1)"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80),
                            media: { _, _ in LoomNativeContainer.wrapping(LoomViewSlot(slot)) }, trust: .app)
        try show(view)
        let mirrored = try XCTUnwrap(shown("fill").first { $0["width"] == .double(20) })
        XCTAssertEqual([mirrored["turn"], mirrored["mirrorX"], mirrored["x"]], [.double(30), .double(-1), .double(60)])
    }

    func testVideoLeavesWithItsPage() throws {
        size = CGSize(width: 100, height: 60)
        let nested = ["subview", "wrapped", "protectedVideo", "protectedView", "hidden", "transparent"]
        for path in ["commands", "raster", "nativeCommands", "nativeRaster", "layer", "hostedLayer", "protected", "hiddenVideo", "hiddenLayer"] + nested {
            let visible = !["hidden", "transparent"].contains(path), protected = ["protected", "hiddenVideo", "hiddenLayer", "protectedVideo", "protectedView"].contains(path)
            let background = ["raster", "nativeRaster"].contains(path) ? #"Rect().gradient(colors: ["accent", "card"])"# : "Rect().fill(.white)"
            let source = """
            state next = false
            ZStack { ZStack {
                if next { Rect().fill(.blue) } else { ZStack {
                    \(background)
                    Media("video").frame(width: 100, height: 60).playback(["clock": false])\(path == "protected" ? ".preventsCapture()" : "")
                    Rect().fill(.black).frame(width: 4, height: 4).aboveNatives()
                }.clip() }
            }.contentTransition("pushFromRight").id("swap") }.frame(width: 100, height: 60)\(["layer", "hostedLayer"].contains(path) ? ".opacity(0.9)" : "")
            """
            for steps in 1...3 {
                let video = LoomEffects.videoLayer(), view = try hosted(source)
                weak var player: AnyObject?
                func track<T: AnyObject>(_ item: T) -> T { player = item; return item }
                video.contents = picture(50)
                video.preventsCapture = ["hiddenVideo", "hiddenLayer", "protectedVideo"].contains(path)
                if ["commands", "raster", "hostedLayer", "hiddenLayer"].contains(path) {
                    view.hostedLayers = { _ in track(LoomHostedArtwork(video)) }
                } else {
                    let host = LoomHostView(frame: view.bounds)
                    video.frame = view.bounds
                    if nested.contains(path) {
                        let parent = path == "subview" ? host : LoomHostView(frame: view.bounds)
                        if parent !== host { host.addSubview(parent) }
                        host.backgroundColor = .white
                        parent.preventsCapture = path == "protectedView"
                        (parent.isHidden, parent.alphaValue) = (path == "hidden", path == "transparent" ? 0 : 1)
                        parent.addSubview(LoomLayerView(video))
                    } else {
                        let surface = SimpleLayer(frame: view.bounds)
                        surface.addSublayer(video)
                        host.layer?.addSublayer(surface)
                    }
                    view.media = { _, _ in track(LoomViewSlot(host)) }
                }
                try show(view)
                let swap = try XCTUnwrap((view.element(id: "swap")?.renderObject as? Look)?.children)
                let shot = try captureData(size, frame: { _ in self.draw() }) { step in
                    guard step < steps else { return false }
                    if step == 0 { video.contents = self.picture(210) }
                    if step == 1 {
                        XCTAssertNotNil(player)
                        XCTAssertEqual(swap.range == nil, ["layer", "hostedLayer", "protected"].contains(path), path)
                        view.runtime.set("next", .bool(true))
                        view.updateNow()
                        XCTAssertNil(player, path)
                        if nested.contains(path) {
                            XCTAssertEqual(swap.range == nil, visible, path)
                            XCTAssertEqual(swap.videos.isEmpty, protected || !visible, path)
                        }
                    }
                    Desktop.ahead += 0.06
                    return true
                }
                let pixel = try XCTUnwrap(TestPNG.decode(shot)).rgb(20, 30)
                XCTAssertEqual(pixel.r - pixel.g > 160, visible && (steps == 1 || !protected), "\(path) \(steps) \(pixel)")
            }
        }
    }

    func testAProtectedVideoOfADocumentIsNotInItsSnapshot() throws {
        for (protection, isProtected) in [("", false), (".preventsCapture()", true)] {
            let page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 60)), slot = LoomHostView(frame: .zero), video = LoomEffects.videoLayer()
            page.backgroundColor = .white
            slot.backgroundColor = LoomColor(red: 0, green: 0, blue: 1, alpha: 1)
            video.contents = LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: (0..<4).flatMap { _ in [0, 255, 0, 255] as [UInt8] })
            let source = "HStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 20, height: 60) Media(\"view\").frame(width: 30, height: 60)\(protection) Media(\"layer\").frame(width: 30, height: 60)\(protection) }"
            let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: page.bounds, media: { element, _ in element.style.image == "view" ? LoomViewSlot(slot) : nil },
                                layers: { $0.style.image == "layer" ? LoomHostedArtwork(video) : nil }, trust: .app, rendersInitially: false)
            view.hostedLayerFilter = { $0.style.image == "layer" }
            view.backgroundToken = "clear"
            page.addSubview(view)
            try show(page)
            let anchor = try XCTUnwrap(InteractionContentAnchor(region: { .init(view: page, rect: page.bounds) }).resolve()), image = try XCTUnwrap(anchor.transitionImage()?.cgImage)
            let shown = [10, 35, 65].map { x in Array(image.pixels[30 * image.bytesPerRow + x * 4 ..< 30 * image.bytesPerRow + x * 4 + 4]) }
            let white: [UInt8] = [255, 255, 255, 255]
            XCTAssertEqual(shown, [[0, 0, 255, 255]] + (isProtected ? [white, white] : [[255, 0, 0, 255], [0, 255, 0, 255]]))
        }
    }

    func testAnOverlayCountsTheDrawnFramesOfItsShader() throws {
        XCTAssertTrue(LoomShaders.isAvailable)
        let document = try LoomCompiler.compile("""
        state on = true
        Rect().fill(.accent).frame(width: 40, height: 40).layerEffect(on ? "scatter" : null, [4], [0.5], [1, 0], [40], null, [0.2, 0.3], animated: true, clock: ["since": 1000000000000.0]).id("effect")
        """)
        let host = LoomLayerHost(document: document, size: CGSize(width: 40, height: 40), trust: .app), page = LoomHostView(frame: CGRect(x: 30, y: 20, width: 100, height: 100)), below = LoomHostView(frame: page.bounds)
        below.backgroundColor = .white
        page.addSubview(below)
        try XCTUnwrap(page.layer).addSublayer(host.layer)
        XCTAssertEqual(host.shownShaderFrames(id: "effect"), 0)
        try show(page)
        guard case let .list(views)? = stage.screen.runtime.value(of: "views"), let top = views.last?.fields else { return XCTFail() }
        XCTAssertEqual(top["hosts"], .bool(true))
        XCTAssertEqual(top["x"], .double(30))
        XCTAssertEqual(top["y"], .double(20))
        let before = host.shownShaderFrames(id: "effect")
        XCTAssertGreaterThan(before, 0)
        draw()
        XCTAssertEqual(host.shownShaderFrames(id: "effect"), before + 1)
        XCTAssertEqual(host.shownShaderFrames(id: "missing"), 0)
        host.layer.removeFromSuperlayer()
        draw()
        XCTAssertFalse(stage.screen.nestedScreens.contains { $0 === host.view.surface })
    }

    private final class Sticker: LoomOverlayEffect, LoomNativeContentProvider {
        let nativeContent: LoomHostLayer = SimpleLayer()
        init() { layer.contents = LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: [UInt8](repeating: 255, count: 16)) }
        func play(finished: @escaping () -> Void) {}
    }

    func testTabsThatDoNotFitKeepAHorizontalSwipe() throws {
        let source = "Segments(titles: [\"Posts\", \"Media\", \"Files\", \"Links\", \"Voice\", \"Music\", \"Groups\"], selected: 0, fit: true).id(\"tabs\")"
        for (width, owns) in [(CGFloat(200), true), (900, false)] {
            let view = try shownView(source, CGRect(x: 10, y: 20, width: width, height: 40), context: LoomUIContext(theme: .light, localize: { $0 }))
            let tabs = view.rect(of: try XCTUnwrap(view.element(id: "tabs")))
            func holds(_ y: CGFloat) -> Bool { view.ownsHorizontalSwipe(atWindowPoint: view.convert(CGPoint(x: tabs.midX, y: y), to: nil), edgeZone: { _ in 0 }) }
            XCTAssertEqual(holds(tabs.midY), owns)
            XCTAssertFalse(holds(tabs.maxY + 1))
        }
    }

    func testAnEffectOfTheHostIsDrawnOverItsDocument() throws {
        let source = """
        import effects
        on go() { effects.play("burst", "row", ["size": 20]) }
        ZStack(alignment: .topLeading) { Rect().frame(width: 40, height: 40).offset(x: 10, y: 30).onTap { effects.play("burst", "row", ["size": 20]) }.id("row") }.frame(width: 100, height: 100, alignment: .topLeading)
        """
        let view = try shownView(source, CGRect(x: 100, y: 200, width: 100, height: 100), context: LoomUIContext(theme: .light, localize: { $0 }))
        view.overlayEffects = { _, _ in Sticker() }
        try click("row", in: view)
        let drawn = shown("picture")
        XCTAssertEqual(drawn.count, 1)
        XCTAssertEqual(drawn.first?["x"], .double(120))
        XCTAssertEqual(drawn.first?["y"], .double(240))
        XCTAssertEqual((view.surface as? Screen)?.overlayEffects.count, 0)
        view.contentLayer.zPosition = 1
        draw()
        XCTAssertEqual(shown("id").last?["picture"], drawn.first?["picture"])
        view.overlayEffects = nil
        (view.surface as? Screen)?.painter.art = { _, _, _ in true }
        XCTAssertTrue(view.handle("go"))
        draw()
        XCTAssertEqual((view.surface as? Screen)?.overlayEffects.count, 1)
    }

    private final class Pictures: LoomImageSource {
        var asked: [String] = []
        var deliver: ((LoomPixelImage?, Bool) -> Void)?
        func handles(_ name: String) -> Bool { name.hasPrefix("peer:") }
        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            asked.append("\(name) \(Int(size.width))")
            deliver = update
            return LoomImageRequest {}
        }
    }

    func testAHostedDocumentStillScrollsAndPlaysEffectsWithNewLibraries() throws {
        let source = """
        import effects
        import scroll
        on down() { scroll.toOffset("list", 120, false) }
        on up() { scroll.toOffset("list", 0, false) }
        on burst() { effects.play("burst", "row", ["size": 20]) }
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 40, height: 40).id("row"); Rect().frame(width: 40, height: 400) } }.frame(width: 100, height: 100).id("list")
        """
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 100, height: 100), context: context)
        let screen = try XCTUnwrap(view.surface as? Screen), list = try XCTUnwrap(view.element(id: "list"))
        screen.painter.art = { _, _, _ in true }
        func run(_ name: String) {
            XCTAssertTrue(view.handle(name))
            draw()
        }
        run("burst")
        let changes: [() -> Void] = [{ view.install(libraries: LoomLibraries().merged(with: .standard)) }, { view.update(context: context) }]
        for (count, change) in changes.enumerated() {
            change()
            run("down")
            XCTAssertEqual(list.scrollOffset.y, 120)
            run("up")
            XCTAssertEqual(list.scrollOffset.y, 0)
            run("burst")
            XCTAssertEqual(screen.overlayEffects.count, count + 2, "the effects that play go on")
        }
    }

    func testAHostedDocumentGetsPicturesFromItsHostOnce() throws {
        let pictures = Pictures()
        let view = LoomView(document: try LoomCompiler.compile("Rect().frame(width: 40, height: 40)"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 40, height: 40), images: pictures, trust: .app)
        try show(view)
        let surface = try XCTUnwrap(view.surface as? Screen), size = CGSize(width: 20, height: 20)
        XCTAssertNil(surface.images.host?("other", size))
        XCTAssertNil(surface.images.host?("peer:1", size))
        XCTAssertNil(surface.images.host?("peer:1", size))
        XCTAssertEqual(pictures.asked, ["peer:1 20"])
        pictures.deliver?(LoomPixelImage.made(width: 1, height: 1, bytesPerRow: 4, pixels: [1, 2, 3, 255]), false)
        XCTAssertNotNil(surface.images.host?("peer:1", size))
        for _ in 0..<121 { stage.arrange(in: self.size, scale: 1, time: 0) }
        XCTAssertNil(surface.images.host?("peer:1", size))
        XCTAssertEqual(pictures.asked.count, 2)
    }

    func testAnEditorOfAViewTakesKeysTextCompositionsAndPresses() throws {
        let view = try shownView("state name = \"\"\nTextField(text: $name).fillWidth().frame(height: 40).id(\"field\")", CGRect(x: 20, y: 60, width: 200, height: 100))
        let (plain, editor) = try plainEditor(at: 200, text: nil)
        XCTAssertFalse(stage.isTyping)
        XCTAssertTrue(view.focusField(id: "field"))
        settle()
        XCTAssertTrue(stage.screen.editing)
        for kind: UInt32 in 1...2 { mouse(kind, 60, 220, 0, 1, 0) }
        settle()
        XCTAssertFalse(stage.screen.editing)
        XCTAssertTrue(stage.isTyping)
        let session = Screen.nextSession() - 1
        XCTAssertFalse(stage.takesText(0, session: session + 1, range: nil, text: "x", selected: nil))
        XCTAssertTrue(stage.takesText(0, session: session, range: nil, text: "one two", selected: nil))
        XCTAssertTrue(stage.takesText(1, session: session, range: nil, text: "ni", selected: 2..<2))
        draw()
        XCTAssertEqual(editor.markedRange, NSRange(location: 7, length: 2))
        XCTAssertEqual(stage.caret(session, 9..<9), plain.convert(editor.caretRect(at: 9), to: nil))
        XCTAssertTrue(stage.takesText(0, session: session, range: nil, text: "", selected: nil))
        XCTAssertEqual(editor.string, "one two")
        try press("backspace")
        try press("enter")
        XCTAssertEqual(editor.string, "one tw\n")
        try press("a", 2 | 16)
        try press("c", 2 | 16)
        XCTAssertEqual(copied, ["one tw\n"])
        XCTAssertTrue(stage.takesText(4, session: session, range: nil, text: "one two", selected: nil))
        func point(_ index: Int) -> CGPoint {
            let caret = plain.convert(editor.caretRect(at: index), to: nil)
            return CGPoint(x: caret.minX, y: caret.midY)
        }
        mouse(1, Float(point(4).x), Float(point(4).y), 0, 1, 0)
        mouse(0, Float(point(7).x), Float(point(7).y), 1, 1, 0)
        mouse(4, 0, 0, 0, 0, 0)
        XCTAssertEqual(editor.selection, NSRange(location: 4, length: 3))
        XCTAssertFalse(window.isPressingText)
        XCTAssertEqual(stage.index(session, point(3)), 3)
        XCTAssertEqual(stage.fieldFrame(session), plain.convert(plain.bounds, to: nil))
        XCTAssertNil(stage.fieldFrame(session + 1))
        XCTAssertTrue(stage.publishText(on: stage.screen))
        window.makeFirstResponder(nil)
        settle()
        XCTAssertFalse(stage.isTyping)
        XCTAssertFalse(stage.publishText(on: stage.screen))
        XCTAssertNil(stage.caret(session))
    }

    private func hostedEditor(_ frame: CGRect, text: String? = nil) throws -> (LoomView, LoomTypesetEditor) {
        let view = try hosted("Rect().fillWidth().fillHeight()", frame), editor = LoomTypesetEditor()
        editor.caretBlinkInterval = 0
        editor.attach(to: view)
        addTeardownBlock { editor.detach() }
        if let text { editor.setAttributedText(NSAttributedString(string: text, attributes: editor.typingAttributes)) }
        return (view, editor)
    }

    private var copied: [String] = []
    private func plainEditor(at y: Double, text: String? = "one two") throws -> (view: LoomView, editor: LoomTypesetEditor) {
        prepareDesktopText()
        let (view, editor) = try hostedEditor(CGRect(x: 20, y: y, width: 200, height: 100), text: text)
        if let window { window.root.addSubview(view) } else { try openWindow("Loom", with: view) }
        hold(Screen.copy, { [unowned self] in copied.append($0); return true }) { Screen.copy = $0 }
        settle()
        return (view, editor)
    }

    private func typedEditor() throws -> (editor: LoomTypesetEditor, session: UInt32) {
        let (view, editor) = try plainEditor(at: 200, text: nil)
        window.makeFirstResponder(view)
        settle()
        return (editor, Screen.nextSession() - 1)
    }

    private func typeWhileOpening(_ text: String, draft: String = "", enter: Bool = false, opened: Bool, clicks: Int = 1) throws -> [String] {
        let old = try typedEditor().editor, (page, new) = try hostedEditor(CGRect(x: 20, y: 60, width: 200, height: 100))
        window.root.addSubview(page)
        old.setAttributedText(NSAttributedString(string: draft, attributes: old.typingAttributes))
        old.select(NSRange(location: draft.utf16.count, length: 0))
        settle()
        var holds: [LoomTypingHold] = []
        for letter in text {
            if holds.count < clicks { holds.append(LoomTypingHold()) }
            typeText(0, session: Screen.nextSession() - 1, text: String(letter))
        }
        if enter { key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "enter"))), 0) }
        XCTAssertEqual([old.string, new.string], [draft, ""])
        if clicks > 1 { holds[0].end(opened: false) }
        XCTAssertEqual([old.string, new.string], [draft, ""])
        if opened { window.makeFirstResponder(page) }
        holds.last?.end(opened: opened)
        return [old.string, new.string]
    }

    func testLettersAndEnterTypedWhileAChatOpensGoToThatChatInOrder() throws {
        XCTAssertEqual(try typeWhileOpening("abc", enter: true, opened: true), ["", "abc\n"])
    }

    func testADraftStaysAsItIsWhenEnterIsTypedWhileAnotherChatOpens() throws {
        XCTAssertEqual(try typeWhileOpening("x", draft: "q", enter: true, opened: true), ["q", "x\n"])
    }

    func testAChatThatDoesNotOpenLeavesTheLettersAndDropsEnter() throws {
        XCTAssertEqual(try typeWhileOpening("ab", draft: "q", enter: true, opened: false), ["qab", ""])
    }

    func testTheLastOfTwoChatsClickedInARowGetsTheLetters() throws {
        XCTAssertEqual(try typeWhileOpening("abc", opened: true, clicks: 2), ["", "abc"])
    }

    func testAnOpeningThatNeverEndsGivesTheKeysBackAndACompositionNeverWaits() throws {
        let typed = try typedEditor(), hold = LoomTypingHold(limit: 0.05)
        typeText(0, session: typed.session, text: "ab")
        XCTAssertEqual(typed.editor.string, "")
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.2))
        XCTAssertEqual(typed.editor.string, "ab")
        let next = LoomTypingHold()
        typeText(1, session: typed.session, text: "ni")
        settle()
        typeText(0, session: typed.session, text: "你")
        XCTAssertEqual(typed.editor.string, "ab你")
        withExtendedLifetime(hold) { next.end(opened: false) }
    }

    func testACompositionThatTheProgramEndsStartsANewInputSession() throws {
        var (editor, session) = try typedEditor()
        for (kind, text) in [(UInt32(1), "ni"), (1, "nih"), (0, "one "), (1, "hao"), (1, ""), (1, "ma")] {
            XCTAssertTrue(stage.takesText(kind, session: session, range: nil, text: text, selected: nil), text)
            settle()
        }
        XCTAssertEqual(editor.string, "one ma")
        editor.setAttributedText(NSAttributedString(string: "draft", attributes: editor.typingAttributes))
        settle()
        XCTAssertFalse(stage.takesText(1, session: session, range: nil, text: "mao", selected: nil))
        XCTAssertEqual(editor.string, "draft")
        session = Screen.nextSession() - 1
        XCTAssertTrue(stage.publishText(on: stage.screen))
        for text in [" two", "!"] { XCTAssertTrue(stage.takesText(0, session: session, range: nil, text: text, selected: nil), text); settle() }
        XCTAssertEqual(editor.string, "draft two!")
    }

    func testWhatTheInputMethodTypesIsPublishedBeforeTheNextFrame() throws {
        let (editor, session) = try typedEditor()
        var published: [String] = []
        stage.onFieldSync = { published.append("\($0.string) \($0.markedRange.length)") }
        XCTAssertTrue(stage.takesText(1, session: session, range: nil, text: "ni hao", selected: nil))
        XCTAssertTrue(stage.takesText(0, session: session, range: nil, text: "你好", selected: nil))
        XCTAssertEqual(published, ["ni hao 6", "你好 0"])
        XCTAssertEqual(editor.string, "你好")
    }

    func testAnEditorAndSelectedTextShareThePressesAndTheKeys() throws {
        let words = try shownView(#"VStack(spacing: 0) { Text("plain words").id("words").selectable() }"#, CGRect(x: 20, y: 60, width: 200, height: 100))
        let (plain, editor) = try plainEditor(at: 200)
        for kind: UInt32 in 1...2 { mouse(kind, 60, 220, 0, 1, 0) }
        settle()
        XCTAssertTrue(stage.isTyping)
        editor.select(NSRange(location: 0, length: 3))
        let place = words.convert(words.rect(of: try XCTUnwrap(words.element(id: "words"))), to: nil)
        mouse(1, Float(place.minX + 1), Float(place.midY), 0, 1, 0)
        XCTAssertTrue(stage.isTyping)
        mouse(0, Float(place.maxX - 1), 220, 1, 1, 0)
        XCTAssertEqual(words.selectedText, "plain words")
        XCTAssertFalse(stage.isTyping)
        mouse(2, Float(place.maxX - 1), 220, 0, 1, 0)
        mouse(0, Float(place.minX + 1), 220, 0, 1, 0)
        XCTAssertEqual(words.selectedText, "plain words")
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 3))
        try press("c", 2 | 16)
        XCTAssertEqual(copied, ["plain words"])
        window.router.setResponder(with: self, priority: .low) { plain }
        var commands: [String] = []
        editor.commandHandler = { command, _ in
            commands.append(command)
            return command == "paste:" || command == "pasteAsPlainText:"
        }
        for (hidden, editable, available) in [(false, true, false), (true, true, true), (false, false, true), (false, true, true)] {
            (plain.isHidden, editor.isEditable) = (hidden, editable)
            stage.hasPasteContent = { available }
            XCTAssertEqual(stage.takesPaste(), available && editable && !hidden)
            XCTAssertEqual(window.focusTarget === plain, available && editable && !hidden)
        }
        window.makeFirstResponder(words)
        XCTAssertTrue(stage.takesPaste(plain: true))
        XCTAssertTrue(window.focusTarget === plain)
        XCTAssertEqual(commands, ["paste:", "pasteAsPlainText:"])
        settle()
        try press("c", 2 | 16)
        XCTAssertEqual(copied, ["plain words", "one"])
        words.setTextSelection(words.element(id: "words"), NSRange(location: 0, length: 5))
        mouse(1, Float(place.midX), Float(place.midY), 1, 1, 0)
        XCTAssertTrue(stage.screen.showsMenu)
        try press("right")
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 3))
        try press("escape")
        XCTAssertFalse(stage.screen.showsMenu)
        try press("right")
        XCTAssertEqual(editor.selection, NSRange(location: 3, length: 0))
    }

    func testAHostedTextKeepsTheLayoutOfItsHost() throws {
        let registry = LoomHostText(limit: 1, keepsTextForRegistration: true), font = LoomFont.systemFont(ofSize: 10)
        hold(LoomTextShapers.current, LoomEstimatedTextShaper()) { LoomTextShapers.current = $0 }
        var revealed = 0
        let label = LoomCoreTextBackend.Label("open the secret", font: font, color: .black), line = try XCTUnwrap(label.layout(width: 1000))
        let layout = try XCTUnwrap(label.hostLayout(lines: line.lines, origins: line.origins, size: CGSize(width: 90, height: 33), lineHeight: line.lineHeight, paletteIdentity: 0,
                                                    fills: [(CGRect(x: 0, y: 0, width: 5, height: 5), .black)], spoilers: [(NSRange(location: 9, length: 6), CGRect(x: 50, y: 0, width: 40, height: 33))],
                                                    onSpoilerReveal: { revealed += 1 }))
            .withLinks([(NSRange(location: 0, length: 4), "loom:open")], paletteIdentity: 0).withFixedColors()
        func spans() -> Value { LoomHostText.spans(id: "label", generation: registry.register("label", layout), text: "open the secret") }
        let source = "state text = nil\nVStack { Text(spans: text).id(\"label\") }"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 200, height: 100), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans()], hostTextRegistry: registry)
        let element = try XCTUnwrap(view.element(id: "label")), screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertEqual(element.frame.size, CGSize(width: 90, height: 33))
        let text = try XCTUnwrap(screen.type.hosted(element))
        XCTAssertEqual(text.steps.map { step -> String in
            if case let .letters(piece) = step { return piece.span.text }
            return "fill"
        }, ["open the ", "fill"])
        XCTAssertEqual(screen.type.links(element).map(\.target), ["loom:open"])
        XCTAssertEqual(screen.type.marks(element, at: CGPoint(x: 3, y: 6), slop: 2).compactMap(\.link), ["loom:open"])
        XCTAssertEqual(screen.type.marks(element, at: CGPoint(x: 60, y: 6)).map(\.spoiler), [true])
        screen.click(view.rect(of: element).offsetBy(dx: 60, dy: 6).origin)
        XCTAssertEqual(revealed, 1)
        XCTAssertEqual(screen.type.marks(element, at: CGPoint(x: 60, y: 6)).map(\.spoiler), [])
        XCTAssertEqual(screen.type.hosted(element)?.steps.count, 2)
        registry.removeAll()
        XCTAssertNil(screen.type.hosted(element))
        let stranger = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans()],
                                frame: CGRect(x: 0, y: 0, width: 200, height: 100), hostTextRegistry: registry)
        XCTAssertNil(stranger.hostText(spans()))
    }

    private var textEvents: [String] = []
    private let actionText = #"VStack { Text(spans: text).id("hosted").onTextAction { emit("text", phase, id, payload) } }"#

    private func showText(_ text: String, links: [(NSRange, String)] = [], actions: [LoomHostTextAction] = [],
                          in source: String = #"VStack { Text(spans: text).id("hosted") }.onLink { emit("open", url) }"#) throws -> (LoomView, Element, Screen) {
        prepareDesktopText()
        let registry = LoomHostText(limit: 1, keepsTextForRegistration: true), label = LoomCoreTextBackend.Label(text, font: .systemFont(ofSize: 20), color: .black)
        let layout = try XCTUnwrap(label.layout(width: 1000)).withLinks(links, paletteIdentity: 0).withActions(actions).withFixedColors()
        let spans = LoomHostText.spans(id: "label", generation: registry.register("label", layout), text: text)
        let view = try shownView("state text = nil\n" + source, initialState: ["text": spans], hostTextRegistry: registry)
        view.onEmit = { [unowned self] in textEvents.append(([$0] + $1.map(\.text)).joined(separator: " ")) }
        return (view, try XCTUnwrap(view.element(id: "hosted")), try XCTUnwrap(view.surface as? Screen))
    }

    func testAHostSelectsTextAndDecidesWhatIsCopied() throws {
        let source = #"VStack(spacing: 0) { Text(spans: text).id("hosted").selectable() Text("plain words").id("plain").selectable() Text("fixed").id("fixed") }"#
        let (view, hosted, screen) = try showText("caf\u{e9} \u{1F600} open it", links: [(NSRange(location: 8, length: 4), "loom:open")], in: source)
        let plain = try XCTUnwrap(view.element(id: "plain"))
        view.setTextSelection(hosted, NSRange(location: 5, length: 2))
        XCTAssertEqual(view.selectedTextRange, NSRange(location: 5, length: 2))
        XCTAssertEqual(view.selectedText, "\u{1F600}")
        XCTAssertTrue(view.hasTextSelection(in: hosted))
        view.setTextSelection(hosted, NSRange(location: 5, length: 40))
        XCTAssertEqual(view.selectedText, "\u{1F600}")
        view.setTextSelection(plain, NSRange(location: 6, length: 5))
        XCTAssertEqual(view.selectedText, "words")
        XCTAssertFalse(view.hasTextSelection(in: hosted))
        view.clearTextSelection(in: hosted)
        XCTAssertEqual(view.selectedText, "words")
        view.clearTextSelection()
        XCTAssertNil(view.selectedTextRange)

        let place = view.rect(of: hosted), link = try XCTUnwrap(screen.type.links(hosted).first).frame
        let middle = CGPoint(x: place.minX + link.midX, y: place.minY + link.midY)
        XCTAssertNil(view.nativeParagraphLink(at: middle))
        view.nativeParagraphText = LoomCoreTextBackend.Label("caf\u{e9} \u{1F600} open it", font: LoomFont.systemFont(ofSize: 20), color: .black)
        XCTAssertEqual(view.nativeParagraphLink(at: middle)?.target, "loom:open")
        XCTAssertEqual(try XCTUnwrap(view.nativeParagraphLink(at: middle)).frame.midX, middle.x, accuracy: 0.5)
        XCTAssertEqual(view.nativeParagraphWordRange(at: middle), NSRange(location: 8, length: 4))
        screen.click(CGPoint(x: place.maxX - 3, y: place.midY), clicks: 2)
        XCTAssertEqual(view.selectedText, "it")

        var copied: [String] = []
        view.copyText = { copied.append($0); return true }
        screen.key("c", modifiers: 4)
        XCTAssertEqual(copied, ["it"])
        var permits = true
        view.permitsTextSelection = { permits }
        permits = false
        XCTAssertNil(view.selectedText)
        view.setTextSelection(plain, NSRange(location: 0, length: 5))
        permits = true
        XCTAssertEqual(view.selectedText, "it")
        view.permitsTextSelection = { false }
        view.permitsTextSelection = nil
        XCTAssertNil(view.selectedText)
    }

    func testALinkThatMixesDirectionsOpensUnderItsOwnWordsAlone() throws {
        let source = #"VStack { Text(spans: text).id("hosted").selectable() }.onLink { emit("open", url) }"#
        let (view, hosted, screen) = try showText("we met דוד ורות today", links: [(NSRange(location: 0, length: 10), "loom:open")], in: source)
        view.setTextSelection(hosted, NSRange(location: 0, length: 9))
        let text = screen.type.selectable(hosted), selection = try XCTUnwrap(screen.painter.selection)
        XCTAssertTrue(text is HostedText.Placed)
        XCTAssertEqual(view.selectedText, "we met דו")
        XCTAssertEqual(text.selectionRects(selection.range), text.selectionRects(0..<7) + text.selectionRects(7..<11))
        view.clearTextSelection()
        for word in ["met", "ורות", "דוד"] {
            press(try self.word(word, of: hosted, in: view))
            XCTAssertEqual(textEvents, word == "ורות" ? [] : ["open loom:open"], word)
            textEvents = []
        }
    }

    func testAHostReadsItsTextLinksAndOpensThem() throws {
        let links = [(NSRange(location: 5, length: 3), "loom:one"), (NSRange(location: 13, length: 3), "loom:two")]
        let (view, hosted, screen) = try showText("read one and two now", links: links)
        let nodes = screen.accessNodes(), place = view.rect(of: hosted)
        XCTAssertEqual(nodes.map(\.role), [.text, .link, .link])
        XCTAssertEqual(nodes.map(\.label), ["read one and two now", "one", "two"])
        XCTAssertEqual(nodes.map(\.link), [nil, "loom:one", "loom:two"])
        XCTAssertEqual(nodes[0].frame, place)
        for (node, link) in zip(nodes.dropFirst(), screen.type.links(hosted)) {
            XCTAssertEqual(node.frame.midX, place.minX + link.frame.midX, accuracy: 0.01)
            XCTAssertEqual(node.frame.width, link.frame.width, accuracy: 0.01)
            XCTAssertTrue(place.insetBy(dx: -1, dy: -1).contains(node.frame))
        }
        XCTAssertLessThan(nodes[1].frame.maxX, nodes[2].frame.minX)
        screen.perform(nodes[1], .press, value: .nan, text: "")
        screen.perform(nodes[2], .press, value: .nan, text: "")
        XCTAssertEqual(textEvents, ["open loom:one", "open loom:two"])
    }

    func testAHostedTextThatIsOneLinkIsReadAsALink() throws {
        let (_, _, screen) = try showText("open it", links: [(NSRange(location: 0, length: 7), "loom:one")])
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.role), [.link])
        XCTAssertEqual(nodes.map(\.label), ["open it"])
        screen.perform(try XCTUnwrap(nodes.first), .press, value: .nan, text: "")
        XCTAssertEqual(textEvents, ["open loom:one"])
    }

    private func withNewDocument(_ set: (LoomView) -> Void) throws -> (view: LoomView, label: Element) {
        let source = "Text(\"words\").selectable().id(\"label\")"
        let view = try shownView(source)
        set(view)
        view.update(context: context(.standard), document: try LoomCompiler.compile("state next = 1\n" + source))
        settle()
        return (view, try XCTUnwrap(view.element(id: "label")))
    }

    func testAHostStillForbidsSelectingTextAfterItsDocumentChanges() throws {
        let (view, label) = try withNewDocument { $0.permitsTextSelection = { false } }
        view.setTextSelection(label, NSRange(location: 0, length: 5))
        view.permitsTextSelection = nil
        XCTAssertNil(view.selectedText)
        view.setTextSelection(label, NSRange(location: 0, length: 5))
        XCTAssertEqual(view.selectedText, "words")
    }

    func testAHostStillColorsTheSelectionAfterItsDocumentChanges() throws {
        GlassHost.capturing = true
        defer { GlassHost.capturing = false }
        var asked: [String] = []
        let (view, label) = try withNewDocument {
            $0.textSelectionColor = { element in
                asked.append(element.style.id)
                return nil
            }
        }
        XCTAssertEqual(asked, [])
        view.setTextSelection(label, NSRange(location: 0, length: 5))
        _ = view.snapshotImage(scale: 1)
        XCTAssertEqual(Set(asked), ["label"])
    }

    func testAHostStillChoosesThePointerAfterItsDocumentChanges() throws {
        var asked: [CGPoint] = []
        let view = try withNewDocument {
            $0.setPointerCursor { point in
                asked.append(point)
                return "pointingHand"
            }
        }.view
        asked = []
        let point = view.convert(CGPoint(x: 300, y: 500), to: nil)
        mouse(0, Float(point.x), Float(point.y), 0, 1, 0)
        draw(after: 0.5)
        XCTAssertEqual(Set(asked.map(\.x)), [300])
    }

    func testRowsTheHostChangesMoveToTheirPlaces() throws {
        let source = "state rows = [1, 2, 3]\nVStack(spacing: 0) { for row in rows key row { Rect().fill(\"#ff0000\").frame(width: 40, height: 20).id(\"row-\\(row)\") } }"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 40, height: 60))
        let screen = try XCTUnwrap(view.surface as? Screen), policy = LoomRowMotionPolicy(document: try LoomCompiler.compile("""
        meta duration = 0.4
        meta curve = "linear"
        state entryDirectives = map(range(128), n => (floor(n / 4) % 2 == 1 ? 1 : 0) + (floor(n / 32) % 2 == 1 ? 4 : 0))
        Spacer()
        """))
        XCTAssertEqual(policy.duration, 0.4)
        let start = screen.clock.now + 1
        for clock in [screen.clock, stage.screen.clock] { clock.uptime = { 0 } }
        stage.screen.frame(size, scale: 1, time: start)
        let motion = LoomRowMotion(policy: policy)
        func rows() -> [AnyHashable: Element] { Dictionary(uniqueKeysWithValues: (1...4).compactMap { row in view.element(id: "row-\(row)").map { (AnyHashable(row), $0) } }) }
        motion.begin(view: view, removing: [2], rows: rows)
        XCTAssertTrue(motion.isActive)
        view.runtime.set("rows", .list([.int(4), .int(1), .int(3)]))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [4], fadeOut: [2]), view: view, rows: rows)
        XCTAssertFalse(motion.isActive)
        func top(_ row: Int) throws -> CGFloat { screen.shownFrame(of: try XCTUnwrap(view.element(id: "row-\(row)"))).frame.minY }
        func arrange(_ time: Double) { stage.screen.frame(size, scale: 1, time: start + time) }
        arrange(0)
        XCTAssertEqual([try top(1), try top(3), try top(4)], [0, 40, 0])
        XCTAssertFalse(screen.painter.rowMoves.isEmpty)
        arrange(0.2)
        XCTAssertEqual(try top(1), 10, accuracy: 0.5)
        XCTAssertEqual(screen.painter.rowMoves.pose(of: try XCTUnwrap(view.element(id: "row-4")), at: screen.clock.now)?.opacity ?? 0, 0.6, accuracy: 0.3)
        motion.begin(view: view, rows: rows)
        view.runtime.set("rows", .list([.int(1), .int(3)]))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true), view: view, rows: rows)
        XCTAssertEqual(try top(1), 10, accuracy: 0.5)
        arrange(0.7)
        arrange(0.8)
        XCTAssertEqual([try top(1), try top(3)], [10, 30])
        XCTAssertTrue(screen.painter.rowMoves.isEmpty)
    }

    func testAPictureOfTheHostFliesToItsPlace() throws {
        let source = "state shown = false\nVStack(spacing: 0) { if shown { Rect().frame(width: 40, height: 40).flightTarget(\"photo\", hold: 0.2).id(\"photo\") } }"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 100, height: 100))
        let window = try XCTUnwrap(view.window), layer = SimpleLayer()
        let image = try XCTUnwrap(LoomBitmap.image([UInt8](repeating: 255, count: 16), width: 2, height: 2, bytesPerRow: 8, space: LoomRasterSpace.sRGB))
        XCTAssertFalse(LoomFlights.launch(LoomFlightLaunch(id: "photo", frame: .zero), in: window))
        XCTAssertTrue(LoomFlights.launch(LoomFlightLaunch(id: "photo", frame: CGRect(x: 50, y: 50, width: 20, height: 20), snapshot: image, conceals: layer), in: window))
        XCTAssertTrue(LoomFlights.isPending("photo", in: window))
        XCTAssertTrue(layer.isHidden)
        LoomFlights.cancel("photo", in: window, animated: false)
        XCTAssertFalse(LoomFlights.isActive("photo", in: window))
        XCTAssertFalse(layer.isHidden)
    }

    func testRapidTextLaunchesKeepTheFirstRowUntilItsOwnHandback() throws {
        let view = try shownView("""
        state rows = []
        state hits = []
        VStack { for k in rows key k { Rect().fill(.accent).frame(width: 36, height: 36).flightTarget("send", hold: 0.5).onFlight { hits.append(k) } } }
        """, CGRect(x: 0, y: 0, width: 200, height: 200))
        let window = try XCTUnwrap(view.window), screen = try XCTUnwrap(view.surface as? Screen)
        let start = max(screen.clock.now, stage.screen.clock.now) + 1
        for clock in [screen.clock, stage.screen.clock] { clock.uptime = { 0 } }
        stage.draw(in: size, at: start)
        let first = SimpleLayer(), second = SimpleLayer()
        func send(_ layer: SimpleLayer) -> Bool {
            LoomFlights.launch(LoomFlightLaunch(id: "send", frame: CGRect(x: 0, y: 108, width: 80, height: 36), conceals: layer), in: window, keepingLandings: true)
        }
        XCTAssertTrue(send(first))
        view.set("rows", [1])
        stage.draw(in: size, at: start + 0.05)
        XCTAssertTrue(LoomFlights.isLanding("send", in: window))
        XCTAssertTrue(send(second))
        XCTAssertTrue(first.isHidden)
        view.set("rows", [1, 2])
        stage.draw(in: size, at: start + 0.2)
        XCTAssertTrue(first.isHidden && second.isHidden)
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertEqual(screen.top.flights?.airborne(in: screen).count, 2)
        stage.draw(in: size, at: start + 0.56)
        XCTAssertTrue(!first.isHidden && second.isHidden)
        XCTAssertEqual(screen.top.flights?.airborne(in: screen).count, 1)
        stage.draw(in: size, at: start + 0.71)
        XCTAssertFalse(second.isHidden || LoomFlights.isActive("send", in: window))
        XCTAssertEqual(view.value(of: "hits")?.asList, [1, 2])
        XCTAssertTrue(screen.top.flights?.isIdle ?? true)
    }

    func testOverlappingConcealedFlightsKeepTheirLayerHiddenUntilTheLastEnds() throws {
        let view = try shownView("Rect().frame(width: 40, height: 40)", CGRect(x: 0, y: 0, width: 100, height: 100))
        let window = try XCTUnwrap(view.window), layer = SimpleLayer()
        XCTAssertTrue(LoomFlights.launch(LoomFlightLaunch(id: "first", frame: CGRect(x: 10, y: 10, width: 20, height: 20), conceals: layer), in: window))
        XCTAssertTrue(LoomFlights.launch(LoomFlightLaunch(id: "second", frame: CGRect(x: 20, y: 20, width: 20, height: 20), conceals: layer), in: window))
        XCTAssertTrue(layer.isHidden)
        LoomFlights.cancel("first", in: window, animated: false)
        XCTAssertTrue(layer.isHidden)
        LoomFlights.cancel("second", in: window, animated: false)
        XCTAssertFalse(layer.isHidden)
    }

    func testLoomViewLaunchesACrossDocumentFlightWithNotificationsKnownTargetsAndRowMotionInterop() throws {
        let previousReduceMotion = LoomFlights.reduceMotion
        let previousOverride = LoomStandardLibrary.reduceMotionOverride
        defer {
            LoomFlights.reduceMotion = previousReduceMotion
            LoomStandardLibrary.reduceMotionOverride = previousOverride
        }
        LoomStandardLibrary.reduceMotionOverride = false
        LoomFlights.reduceMotion = { false }
        let container = LoomHostView(frame: CGRect(origin: .zero, size: size))
        let input = LoomView(document: try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
        }.frame(width: 400, height: 60, alignment: .topLeading)
        """), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 400, height: 60), trust: .app)
        let list = LoomView(document: try LoomCompiler.compile("""
        state rows = [1]
        state got = []
        VStack(alignment: .leading, spacing: 10) {
            for k in rows key k {
                HStack(spacing: 0) {
                    Rect().fill("#0000ff").frame(width: 100, height: 30)
                    Media("badge").frame(width: 20, height: 30)
                }.flightTarget("send", hold: 0.2)
                    .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                    .id("row-\\(k)")
            }
            Spacer()
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """), context: context(.standard), frame: CGRect(x: 0, y: 100, width: 400, height: 300), trust: .app)
        list.media = { _, _ in LoomHostedControl(Self.blackView()) }
        container.addSubview(input)
        container.addSubview(list)
        try show(container)
        let listScreen = try XCTUnwrap(list.surface as? Screen)
        let start = max(listScreen.clock.now, stage.screen.clock.now) + 1
        for clock in [listScreen.clock, stage.screen.clock] { clock.uptime = { 0 } }
        stage.draw(in: size, at: start)
        let stale = LoomView(document: try LoomCompiler.compile("""
        state got = []
        Rect().fill("#00ff00").frame(width: 40, height: 30).flightTarget("send", hold: 0.2).onFlight { got = got + [landing] }.id("stale")
        """), context: context(.standard), frame: CGRect(x: 0, y: 420, width: 400, height: 80), trust: .app)
        container.addSubview(stale)
        stale.updateNow()
        final class Counter: @unchecked Sendable { var value = 0 }
        let notifications = Counter()
        let token = NotificationCenter.default.addObserver(forName: LoomFlights.didChangeNotification, object: nil, queue: nil) { _ in notifications.value += 1 }
        defer { NotificationCenter.default.removeObserver(token) }
        let source = try XCTUnwrap(input.element(id: "field"))
        XCTAssertTrue(input.launchFlight("send", anchors: ["text": CGPoint(x: 30, y: 35)], conceals: true))
        XCTAssertEqual(notifications.value, 1)
        XCTAssertTrue(LoomFlights.isPending("send", in: window))
        XCTAssertTrue(input.isLifted(source))
        stage.draw(in: size, at: start + 0.05)
        XCTAssertEqual(stale.runtime.value(of: "got"), .list([]))
        XCTAssertTrue(LoomFlights.isPending("send", in: window))
        let policy = LoomRowMotionPolicy(document: try LoomCompiler.compile("""
        meta duration = 0.4
        meta curve = "linear"
        state entryDirectives = map(range(128), n => (floor(n / 4) % 2 == 1 ? 1 : 0) + (floor(n / 8) % 2 == 1 && floor(n / 4) % 2 == 0 ? 2 : 0) + (floor(n / 32) % 2 == 1 ? 4 : 0))
        Spacer()
        """))
        let motion = LoomRowMotion(policy: policy)
        func rows() -> [AnyHashable: Element] {
            Dictionary(uniqueKeysWithValues: (1...3).compactMap { row in list.element(id: "row-\(row)").map { (AnyHashable(row), $0) } })
        }
        motion.begin(view: list, rows: rows)
        list.runtime.set("rows", .list([.int(1), .int(2)]))
        list.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [2], enterOffset: [2: 30]), view: list, rows: rows)
        let row2 = try XCTUnwrap(list.element(id: "row-2"))
        let hosted2 = try XCTUnwrap(row2.children.compactMap(list.nativeView).first)
        XCTAssertNotNil(listScreen.painter.rowMoves.pose(of: row2, at: listScreen.clock.now))
        XCTAssertTrue(hosted2.isSliding && hosted2.isFading)
        stage.draw(in: size, at: start + 0.1)
        XCTAssertTrue(LoomFlights.isLanding("send", in: window))
        XCTAssertEqual(notifications.value, 2)
        XCTAssertTrue(list.isLifted(row2))
        XCTAssertNil(listScreen.painter.rowMoves.pose(of: row2, at: listScreen.clock.now))
        XCTAssertFalse(hosted2.isSliding || hosted2.isFading)
        guard case let .list(got)? = list.runtime.value(of: "got"), case let .record(landing)? = got.first else { return XCTFail("landing") }
        XCTAssertEqual(landing["k"], .int(2))
        XCTAssertEqual(landing["x"]?.asDouble ?? .nan, 20, accuracy: 0.01)
        XCTAssertEqual(landing["y"]?.asDouble ?? .nan, -130, accuracy: 0.01)
        XCTAssertEqual(landing["w"]?.asDouble, 200)
        XCTAssertEqual(landing["h"]?.asDouble, 40)
        XCTAssertEqual(landing["r"]?.asDouble, 12)
        XCTAssertTrue(landing["ghost"]?.asString?.hasPrefix(LoomFlights.ghostPrefix) == true)
        motion.begin(view: list, rows: rows)
        list.runtime.set("rows", .list([.int(3), .int(1), .int(2)]))
        list.updateNow()
        motion.end(LoomRowMotionPlan(slides: true), view: list, rows: rows)
        XCTAssertNil(listScreen.painter.rowMoves.pose(of: row2, at: listScreen.clock.now))
        XCTAssertNotNil(listScreen.painter.rowMoves.pose(of: try XCTUnwrap(list.element(id: "row-1")), at: listScreen.clock.now))
        stage.draw(in: size, at: start + 0.35)
        XCTAssertFalse(LoomFlights.isActive("send", in: window))
        XCTAssertFalse(input.isLifted(source))
        XCTAssertEqual(notifications.value, 3)
        LoomFlights.reduceMotion = { true }
        XCTAssertFalse(input.launchFlight("send"))
    }

    func testAProtectedHostKeepsTheWindowOutOfCaptures() throws {
        let holder = LoomHostView(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        let view = LoomView(document: try LoomCompiler.compile("VStack { Rect().fillWidth().fillHeight().id(\"photo\").flightSource(\"photo\") }"), context: context(.standard), frame: holder.bounds, trust: .app)
        holder.addSubview(view)
        try show(holder)
        let screen = try XCTUnwrap(view.surface as? Screen), photo = try XCTUnwrap(view.element(id: "photo"))
        XCTAssertFalse(stage.screen.showsGuarded)
        XCTAssertNotNil(FlightPicture.taken(of: photo, in: screen))
        holder.preventsCapture = true
        stage.draw(in: size)
        XCTAssertTrue(stage.screen.showsGuarded)
        XCTAssertNil(FlightPicture.taken(of: photo, in: screen))
        holder.isHidden = true
        stage.draw(in: size)
        XCTAssertFalse(stage.screen.showsGuarded)
    }

    func testTheHostHearsActionsInsideItsText() throws {
        let action = LoomHostTextAction(range: NSRange(location: 3, length: 4), id: "time", payload: .int(90))
        let (view, hosted, screen) = try showText("at 1:30 stop", actions: [action], in: actionText)
        let place = view.rect(of: hosted)
        let time = CGPoint(x: place.midX, y: place.midY), far = CGPoint(x: place.minX + 2, y: place.midY)
        XCTAssertEqual(view.textAction(at: time)?.id, "time")
        XCTAssertEqual(view.textAction(at: time)?.cursor, "pointingHand")
        XCTAssertNil(view.textAction(at: far))
        screen.move(time, held: false)
        screen.click(time)
        screen.click(time, button: 1)
        screen.move(far, held: false)
        XCTAssertEqual(textEvents, ["text enter time 90", "text tap time 90", "text menu time 90", "text exit time 90"])
        textEvents = []
        let identity = screen.hostedPage?.handles([hosted]).first.map { UInt64(truncatingIfNeeded: $0.id) }
        let spoken = stage.screen.accessNodes().filter { screen.drawsRustPage ? identity != nil && $0.hostedInstance == identity && $0.screen === screen : $0.element.kind == .text }
        XCTAssertEqual(spoken.map(\.label), ["at 1:30 stop", "1:30"])
        XCTAssertEqual(spoken.map(\.role), [.text, .link])
        XCTAssertEqual(spoken.map { [$0.frame.contains(time), $0.frame.contains(far)] }, [[true, true], [true, false]])
        try perform(.press, on: "1:30")
        try perform(.menu, on: "1:30")
        try perform(.press, on: "at 1:30 stop")
        XCTAssertEqual(textEvents, ["text tap time 90", "text menu time 90"])
        XCTAssertEqual(view.snapshotPicture(in: CGRect(x: 0, y: 0, width: 20, height: 10))?.width, 20)
        XCTAssertEqual(view.renderedImage(ofElement: "hosted", scale: 2)?.frame, place)
    }

    func testUnknownTextActionCursorFallsBackToPointingHand() throws {
        let action = LoomHostTextAction(range: NSRange(location: 0, length: 8), id: "act", cursor: "unknown")
        let (view, hosted, screen) = try showText("tap here", actions: [action], in: actionText)
        let place = view.rect(of: hosted)
        let hit = CGPoint(x: place.midX, y: place.midY)
        XCTAssertEqual(view.textAction(at: hit)?.cursor, "pointingHand")
        screen.move(hit, held: false)
        screen.frame(view.bounds.size, scale: 1, time: 1)
        XCTAssertEqual(screen.shownCursor ?? nil, UInt32(LOOM_CURSOR_POINTING_HAND))
        screen.pointerCursor = { _ in "crosshair" }
        screen.move(CGPoint(x: hit.x + 1, y: hit.y), held: false)
        screen.frame(view.bounds.size, scale: 1, time: 2)
        XCTAssertEqual(screen.shownCursor ?? nil, UInt32(LOOM_CURSOR_POINTING_HAND))
    }

    func testAnImageOfATextHasThePixelsOfTheScreen() throws {
        prepareDesktopText()
        let scale: CGFloat = 2, size = CGSize(width: 240, height: 60), registry = LoomHostText(limit: 1, keepsTextForRegistration: true)
        let font = LoomFont.systemFont(ofSize: 17), slanted = font.italicized(), source = "state text = nil\nVStack(alignment: .leading) { Text(spans: text).id(\"label\") Spacer() }.frame(width: 240, height: 60)"
        for (string, font) in [("Slanted fjord", slanted), ("Joy \u{1F600}\u{1F44D}\u{1F3FD}", font), ("\u{0645}\u{0631}\u{062D}\u{0628}\u{0627} abc", font)] {
            let label = LoomCoreTextBackend.Label(string, font: font, color: .black), layout = try XCTUnwrap(label.layout(width: 1000))
            let spans = LoomHostText.spans(id: "label", generation: registry.register("label", layout.withFixedColors()), text: string)
            let view = try shownView(source, CGRect(origin: .zero, size: size), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans], hostTextRegistry: registry)
            let origin = view.rect(of: try XCTUnwrap(view.element(id: "label"))).origin
            let shown = try XCTUnwrap(view.snapshotImage(scale: scale)?.pixels)
            let made = try XCTUnwrap(LoomRaster.text(size: size, scale: scale) { label.draw(at: origin) }?.pixels)
            let raised = try XCTUnwrap(LoomRaster.text(size: size, scale: scale, flipped: false) {
                label.draw(at: CGPoint(x: origin.x, y: size.height - origin.y - label.size.height))
            }?.pixels)
            XCTAssertTrue(stride(from: 3, to: shown.count, by: 4).contains { shown[$0] > 128 }, string)
            XCTAssertTrue(made == shown, string)
            XCTAssertTrue(raised == shown, string)
            let isColored = stride(from: 0, to: shown.count, by: 4).contains { shown[$0] != shown[$0 + 2] }
            XCTAssertTrue(!isColored || string.hasPrefix("Joy"), string)
            XCTAssertEqual(hasColorGlyphs(LoomCoreTextBackend.line(string, font: font)), isColored, string)
        }
    }

    func testATurnedViewIsDrawnMirrored() throws {
        prepareDesktopText()
        let view = try shownView("HStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 20, height: 40) Spacer() }.fillWidth()", CGRect(x: 0, y: 0, width: 100, height: 40))
        func isRed(_ x: Int) throws -> Bool {
            let image = try XCTUnwrap(view.snapshotImage(scale: 1)), at = 20 * image.bytesPerRow + x * 4
            return image.pixels[at + 2] > 200 && image.pixels[at + 1] < 60 && image.pixels[at + 3] > 200
        }
        XCTAssertEqual([try isRed(5), try isRed(95)], [true, false])
        view.userInterfaceLayoutDirection = .rightToLeft
        XCTAssertEqual([try isRed(5), try isRed(95)], [false, true])
        XCTAssertEqual((view.surface as? Screen)?.rightToLeft, true)
        view.userInterfaceLayoutDirection = .leftToRight
        XCTAssertEqual([try isRed(5), try isRed(95)], [true, false])
    }

    func testAnOpenPageIsDrawnAndClickedMirroredWhenTheInterfaceTurns() throws {
        defer { LoomView.setInterfaceRightToLeft(false) }
        prepareDesktopText()
        let view = try shownView("""
        state clicks = 0
        VStack(spacing: 0) {
            HStack(spacing: 0) { Rect().fill("#ff0000").frame(width: 20, height: 20).onTap { clicks = clicks + 1 } Spacer() }.fillWidth()
            ScrollView(.horizontal) {
                HStack(spacing: 0) { Rect().fill("#ff0000").frame(width: 20, height: 20) Rect().fill("#0000ff").frame(width: 200, height: 20) }
            }.frame(width: 100, height: 20).id("strip")
        }
        """, CGRect(x: 0, y: 0, width: 100, height: 40))
        func reds() throws -> [Bool] {
            let image = try XCTUnwrap(view.snapshotImage(scale: 1))
            return [(5, 10), (95, 10), (5, 30), (95, 30)].map { x, y in
                let at = y * image.bytesPerRow + x * 4
                return image.pixels[at + 2] > 200 && image.pixels[at] < 60 && image.pixels[at + 3] > 200
            }
        }
        XCTAssertEqual(try reds(), [true, false, true, false])
        try XCTUnwrap(view.element(id: "strip")).scrollOffset.x = 50
        view.updateNow()
        XCTAssertEqual(try reds(), [true, false, false, false])
        for (turn, rightToLeft) in [true, false, true].enumerated() {
            LoomView.setInterfaceRightToLeft(rightToLeft)
            XCTAssertEqual((view.surface as? Screen)?.rightToLeft, rightToLeft)
            XCTAssertEqual(try reds(), [!rightToLeft, rightToLeft, !rightToLeft, rightToLeft])
            view.click(at: CGPoint(x: rightToLeft ? 5 : 95, y: 10))
            XCTAssertEqual(view.runtime.value(of: "clicks"), .int(turn))
            view.click(at: CGPoint(x: rightToLeft ? 95 : 5, y: 10))
            XCTAssertEqual(view.runtime.value(of: "clicks"), .int(turn + 1))
        }
    }

    func testNothingOfASecretDocumentIsReadOut() throws {
        let source = """
        state word = "maple"
        VStack(spacing: 0) {
            Text("quiet harbor")
            Text(spans: [["text": "silver path", "link": "loom:open"]])
            Slider(7, min: 0, max: 9).accessibilityLabel("Volume")
            Segments(titles: ["oak", "elm"], selected: 0).frame(width: 200, height: 30)
            TextField(text: $word, placeholder: "Password").frame(width: 100, height: 20)
        }
        """
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let view = LoomView(document: try LoomCompiler.compile(source), context: context, frame: CGRect(x: 0, y: 0, width: 300, height: 300), trust: .app)
        let inner = LoomView(document: try LoomCompiler.compile("VStack { Text(\"river stone\") Button { Text(\"amber leaf\") }.onTap { emit(\"copy\") } }"), context: context,
                             frame: CGRect(x: 0, y: 200, width: 200, height: 80), trust: .app)
        view.addSubview(inner)
        let field = LoomHostView(frame: view.frame)
        field.addSubview(view)
        try show(field)
        func read() -> [String] {
            let text = stage.screen.accessNodes(readsSensitive: true).map { "\($0.label) \($0.value) \($0.help) \($0.link ?? "") \(String(describing: $0.text)) \($0.range?.value ?? 0)" }.joined(separator: "\n")
            return ["quiet", "silver", "loom:open", "7.0", "oak", "elm", "maple", "river", "amber"].filter(text.contains)
        }
        let open = read()
        XCTAssertTrue(Set(open).isSuperset(of: ["quiet", "silver", "loom:open", "7.0", "oak", "maple", "river", "amber"]), "\(open)")
        field.setAccessibilitySubrole(.secureTextField)
        settle()
        XCTAssertEqual(read(), [])
        XCTAssertTrue(stage.screen.accessNodes(readsSensitive: true).contains { $0.role == .secret && $0.label == "Password" })
        field.setAccessibilitySubrole(nil)
        settle()
        XCTAssertEqual(read(), open)
    }

    func testPageKeepsTheHostInsetsAtBothEndsOfAList() throws {
        let view = try shownView(##"Scroll { VStack(spacing: 0) { Rect().fill("#0000ff").frame(width: 40, height: 20); Spacer().frame(height: 360); Rect().fill("#0000ff").frame(width: 40, height: 20) } }.frame(width: 80, height: 100).id("list").background("#ffffff")"##, CGRect(x: 0, y: 0, width: 80, height: 100))
        func edges(_ y: Int) throws -> [String] { settle(); return try colors([y - 1, y, y + 19, y + 20].map { (20, $0) }) }
        view.setScrollInsets(top: 62, bottom: 0)
        XCTAssertEqual(try edges(62), ["paper", "blue", "blue", "paper"])
        view.setScrollInsets(top: 32, bottom: 12); settle()
        XCTAssertTrue(view.scroll(id: "list", toOffset: 1000, animated: false))
        XCTAssertEqual(try edges(68), ["paper", "blue", "blue", "paper"])
    }

    func testAHostScrollsItsDocumentAndHearsAboutIt() throws {
        let source = "VStack(spacing: 0) { Scroll { Rect().frame(width: 40, height: 400) }.frame(width: 40, height: 40).id(\"list\") }"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 40, height: 40), context: LoomUIContext(theme: .light, localize: { $0 }))
        var offsets: [CGFloat] = [], ended: [Bool] = []
        let id = view.addScrollObserver { offsets.append($0.scrollOffset.y) }, scroll = try XCTUnwrap(view.firstScroll())
        func arrange() { stage.arrange(in: size, scale: 1, time: 0) }
        arrange()
        XCTAssertTrue(view.scroll(id: "list", toOffset: 50, animated: false) { ended.append($0) })
        arrange()
        XCTAssertEqual(offsets, [50])
        var time = LoomHostMotion.now()
        hold(LoomHostMotion.now, { time }) { LoomHostMotion.now = $0 }
        view.scroll(scroll, toOffset: 1000, animated: true, duration: 1, timing: .named("linear")) { ended.append($0) }
        time += 0.5
        arrange()
        XCTAssertEqual(scroll.scrollOffset.y, 340, accuracy: 0.01)
        scroll.scrollOffset.y = 100
        arrange()
        XCTAssertEqual(ended, [true, false])
        view.scroll(scroll, toOffset: 1000, animated: true, duration: 1) { ended.append($0) }
        time += 2
        arrange()
        XCTAssertEqual(scroll.scrollOffset.y, 360)
        XCTAssertEqual(ended, [true, false, true])
        view.removeScrollObserver(id)
        let heard = offsets.count
        view.scroll(scroll, by: -10)
        arrange()
        XCTAssertEqual(offsets.count, heard)
    }

    func testTheWheelKeysTheScrollBarAndHidingEndAFlightOfTheHost() throws {
        let source = "ScrollView { List(spacing: 0) { for row in range(2000) key row { Rect().fillWidth().frame(height: 20) } } }.fillWidth().fillHeight().id(\"list\")"
        var time = LoomHostMotion.now(), alarms: [() -> Void] = []
        hold(LoomHostMotion.now, { time }) { LoomHostMotion.now = $0 }
        hold(LoomHostMotion.later, { alarms.append($1) }) { LoomHostMotion.later = $0 }
        let view = try shownView(source)
        let scroll = try XCTUnwrap(view.firstScroll()), middle = CGPoint(x: size.width / 2, y: size.height / 2), edge = CGPoint(x: size.width - 4, y: size.height - 4)
        func arrange(after interval: Double = 0) {
            time += interval
            stage.draw(in: size, at: time)
        }
        let stops: [(name: String, stop: () -> Void)] = [
            ("trackpad", { self.stage.screen.scroll(middle, dx: 0, dy: -30, precise: true) }),
            ("wheel", { self.stage.screen.scroll(middle, dx: 0, dy: 1, precise: false) }),
            ("key", { self.stage.screen.key("down", modifiers: 0) }),
            ("scroll bar", { self.stage.screen.down(edge, button: 0, clicks: 1, modifiers: 0); self.stage.screen.up(edge, button: 0, clicks: 1, modifiers: 0) })
        ]
        for (name, stop) in stops {
            var answers: [Bool] = []
            view.scroll(scroll, toOffset: 30_000, animated: false)
            arrange()
            view.scroll(scroll, toOffset: 0, animated: true, duration: 1, timing: .named("linear")) { answers.append($0) }
            arrange(after: 0.5)
            XCTAssertEqual(scroll.scrollOffset.y, size.height / 2, accuracy: 0.5, name)
            XCTAssertEqual(answers, [], name)
            stop()
            let stopped = scroll.scrollOffset.y
            XCTAssertNotEqual(stopped, size.height / 2, name)
            arrange(after: 0.1)
            XCTAssertEqual(answers, [false], name)
            arrange(after: 1)
            XCTAssertEqual(scroll.scrollOffset.y, stopped, name)
            XCTAssertEqual(answers, [false], name)
        }
        view.scroll(scroll, toOffset: 30_000, animated: false)
        arrange()
        var glided: [Bool] = []
        stage.screen.scroll(middle, dx: 0, dy: -30, precise: true)
        _ = stage.screen.lift()
        XCTAssertTrue(stage.screen.glide(middle, dx: 0, dy: -20))
        XCTAssertTrue(view.isGliding(scroll))
        view.scroll(scroll, toOffset: 0, animated: true, duration: 1, timing: .named("linear")) { glided.append($0) }
        XCTAssertFalse(view.isGliding(scroll))
        XCTAssertFalse(stage.screen.glide(middle, dx: 0, dy: -20))
        arrange(after: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, size.height / 2, accuracy: 0.5)
        arrange(after: 0.6)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        XCTAssertEqual(glided, [true])
        view.scroll(scroll, toOffset: 30_000, animated: false)
        arrange()
        var answers: [Bool] = []
        alarms = []
        view.scroll(scroll, toOffset: 0, animated: true) { answers.append($0) }
        view.isHidden = true
        arrange(after: 0.1)
        time += 1
        for ring in alarms { ring() }
        XCTAssertEqual(answers, [true])
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testAStillLastsUntilTheMountedBadgeDrawsItsFirstFrame() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let view = try hosted("""
        VStack(spacing: 0) {
            for i in [1] key i { ZStack { Media("plain").frame(width: 40, height: 12).id("badge") } }
            ZStack { Media("raised").frame(width: 40, height: 12) }.aboveNatives()
            Media("layer").frame(width: 40, height: 12)
        }.frame(width: 40, height: 40).background("#ffffff").id("part")
        """, CGRect(x: 0, y: 0, width: 40, height: 40))
        let child = try hosted("state filled = false\nif filled { Rect().fill(\"#ffffff\").opacity(0.5).fillWidth().fillHeight() }")
        child.backgroundToken = "clear"
        let pane = TestSheet(), layer = LoomHostedArtwork()
        view.media = { slot, _ in slot.style.image == "plain" ? LoomViewSlot(child) : slot.style.image == "raised" ? LoomViewSlot(pane) : nil }
        view.hostedLayers = { $0.style.image == "layer" ? layer : nil }
        try show(view)
        let screen = try XCTUnwrap(view.surface as? Screen), id = loom_image_create(), part = try XCTUnwrap(view.element(id: "part")), badge = try XCTUnwrap(view.element(id: "badge"))
        defer { loom_image_close(id) }
        XCTAssertTrue(loom_image_show(id, 1, 1, [0, 255, 0, 255], 4))
        screen.images.host = { _, _ in HostPicture(id: id) }
        let points = [(30, 8), (30, 20), (30, 32)]
        XCTAssertEqual(try colors(points), ["green", "green", "green"])
        child.runtime.set("filled", .bool(true))
        child.updateNow()
        pane.backgroundColor = LoomColor(red: 1, green: 1, blue: 1, alpha: 0.5)
        layer.layer.backgroundColor = LoomColor(red: 1, green: 0, blue: 0, alpha: 0.5)
        let filled = try colors(points)
        XCTAssertEqual(filled.prefix(2), ["paper", "paper"])
        XCTAssertNotEqual(filled.last, "green")
        XCTAssertEqual(try screen.picture(of: badge, scale: 1).map { pixel($0, 0, 0) }, [0, 255, 0, 255])
        try present(part, in: view, frame: view.frame)
        view.isHidden = true
        XCTAssertEqual(try colors(points), filled)
        (layer.layer.backgroundColor, pane.backgroundColor) = (.clear, .clear)
        XCTAssertEqual(try colors(points), ["paper", "green", "green"])
        screen.images.host = { _, _ in nil }
        screen.images.unboundMedia = { XCTFail($0) }
        draw()
    }

    func testAPartFilledByTheHostHasNoGreyStandInBehindIt() throws {
        let source = "VStack(spacing: 0) { Media(\"card\").frame(width: 80, height: 40); Media(\"none\").frame(width: 80, height: 40) }"
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 80, height: 80), trust: .app)
        view.media = { element, _ in element.style.image == "card" ? LoomHostedControl(LoomHostView()) : nil }
        try show(view)
        func ink() throws -> [UInt8] {
            let image = try XCTUnwrap(view.snapshotImage(scale: 1))
            return [20, 60].map { image.pixels[$0 * image.bytesPerRow + 40 * 4 + 3] }
        }
        XCTAssertEqual(try ink(), [0, 0])
        try XCTUnwrap(view.surface as? Screen).images.host = nil
        let alone = try ink()
        XCTAssertEqual(alone[0], 0)
        XCTAssertGreaterThan(alone[1], 0)
        XCTAssertEqual(view.runtime.root.children.first.map(view.hostsContent), true)
        XCTAssertEqual(view.runtime.root.children.last.map(view.hostsContent), false)
    }

    func testAHostHidesAnElementAndSizesItsMedia() throws {
        let source = "VStack(spacing: 0) { Media(\"card\").id(\"card\") }"
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 200, height: 100), trust: .app)
        view.mediaMeasure = { _, width in CGSize(width: width / 2, height: 30) }
        try show(view)
        XCTAssertEqual(view.element(id: "card")?.frame.size, CGSize(width: 100, height: 30))
        XCTAssertEqual(view.visibleRect, CGRect(x: 0, y: 0, width: 200, height: 100))
        view.setInteractionHidden(true, id: "card")
        stage.arrange(in: size, scale: 1, time: 0)
        view.setInteractionHidden(false, id: "card")
        stage.arrange(in: size, scale: 1, time: 0)
    }

    func testAChildDocumentIsDrawnInItsElementAndTakesItsPresses() throws {
        let source = """
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 200, height: 30)
            Media("card", state: ["step": 2]).fillWidth().onTap { emit("card") }.id("card")
        }
        """
        let card = """
        state step = 0
        state taps = 0
        Rect().fill(.accent).fillWidth().frame(height: 40).onTap { taps += step }
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 10, y: 0, width: 200, height: 100), trust: .app)
        view.childDocuments["card"] = LoomChildDocument(document: try LoomCompiler.compile(card), trust: .app)
        var events: [String] = []
        view.onEmit = { name, _ in events.append(name) }
        try show(view)
        let child = try XCTUnwrap(view.childView(id: "card")), place = view.rect(of: try XCTUnwrap(view.element(id: "card"))).offsetBy(dx: 10, dy: 0)
        XCTAssertEqual(place.size, CGSize(width: 200, height: 40))
        func documents() -> [[Value?]] { shown("id").filter { $0["hosts"] == .bool(true) }.map { record in ["x", "y", "width", "height"].map { record[$0] } } }
        XCTAssertEqual(documents().count, 2)
        XCTAssertEqual(documents().last, [place.minX, place.minY, place.width, place.height].map { .double(Double($0)) })
        XCTAssertNotNil(child.surface as? Screen)
        try click("card", in: view)
        XCTAssertEqual(child.runtime.value(of: "taps"), .int(2))
        XCTAssertEqual(events, [])
        view.childDocuments = [:]
        settle()
        XCTAssertEqual(documents().count, 1)
    }

    func testAFocusedFieldIsKnownToTheWindow() throws {
        let source = "state name = \"\"\nVStack { TextField(text: $name).frame(width: 40, height: 20).id(\"name\") }"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 40, height: 20), context: LoomUIContext(theme: .light, localize: { $0 }))
        XCTAssertTrue(view.hasTextInput)
        XCTAssertFalse(view.hasEnteredText)
        XCTAssertNil(view.focusedFieldId)
        let field = try XCTUnwrap(view.element(id: "name")), screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertTrue(screen.focus(field, selectAll: false))
        XCTAssertEqual(view.focusedFieldId, "name")
        XCTAssertTrue(view.window?.makeFirstResponder(nil) == true)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(view.focusField(id: "name"))
        XCTAssertEqual(view.focusedFieldId, "name")
    }

    func testAFocusedFieldCanSelectItsTextSoThatTypingReplacesIt() throws {
        prepareDesktopText()
        let source = """
        state code = "+49"
        state number = "151"
        HStack {
            TextField(text: $code).frame(width: 90, height: 30).id("code")
            TextField(text: $number).frame(width: 90, height: 30).id("number")
            TextField(text: $code).frame(width: 10, height: 30).disabled(true).id("off")
        }
        """
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 200, height: 40), context: LoomUIContext(theme: .light, localize: { $0 }))
        let screen = try XCTUnwrap(view.surface as? Screen)
        func type(_ text: String) -> [Value?] {
            screen.edit(0, session: screen.painter.field?.session ?? 0, range: nil, text: text, selected: nil)
            return ["code", "number"].map(view.runtime.value)
        }
        XCTAssertTrue(view.focusField(id: "code"))
        XCTAssertEqual(type("1"), ["+491", "151"])
        XCTAssertTrue(view.focusField(id: "code", selectAll: true))
        XCTAssertEqual(type("+38"), ["+38", "151"])
        XCTAssertTrue(view.focusField(id: "number", selectAll: true))
        XCTAssertEqual(type("7"), ["+38", "7"])
        XCTAssertFalse(view.focusField(id: "off", selectAll: true))
    }

    func testAnActionKnowsTheElementThatWasClicked() throws {
        prepareDesktopText()
        let source = """
        state side = 0
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).onTap { emit("open") }.id("row")
            Rect().frame(width: 200, height: 40).onTap { emit("press") }.tapOnPress().id("selector")
            Segments(titles: ["One", "Two"], binding: $side).frame(width: 200, height: 30).onTap { emit("side") }.id("tabs")
        }
        """
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 200, height: 120), context: LoomUIContext(theme: .light, localize: { $0 }))
        var clicked: [String] = []
        view.onEmit = { [weak view] name, _ in clicked.append(name + ":" + (view?.activeElement?.style.id ?? "")) }
        XCTAssertNil(view.activeElement)
        try click("row", in: view)
        XCTAssertEqual(clicked, ["open:row"])
        XCTAssertTrue(view.activeElement === view.element(id: "row"))
        try click("selector", in: view)
        XCTAssertEqual(clicked, ["open:row", "press:selector"])
        let tabs = view.rect(of: try XCTUnwrap(view.element(id: "tabs"))), other = view.convert(CGPoint(x: tabs.minX + tabs.width * 0.75, y: tabs.midY), to: nil)
        press(other)
        XCTAssertEqual(clicked, ["open:row", "press:selector", "side:tabs"])
    }

    func testLaterClicksOfASequenceDoNotActivateATableRow() throws {
        for (meta, modifier, count) in [("true", "", 1), ("true", ".tapOnPress()", 1), ("false", "", 2)] {
            let source = "meta tableRowPointerActivation = \(meta)\nVStack(spacing: 0) { Rect().frame(width: 200, height: 40).onTap { emit(\"open\") }.onDoubleTap { emit(\"double\") }\(modifier) }"
            let view = try shownView(source, CGRect(x: 0, y: 0, width: 200, height: 40), context: LoomUIContext(theme: .light, localize: { $0 }))
            var events: [String] = []
            view.onEmit = { name, _ in events.append(name) }
            let row = CGPoint(x: 100, y: 20)
            press(row)
            press(row, clicks: 2)
            XCTAssertEqual(events.filter { $0 == "open" }.count, count, meta + modifier)
            XCTAssertEqual(events.filter { $0 == "double" }.count, 1, meta + modifier)
            press(row)
            XCTAssertEqual(events.filter { $0 == "open" }.count, count + 1, meta + modifier)
        }
    }

    func testAHostRevealsARowOnceItIsThereAndShakesAField() throws {
        let source = "state shown = false\nScrollView { VStack(spacing: 0) { Rect().frame(width: 40, height: 400) if shown { Rect().frame(width: 40, height: 40).id(\"late\") } Rect().frame(width: 40, height: 10).id(\"field\") } }.frame(width: 40, height: 100)"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 40, height: 100), context: LoomUIContext(theme: .light, localize: { $0 }))
        let scroll = try XCTUnwrap(view.firstScroll()), screen = try XCTUnwrap(view.surface as? Screen)
        func settle() { RunLoop.main.run(until: Date().addingTimeInterval(0.02)); draw() }
        view.revealWhenReady(id: "late")
        settle()
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        settle()
        settle()
        XCTAssertGreaterThanOrEqual(scroll.scrollOffset.y, 250)
        draw(after: 0.35)
        XCTAssertEqual(scroll.scrollOffset.y, 350)
        view.shake(id: "field", silent: true)
        settle()
        func shaking(_ pending: Bool) -> Bool { screen.hostedPage?.observe([.string("shaking"), .string("field"), .bool(pending)])?.firstFlag == true }
        XCTAssertTrue(screen.drawsRustPage ? shaking(true) : !screen.painter.shakes.isEmpty)
        if screen.drawsRustPage { draw(after: 0.04); XCTAssertTrue(shaking(false)) }
    }

    func testAShakenViewSwingsOnTheStageAndBeepsOnce() throws {
        var beeps = 0
        hold(Screen.beep, { beeps += 1 }) { Screen.beep = $0 }
        let view = try shownView("Rect().fill(.accent)", CGRect(x: 50, y: 50, width: 100, height: 40))
        view.shake()
        view.shake(beep: false)
        XCTAssertEqual(beeps, 1)
        draw(after: 0.05)
        let x = try XCTUnwrap(shown("hosts").first { $0["hosts"] == .bool(true) }?["x"]?.asDouble)
        XCTAssertNotEqual(x, 50)
        XCTAssertEqual(x, 50, accuracy: 3.01)
        settle()
        XCTAssertEqual(shown("hosts").first { $0["hosts"] == .bool(true) }?["x"]?.asDouble, 50)
    }

    func testADeliveredClickReachesTheButtonUnderIt() throws {
        let view = try shownView("VStack(spacing: 0) { Rect().frame(width: 100, height: 20) Button(\"Go\") { emit(\"go\") }.frame(width: 100, height: 20) }", CGRect(x: 50, y: 50, width: 100, height: 40))
        var emitted: [String] = []
        view.onEmit = { name, _ in emitted.append(name) }
        func click(_ y: CGFloat) {
            for kind in [LoomEventKind.primaryDown, .primaryUp] { view.deliver(Click(kind, at: CGPoint(x: 100, y: y))) }
        }
        click(60)
        XCTAssertEqual(emitted, [])
        click(80)
        XCTAssertEqual(emitted, ["go"])
    }

    func testDeliveredModifiersAreThoseTheSystemReports() {
        let all: [LoomModifierFlags] = [.shift, .control, .option, .command]
        for chosen in 0 ..< 16 {
            let flags = LoomModifierFlags(all.enumerated().filter { chosen & 1 << $0.offset != 0 }.map(\.element))
            XCTAssertEqual(Screen.flags(Screen.mask(flags)), flags, "\(chosen)")
        }
        let shortcut: UInt32 = LoomSystem.current == .mac ? 8 | 16 : 2 | 16
        for mask in [shortcut, shortcut | 1, shortcut | 4, 2, 5, 0] { XCTAssertEqual(Screen.mask(Screen.flags(mask)), mask) }
    }

    func testAHiddenWindowStopsItsFramesAndAShownOneStartsThemAgain() throws {
        let view = try shownView("Rect()")
        let hiding = TestRenderWindow()
        var ticks = 0, changes = 0
        hold(RenderWindows.current, hiding) { RenderWindows.current = $0 }
        let observer = NotificationCenter.default.addObserver(forName: LoomViewWindow.didChangeOcclusionStateNotification, object: window, queue: nil) { _ in changes += 1 }
        defer { NotificationCenter.default.removeObserver(observer) }
        let stop = view.loomFrames(maxFps: 0) { _ in ticks += 1 }
        defer { stop() }
        stage.arrange(in: size, scale: 1, time: 0)
        XCTAssertGreaterThan(ticks, 0)
        XCTAssertTrue(LoomHostMotion.isRunning(in: window))
        XCTAssertEqual(changes, 0)
        hiding.isOccluded = true
        DesktopStage.followPresence()
        DesktopStage.followPresence()
        XCTAssertEqual(window.isOccluded, true)
        XCTAssertFalse(LoomHostMotion.isRunning(in: window))
        XCTAssertEqual(changes, 1)
        let before = ticks
        stage.arrange(in: size, scale: 1, time: 1)
        XCTAssertEqual(ticks, before)
        hiding.isOccluded = false
        stage.arrange(in: size, scale: 1, time: 2)
        XCTAssertEqual(changes, 2)
        XCTAssertTrue(LoomHostMotion.isRunning(in: window))
        XCTAssertGreaterThan(ticks, before)
        view.isHidden = true
        XCTAssertFalse(LoomHostMotion.isRunning(in: window))
        view.isHidden = false
        XCTAssertTrue(LoomHostMotion.isRunning(in: window))
        view.removeFromSuperview()
        XCTAssertFalse(LoomHostMotion.isRunning(in: window))
    }

    private var caretClock = 0.0, caretAsks = 0

    private func holdCaretClock() {
        prepareDesktopText()
        hold(Desktop.ahead, 0) { Desktop.ahead = $0 }
        caretClock = LoomHostClock.now
        hold(LoomHostMotion.now, LoomHostMotion.now) { LoomHostMotion.now = $0 }
        hold(LoomHostMotion.onNeedsWindowFrame, LoomHostMotion.onNeedsWindowFrame) { LoomHostMotion.onNeedsWindowFrame = $0 }
        hold(LoomPortableInput.shared.isActive, true) { LoomPortableInput.shared.isActive = $0 }
        hold(Screen.isWindowActive, { true }) { Screen.isWindowActive = $0 }
        hold(RenderWindows.parts, [:]) { RenderWindows.parts = $0 }
    }

    private func openCaretWindow(_ view: LoomHostView) throws {
        let redraw = LoomHostMotion.onNeedsWindowFrame
        RenderWindows.parts = [:]
        try openWindow("Caret", with: view)
        settle()
        caretClock += 100
        stage.screen.clock.uptime = { [unowned self] in caretClock }
        LoomHostMotion.now = { [unowned self] in caretClock }
        LoomHostMotion.onNeedsWindowFrame = { [unowned self] in
            caretAsks += 1
            redraw?($0)
        }
        window.isKeyWindow = true
    }

    private func caretPicture(_ scale: Double, _ steps: Double..., checking: (Painter, String)? = nil) throws -> Data {
        try captureData(size, scale, frame: { [self] scale in
            for (index, step) in steps.enumerated() {
                let first = loom_host_blink_count()
                caretClock += step
                LoomHostMotion.requestFrame(in: window)
                frame(Float(size.width), Float(size.height), Float(scale), caretClock - stage.screen.clock.mediaOffset - Desktop.ahead)
                if let checking, index + 1 == steps.count { checkTheNextBlink(checking.0, checking.1, first) }
            }
        })
    }

    private func checkTheNextBlink(_ painter: Painter, _ name: String, _ first: Int) {
        let steps = RenderWindows.parts.values.flatMap(\.values) + (0..<loom_host_blink_count()).dropFirst(first).map { index in { elapsed in loom_host_blink_tick(index, elapsed) } }
        XCTAssertNil(painter.wake, name)
        XCTAssertEqual(steps.count, 1, name)
        caretAsks = 0
        if let step = steps.first { XCTAssertEqual(step(0.5) ?? .infinity, 0.31, accuracy: 0.05, name) }
        XCTAssertEqual(caretAsks, 0, name)
    }

    func testTheCaretOfAnEditorBlinksWithoutThePage() throws {
        holdCaretClock()
        func place(_ view: LoomHostView, in box: LoomHostView, rust: Bool) throws {
            let page = try hosted("ZStack { Media(\"slot\").frame(width: 180, height: 50) }.frame(width: 200, height: 60)", box.bounds)
            hold(RustHostedPage.isOn, rust) { RustHostedPage.isOn = $0 }
            view.removeFromSuperview()
            page.media = { _, _ in LoomViewSlot(view) }
            box.addSubview(page)
        }
        let looks: [(name: String, isAlone: Bool, set: (LoomHostView, LoomHostView) throws -> Void)] = [
            ("plain", true, { _, _ in }), ("between pixels", true, { $1.frame.origin.x += 0.3 }), ("cut", true, { box, _ in box.frame.size.height = 16 }), ("faded", false, { box, _ in box.alphaValue = 0.5 }),
            ("turned", false, { box, _ in box.frameCenterRotation = 20 }), ("at a round edge", false, { box, _ in (box.frame.size, box.cornerRadius) = (CGSize(width: 12, height: 24), 6) }),
            ("under glass", false, { box, _ in box.addSubview(try self.hosted("Rect().fillWidth().fillHeight().glass(radius: 12)", CGRect(x: 0, y: 12, width: 60, height: 40))) }),
            ("in a Swift page", true, { try place($1, in: $0, rust: false) }), ("in a Rust page", true, { try place($1, in: $0, rust: true) }),
        ]
        for scale in [1, 1.5, 2] {
            for look in looks {
                let name = "\(look.name) at \(scale)", box = LoomHostView(frame: CGRect(x: 20, y: 20, width: 200, height: 60)), (view, editor) = try hostedEditor(CGRect(x: 4, y: 4, width: 180, height: 50), text: "one two")
                box.addSubview(view)
                try look.set(box, view)
                try openCaretWindow(box)
                let bare = try caretPicture(scale, 0, 0)
                window.makeFirstResponder(view)
                editor.select(NSRange(location: 1, length: 0))
                let moved = try caretPicture(scale, 0, 0)
                editor.select(NSRange(location: 0, length: 0))
                let solid = try caretPicture(scale, 0, 0)
                XCTAssertTrue(bare != solid && solid != moved, name)
                editor.caretBlinkInterval = 0.5
                for (seconds, shown) in [(0, solid), (0.4, solid), (0.6, bare), (1.2, solid), (1.7, bare)] {
                    XCTAssertTrue(try caretPicture(scale, 0, seconds, checking: look.isAlone && seconds == 1.7 ? (stage.screen.painter, name) : nil) == shown, "\(name) after \(seconds)")
                }
                caretAsks = 0
                editor.select(NSRange(location: 1, length: 0))
                XCTAssertGreaterThan(caretAsks, 0, name)
                XCTAssertTrue(try caretPicture(scale, 0, 0) == moved, "\(name) after a key")
                window.makeFirstResponder(nil)
                XCTAssertTrue(try caretPicture(scale, 0, 0.1) == bare, "\(name) without the focus")
            }
        }
    }

    func testTheCaretOfAFieldBlinksWithoutThePage() throws {
        holdCaretClock()
        for scale in [1, 1.5, 2] {
            for field in ["TextField(\"\", text: $text)", "SearchField(\"\", text: $text, chrome: false)"] {
                func row(_ id: String) -> String { "\(field).frame(width: 120, height: 30).id(\"\(id)\")" }
                let name = "\(field) at \(scale)", view = try hosted("state text = \"HHHH\"\nVStack { \(row("first")) \(row("second")) }", CGRect(x: 20, y: 20, width: 200, height: 80))
                try openCaretWindow(view)
                let screen = try XCTUnwrap(view.surface as? Screen)
                screen.painter.glass.keyWindow = { true }
                screen.clock.uptime = { [unowned self] in caretClock }
                _ = try caretPicture(scale, 0)
                var pictures: [Data] = []
                for id in ["first", "second"] {
                    XCTAssertTrue(view.focusField(id: id))
                    _ = try caretPicture(scale, 0)
                    pictures += try [0.1, 0.5, 0.6, 0.5].enumerated().map { try caretPicture(scale, $1, checking: $0 == 3 ? (screen.painter, "\(id) \(name)") : nil) }
                }
                XCTAssertTrue(pictures[0] == pictures[2] && pictures[1] == pictures[3] && pictures[4] == pictures[6] && pictures[5] == pictures[7], name)
                XCTAssertEqual(Set(pictures).count, 3, name)
            }
        }
    }

    func testMinimizedPresenceStopsScreenFramesAndEditorBlinkImmediately() throws {
        let (editor, _) = try typedEditor()
        editor.caretBlinkInterval = 0.5
        hold(Desktop.drivesFrames, true) { Desktop.drivesFrames = $0 }
        hold(Desktop.front, Desktop.main) { Desktop.front = $0 }
        addTeardownBlock {
            editor.detach()
            DesktopStage.followPresence(active: true, visible: true)
        }
        var screenTicks = 0
        let link = LoomScreenFrames.shared.link(maxFps: 0) { _ in screenTicks += 1 }
        defer { link.invalidate() }
        func assertRunning(_ running: Bool) {
            XCTAssertEqual(LoomScreenFrames.shared.isForeground, running)
            XCTAssertEqual(LoomScreenFrames.shared.isRunning, running)
            XCTAssertEqual(Desktop.main.frames.isRunning, running)
            XCTAssertEqual(LoomPortableInput.shared.isActive, running)
            XCTAssertEqual(editor.caretPaint().isEmpty, !running)
        }
        DesktopStage.followPresence(active: true, visible: true)
        assertRunning(true)
        DesktopStage.followPresence(active: false, visible: false)
        assertRunning(false)
        let afterHide = screenTicks
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.25))
        XCTAssertEqual(screenTicks, afterHide)
        DesktopStage.followPresence(active: true, visible: true)
        assertRunning(true)
    }

    func testTheWindowOnlySaysWhatTheSystemKnows() throws {
        try show(LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)))
        XCTAssertNil(window.isOccluded)
        Desktop.main.workArea = .zero
        XCTAssertNil(window.visibleScreenFrame)
        for area in [CGRect(x: 0, y: 0, width: 10, height: 10), nil] {
            #if os(Windows)
            XCTAssertTrue(window.setCaptureExclusion(area))
            #else
            XCTAssertEqual(window.setCaptureExclusion(area), area == nil)
            #endif
            stage.arrange(in: size, scale: 1, time: 0)
            XCTAssertEqual(stage.screen.showsGuarded, area != nil)
        }
        var titles: [String] = []
        hold(Desktop.retitle, { titles.append($0) }) { Desktop.retitle = $0 }
        XCTAssertEqual(window.title, "Loom")
        window.title = "Chat"
        XCTAssertEqual(titles, ["Chat"])
        XCTAssertEqual(stage.screen.title, "Chat")
    }

    func testADocumentKeepsItsExactSizeAtEveryScale() throws {
        let own = CGSize(width: 40, height: 33.3), host = LoomLayerHost(document: try LoomCompiler.compile("Rect().fill(.accent)"), size: own, trust: .app), page = LoomHostView(frame: CGRect(origin: .zero, size: size))
        let box = SimpleLayer(frame: CGRect(x: 100, y: 100, width: 100, height: 100))
        box.addSublayer(host.layer)
        try XCTUnwrap(page.layer).addSublayer(box)
        try show(page)
        for step in 1...102 {
            let scale = CGFloat(step) / 103
            box.setAffineTransform(LoomTransform(scaleX: scale, y: scale))
            draw()
            XCTAssertEqual(try XCTUnwrap(shown("hosts").first { $0["hosts"] == .bool(true) }?["scaleX"]?.asDouble), Double(scale), accuracy: 1e-6)
            XCTAssertEqual((host.view.surface as? Screen)?.size, own, "\(scale)")
        }
    }

    func testADocumentAndAPaneKeepTheirSizeWhileTheirViewsGrow() throws {
        let page = LoomHostView(frame: CGRect(origin: .zero, size: size)), pane = Pane(frame: CGRect(x: 10, y: 10, width: 40, height: 20))
        let document = LoomView(document: try LoomCompiler.compile("Rect().fill(.accent)"), context: context(.standard), frame: CGRect(x: 100, y: 100, width: 40, height: 20), trust: .app)
        let views: [LoomHostView] = [pane, document]
        views.forEach(page.addSubview)
        try show(page)
        var time = LoomHostMotion.now()
        hold(LoomHostMotion.now, { time }) { LoomHostMotion.now = $0 }
        for view in views { LoomViewSlot(view).move(to: CGRect(origin: view.frame.origin, size: CGSize(width: 80, height: 60)), curve: LoomCurve(kind: .timing("linear"), duration: 0.4, delay: 0)) }
        time += 0.1
        draw()
        XCTAssertEqual(pane.places.last?.hasPrefix("10,10 80x60 in 10,10 "), true)
        let placed = try XCTUnwrap(shown("hosts").first { $0["hosts"] == .bool(true) })
        XCTAssertEqual(["clipWidth", "clipHeight", "width", "height", "ownWidth", "ownHeight"].map { Int((placed[$0]?.asDouble ?? 0).rounded()) }, [50, 30, 50, 30, 80, 60])
        XCTAssertEqual((document.surface as? Screen)?.size, CGSize(width: 80, height: 60))
    }

    func testALayerThatLeavesShrinksWithTheDocumentItHolds() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile("Rect().fill(.accent)"), size: CGSize(width: 40, height: 40), trust: .app), page = LoomHostView(frame: CGRect(origin: .zero, size: size))
        let box = SimpleLayer(frame: CGRect(x: 100, y: 100, width: 100, height: 100))
        host.layer.frame.origin = CGPoint(x: 20, y: 20)
        box.addSublayer(host.layer)
        try XCTUnwrap(page.layer).addSublayer(box)
        try show(page)
        var ends = 0
        let frames = LoomKeyframes(values: ["scale": [1, 0.01], "opacity": [1, 0]], duration: 0.4, repeatCount: 1, autoreverse: false, delay: 0, timing: .named("linear"))
        box.applyKeyframes(frames, LoomKeyframeMirrorOptions(maximumDuration: 1, maximumRepeats: 1, holdsLastFrame: true)) { [weak box] in
            box?.removeFromSuperlayer()
            ends += 1
        }
        draw(after: 0.2)
        let record = try XCTUnwrap(shown("hosts").first { $0["hosts"] == .bool(true) }), scale = try XCTUnwrap(record["scaleX"]?.asDouble)
        XCTAssertLessThan(scale, 0.6)
        XCTAssertGreaterThan(scale, 0.02)
        XCTAssertEqual(try XCTUnwrap(record["width"]?.asDouble), 40 * scale, accuracy: 1e-6)
        XCTAssertEqual(try XCTUnwrap(record["x"]?.asDouble), 150 - 30 * scale, accuracy: 1e-6)
        XCTAssertLessThan(try XCTUnwrap(record["opacity"]?.asDouble), 0.7)
        XCTAssertEqual((host.view.surface as? Screen)?.size, CGSize(width: 40, height: 40))
        settle()
        XCTAssertEqual(ends, 1)
        XCTAssertNil(box.superlayer)
        XCTAssertTrue(shown("hosts").allSatisfy { $0["hosts"] == .bool(false) })
    }

    func testAHostLaysOutItsSubviewsBeforeTheyAreDrawn() throws {
        final class Box: LoomHostView {
            var inset: CGFloat = 10
            override func layout() { subviews.first?.frame = bounds.insetBy(dx: inset, dy: inset) }
        }
        let box = Box(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        box.addSubview(LoomView(document: try LoomCompiler.compile("Rect().fill(.accent)"), context: context(.standard), frame: .zero))
        try show(box)
        XCTAssertEqual(shown("hosts").first { $0["hosts"] == .bool(true) }?["width"]?.asDouble, 80)
        box.inset = 20
        draw()
        XCTAssertEqual(shown("hosts").first { $0["hosts"] == .bool(true) }?["width"]?.asDouble, 80)
        box.needsLayout = true
        draw()
        XCTAssertEqual(shown("hosts").first { $0["hosts"] == .bool(true) }?["width"]?.asDouble, 60)
    }

    func testAViewThatLeavesSpeakingToItsSubviewsIsSilentAndTheyAreNot() throws {
        let outer = LoomView(document: try LoomCompiler.compile("Text(\"Outer\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 100))
        let inner = LoomView(document: try LoomCompiler.compile("Text(\"Inner\")"), context: context(.standard), frame: CGRect(x: 0, y: 50, width: 200, height: 40))
        outer.addSubview(inner)
        try show(outer)
        XCTAssertEqual(stage.screen.accessNodes().map(\.label), ["Outer", "Inner"])
        outer.usesAppKitAccessibility = true
        draw()
        XCTAssertEqual(stage.screen.accessNodes().map(\.label), ["Inner"])
    }

    func testAMinimalRevealMeetsItsEdgeInAWindowAndTheWheelEndsTheWait() throws {
        let source = "state count = 400\nScrollView { List(spacing: 0) { for i in range(count) key i { Rect().fill(\"#3366cc\").frame(height: 50).fillWidth().id(\"r\" + str(i)) } } }.fillWidth().fillHeight()"
        let view = try shownView(source)
        let list = try XCTUnwrap(view.firstScroll())
        var ended = 0
        func reveal(_ id: String, _ edge: String, _ previous: String? = nil) {
            view.revealMinimalWhenReady(id: id, edge: edge, previous: previous) { ended += 1 }
            rest()
        }
        func rest() {
            for _ in 0..<3 {
                RunLoop.main.run(until: Date().addingTimeInterval(0.02))
                draw(after: 0.5)
            }
        }
        func wheel() {
            scroll(200, 300, 0, -30, true)
            draw(after: 0.01)
            _ = stage.endScroll(.ended)
        }
        wheel()
        rest()
        XCTAssertGreaterThan(list.scrollOffset.y, 0)
        for (index, (id, edge, previous, offset)) in ([("r250", "top", nil, 12500), ("r100", "bottom", nil, 4450), ("r200", "top", "r199", 9950), ("r205", "bottom", nil, 9950), ("r0", "bottom", nil, 0)] as [(String, String, String?, CGFloat)]).enumerated() {
            reveal(id, edge, previous)
            XCTAssertEqual(ended, index + 1, id)
            XCTAssertEqual(list.scrollOffset.y, offset, id)
            XCTAssertNotNil(view.element(id: id))
        }
        reveal("r500", "bottom")
        view.updateNow()
        rest()
        XCTAssertEqual(ended, 5)
        view.runtime.set("count", .int(600))
        rest()
        XCTAssertEqual(ended, 6)
        XCTAssertEqual(list.scrollOffset.y, 24450)
        reveal("r900", "bottom")
        XCTAssertEqual(ended, 6)
        wheel()
        XCTAssertEqual(ended, 7)
    }

    func testAHostedDocumentKeepsTheLimitsOfItsHost() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect().frame(width: 40, height: 40)"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        XCTAssertNil((view.surface as? Screen)?.effectBudget)
        view.effectBudget = .plugin
        XCTAssertEqual((view.surface as? Screen)?.effectBudget, .plugin)
    }

    private func word(_ word: String, of element: Element, in view: LoomView) throws -> CGPoint {
        let screen = try XCTUnwrap(view.surface as? Screen), text = screen.type.selectable(element), range = try XCTUnwrap(text.text.bytes((text.text as NSString).range(of: word)))
        let rect = try XCTUnwrap(text.selectionRects(range).first), origin = view.rect(of: element).origin
        return view.convert(CGPoint(x: origin.x + rect.midX, y: origin.y + rect.midY), to: nil)
    }

    private func press(_ p: CGPoint, clicks: UInt32 = 1, button: UInt32 = 0, moveFirst: Bool = false) {
        for kind in UInt32(moveFirst ? 0 : 1)...2 { mouse(kind, Float(p.x), Float(p.y), button, clicks, 0) }
        draw()
    }

    private func viewOfSelectableText(_ context: LoomUIContext) throws -> (view: LoomView, body: Element) {
        prepareDesktopText()
        let view = try shownView("""
        VStack(alignment: .leading, spacing: 10) {
            Text("Read **the** [guide](https://example.com/guide) today", markdown: true).selectable().font(size: 14).id("body")
            Rect().frame(width: 100, height: 20).onTap { emit("tapped") }.id("button")
        }
        """, CGRect(x: 20, y: 30, width: 360, height: 200), context: context)
        return (view, try XCTUnwrap(view.element(id: "body")))
    }

    func testCopyingFromTheWindowGoesThroughTheCopiersOfTheView() throws {
        let (view, body) = try viewOfSelectableText(LoomUIContext(theme: .light, localize: { $0 })), screen = try XCTUnwrap(view.surface as? Screen)
        var visible: [String] = [], rich: [NSAttributedString] = [], plain: [String] = []
        hold(Screen.copy, { visible.append($0); return true }) { Screen.copy = $0 }
        let today = try word("today", of: body, in: view)
        press(today, clicks: 2)
        XCTAssertEqual(view.selectedText, "today")
        try press("c", 18)
        XCTAssertEqual(visible, ["today"])
        view.copyText = { plain.append($0); return true }
        try press("c", 18)
        XCTAssertEqual(plain, ["today"])
        view.copyAttributedText = { rich.append($0); return true }
        try press("c", 18)
        XCTAssertEqual(rich.map(\.string), ["today"])
        XCTAssertEqual(LoomFont.attribute(rich.first?.attribute(.font, at: 0, effectiveRange: nil))?.pointSize, 14)
        press(today, button: 1)
        XCTAssertNotNil(screen.openMenu)
        screen.choose(.copy)
        XCTAssertEqual(rich.map(\.string), ["today", "today"])
        XCTAssertEqual([visible, plain], [["today"], ["today"]])
        view.setTextSelection(body, NSRange(location: 5, length: 9))
        let mixed = try XCTUnwrap(view.selectedAttributedText)
        XCTAssertEqual(mixed.string, "the guide")
        XCTAssertEqual([0, 4].map { LoomFont.attribute(mixed.attribute(.font, at: $0, effectiveRange: nil))?.isBold }, [true, false])
        XCTAssertEqual([0, 4].map { mixed.attribute(.link, at: $0, effectiveRange: nil) != nil }, [false, true])
    }

    func testASecondaryPressOpensTheTextMenuOfTheApp() throws {
        var context = LoomUIContext(theme: .light, localize: { $0 }), menus: [LoomTextMenu] = []
        context.textMenu = { menus.append($1) }
        let (view, body) = try viewOfSelectableText(context), screen = try XCTUnwrap(view.surface as? Screen), today = try word("today", of: body, in: view)
        press(try word("guide", of: body, in: view), button: 1)
        XCTAssertEqual(menus.map(\.text), ["guide"])
        XCTAssertEqual(menus.first?.link, "https://example.com/guide")
        XCTAssertEqual((menus.first?.linkValue as? LoomUI.LoomMarkdownLink)?.target, "https://example.com/guide")
        XCTAssertEqual(menus.first?.event.eventKind, .secondaryDown)
        XCTAssertEqual(view.selectedText, "guide")
        press(today, button: 1)
        XCTAssertEqual(menus.map(\.text), ["guide", "guide"])
        XCTAssertNil(menus.last?.link)
        view.clearTextSelection()
        press(today, button: 1)
        XCTAssertEqual(menus.count, 2)
        press(today, clicks: 2)
        view.originalTextForCopy = { _ in NSAttributedString(string: "Read the guide today", attributes: [.underlineStyle: 1]) }
        view.selectionOnlyTextMenu = { $0 === body }
        press(today, button: 1)
        XCTAssertEqual(menus.last?.selectionRange, NSRange(location: 15, length: 5))
        XCTAssertEqual(menus.last?.selectionOnly, true)
        XCTAssertEqual(menus.last?.attributedText?.attribute(.underlineStyle, at: 0, effectiveRange: nil) as? Int, 1)
        XCTAssertNil(screen.openMenu)
        view.textMenu = nil
        press(today, button: 1)
        XCTAssertNotNil(screen.openMenu)
        XCTAssertEqual(menus.count, 3)
    }

    func testAPressHasItsEventUntilTheDocumentHasAnswered() throws {
        let view = try shownView("Rect().frame(width: 100, height: 40).onTap { emit(\"tap\") }.onMenu { emit(\"menu\") }.id(\"button\")")
        var kinds: [[LoomEventKind?]] = []
        view.onEmit = { [unowned view] _, _ in kinds.append([view.activationEvent?.eventKind, view.menuEvent?.eventKind]) }
        let frame = view.renderedFrame(try XCTUnwrap(view.element(id: "button"))), point = view.convert(CGPoint(x: frame.midX, y: frame.midY), to: nil)
        try press("tab")
        try press("menu")
        press(point)
        press(point, button: 1)
        XCTAssertEqual(kinds, [[.secondaryDown, .secondaryDown], [.primaryUp, nil], [.secondaryDown, .secondaryDown]])
        XCTAssertNil(view.activationEvent)
        XCTAssertNil(view.menuEvent)
    }

    func testATextPressTakesTheFocusAndLosingItClearsTheSelection() throws {
        let (view, body) = try viewOfSelectableText(LoomUIContext(theme: .light, localize: { $0 })), today = try word("today", of: body, in: view)
        var focus: [Bool] = [], events: [String] = []
        view.onKeyboardFocus = { focus.append($0) }
        view.onEmit = { name, _ in events.append(name) }
        press(today, clicks: 2)
        XCTAssertTrue(view.window?.focusTarget === view)
        XCTAssertEqual(view.selectedText, "today")
        view.preservesTextSelectionOnPress = { $0 === body && $1.style.id == "button" }
        try click("button", in: view)
        XCTAssertEqual(view.selectedText, "today")
        view.preservesTextSelectionOnPress = nil
        try click("button", in: view)
        XCTAssertNil(view.selectedText)
        XCTAssertEqual(events, ["tapped", "tapped"])
        press(today, clicks: 2)
        XCTAssertEqual(view.selectedText, "today")
        view.window?.makeFirstResponder(nil)
        XCTAssertNil(view.selectedText)
        XCTAssertEqual(focus, [true, false])
    }

    func testAPressFocusesAPlainViewUnlessItDeclines() throws {
        func plain(_ y: Double) throws -> (view: LoomView, point: CGPoint) {
            let view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), frame: CGRect(x: 0, y: y, width: 200, height: 40), trust: .app)
            return (view, CGPoint(x: 100, y: y + 20))
        }
        let (view, spot) = try plain(0), (other, place) = try plain(60), (silent, corner) = try plain(120)
        var heard: [Bool] = [], quiet: [Bool] = []
        view.onKeyboardFocus = { heard.append($0) }
        silent.onKeyboardFocus = { quiet.append($0) }
        silent.acceptsFocus = false
        try show(view)
        window.root.addSubview(other)
        window.root.addSubview(silent)
        settle()
        press(spot)
        press(spot)
        XCTAssertTrue(window.focusTarget === view)
        XCTAssertEqual(heard, [true])
        press(corner)
        XCTAssertTrue(window.focusTarget === view)
        XCTAssertEqual(quiet, [])
        other.preservesPointerFocus = { _ in true }
        press(place)
        XCTAssertTrue(window.focusTarget === view)
        other.preservesPointerFocus = nil
        press(place)
        XCTAssertTrue(window.focusTarget === other)
        XCTAssertEqual(heard, [true, false])
        press(spot)
        window.makeFirstResponder(nil)
        XCTAssertEqual(heard, [true, false, true, false])
    }

    func testAViewTellsWhenItsFieldHoldsUnfinishedText() throws {
        let source = "state name = \"\"\nVStack(alignment: .leading, spacing: 0) { TextField(\"Name\", text: $name).frame(width: 200, height: 30).id(\"name\") VStack { Rect().frame(width: 200, height: 200).id(\"spot\") } }"
        let view = try shownView(source)
        try click("name", in: view)
        XCTAssertEqual(view.focusedFieldId, "name")
        XCTAssertFalse(window.focusTarget === view)
        XCTAssertFalse(view.isComposingText)
        let surface = try XCTUnwrap(view.surface as? Screen), session = try XCTUnwrap(surface.editorSession)
        surface.edit(1, session: session, range: nil, text: "に", selected: 1..<1)
        XCTAssertEqual(surface.editorSession, session)
        XCTAssertTrue(view.isComposingText)
        surface.edit(0, session: session, range: nil, text: "日", selected: nil)
        XCTAssertEqual(view.runtime.value(of: "name"), .string("日"))
        XCTAssertFalse(view.isComposingText)
        try click("spot", in: view)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(window.focusTarget === view)
        let editor = LoomTypesetEditor()
        editor.attach(to: view)
        editor.mark("に", selecting: NSRange(location: 1, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(view.isComposingText)
        editor.unmark()
        XCTAssertFalse(view.isComposingText)
    }

    func testTheFocusFollowsTheTextThatIsSelectedAndTheEditorThatIsPressed() throws {
        let (view, body) = try viewOfSelectableText(LoomUIContext(theme: .light, localize: { $0 })), today = try word("today", of: body, in: view)
        let (plain, editor) = try plainEditor(at: 300)
        press(CGPoint(x: 60, y: 320))
        XCTAssertTrue(window.focusTarget === plain)
        press(today)
        XCTAssertTrue(window.focusTarget === plain)
        press(today, clicks: 2)
        XCTAssertTrue(window.focusTarget === view)
        try press("c", 18)
        press(CGPoint(x: 60, y: 320))
        XCTAssertTrue(window.focusTarget === plain)
        XCTAssertNil(view.selectedText)
        editor.select(NSRange(location: 0, length: 3))
        try press("c", 18)
        XCTAssertEqual(copied, ["today", "one"])

        editor.detach()
        editor.attach(to: view)
        window.makeFirstResponder(view)
        view.setTextSelection(body, NSRange(location: 0, length: 4))
        try press("c", 18)
        editor.select(NSRange(location: 0, length: 0))
        try press("c", 18)
        XCTAssertEqual(copied, ["today", "one", "one", "Read"])
    }

    func testTheCopyKeysReachTheSelectionAHostKeeps() throws {
        let (view, _) = try viewOfSelectableText(LoomUIContext(theme: .light, localize: { $0 }))
        var held = true, copies = 0
        view.hostedTextSelection = LoomHostedTextSelection(hasSelection: { held }, copy: { copies += 1 }, clear: { held = false })
        try press("c", 18)
        XCTAssertEqual(copies, 0)
        view.window?.makeFirstResponder(view)
        try press("c", 18)
        XCTAssertEqual(copies, 1)
        view.window?.makeFirstResponder(nil)
        XCTAssertFalse(held)
    }

    func testAHostFollowsTheCardUnderThePointer() throws {
        let source = "ZStack { Rect().fill(\"#ff0000\").frame(width: 200, height: 100).pointerTransform(reference: \"card\", pitch: 6, yaw: 6, perspective: 800).id(\"face\") }.frame(width: 200, height: 100).id(\"card\")"
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 100, y: 100, width: 200, height: 100), trust: .app)
        XCTAssertNil(view.pointerState(of: "face"))
        try show(view)
        var states: [LoomPointerState] = []
        let stop = view.observePointer { view.pointerState(of: "face").map { states.append($0) } }
        XCTAssertEqual(view.pointerState(of: "face"), LoomPointerState())
        XCTAssertNil(view.pointerState(of: "card"))
        mouse(0, 250, 125, 0, 0, 0)
        for _ in 0..<300 { draw(after: 1.0 / 60) }
        XCTAssertGreaterThan(states.count, 10)
        XCTAssertEqual(states.map(\.x), states.map(\.x).sorted())
        let state = try XCTUnwrap(view.pointerState(of: "face"))
        XCTAssertEqual(state, states.last)
        XCTAssertEqual([state.x, state.y, state.hover, state.roll], [0.5, -0.5, 1, 0])
        XCTAssertEqual(state.pitch, 3 * .pi / 180, accuracy: 1e-12)
        XCTAssertEqual(state.yaw, 3 * .pi / 180, accuracy: 1e-12)
        let heard = states.count
        draw(after: 1.0 / 60)
        XCTAssertEqual(states.count, heard)
        view.setPointerRoll(0.2, reference: "card")
        XCTAssertEqual(states.count, heard + 1)
        XCTAssertEqual(states.last?.roll, 0.2)
        XCTAssertEqual(try XCTUnwrap(states.last).yaw, 3 * .pi / 180 + 0.2, accuracy: 1e-12)
        stop()
        view.setPointerRoll(0, reference: "card")
        XCTAssertEqual(states.count, heard + 1)
    }

    func testAnObservedCardAtRestAsksForNoFrames() throws {
        let source = "ZStack { Rect().fill(\"#ff0000\").frame(width: 200, height: 100).pointerTransform(reference: \"card\", pitch: 6, yaw: 6, perspective: 800).id(\"face\") }.frame(width: 200, height: 100).id(\"card\")"
        let view = try shownView(source, CGRect(x: 100, y: 100, width: 200, height: 100))
        let card = try XCTUnwrap(view.surface as? Screen), screens = [stage.screen, card]
        var heard = 0
        let stop = view.observePointer { heard += 1 }
        defer { stop() }
        func rests(line: UInt = #line) {
            for screen in screens {
                XCTAssertNil(screen.painter.wake, line: line)
                XCTAssertNil(screen.painter.paced, line: line)
                XCTAssertNil(screen.clock.next, line: line)
                XCTAssertFalse(screen.awaitsFrame, line: line)
            }
            XCTAssertFalse(LoomHostMotion.isRunning, line: line)
        }
        draw(after: 1)
        rests()
        mouse(0, 250, 125, 0, 0, 0)
        draw(after: 1.0 / 60)
        XCTAssertNotNil(card.painter.wake)
        for _ in 0..<300 { draw(after: 1.0 / 60) }
        rests()
        let last = heard
        XCTAssertGreaterThan(last, 10)
        mouse(0, 250, 125, 0, 0, 0)
        rests()
        for _ in 0..<5 { draw(after: 1) }
        rests()
        view.setPointerRoll(0, reference: "card")
        rests()
        XCTAssertEqual(heard, last)
        view.setPointerRoll(0.2, reference: "card")
        XCTAssertTrue(card.awaitsFrame)
        draw(after: 1.0 / 60)
        rests()
        view.setPointerRoll(0.2, reference: "card")
        rests()
        XCTAssertEqual(heard, last + 1)
    }

    func testFreezesAndSuspendsPointerTransformsMatchTheHostRules() throws {
        let source = "ZStack { Rect().fill(\"#ff0000\").frame(width: 200, height: 100).pointerTransform(reference: \"card\", pitch: 6.5, yaw: 6.5, perspective: 800, returnSpring: 0).id(\"face\") }.frame(width: 200, height: 100).id(\"card\")"
        let view = try shownView(source, CGRect(x: 100, y: 100, width: 200, height: 100))
        let card = try XCTUnwrap(view.surface as? Screen)
        mouse(0, 290, 110, 0, 0, 0)
        for _ in 0..<12 { draw(after: 1.0 / 60) }
        let held = try XCTUnwrap(view.pointerState(of: "face"))
        XCTAssertGreaterThan(held.hover, 0)
        XCTAssertGreaterThan(held.x, 0)
        view.freezesPointerTransforms = true
        draw(after: 1.0 / 60)
        XCTAssertNil(card.painter.wake)
        mouse(0, 110, 190, 0, 0, 0)
        XCTAssertFalse(card.awaitsFrame)
        for _ in 0..<60 { draw(after: 1.0 / 60) }
        XCTAssertEqual(view.pointerState(of: "face"), held)
        view.freezesPointerTransforms = false
        XCTAssertTrue(card.awaitsFrame)
        for _ in 0..<240 { draw(after: 1.0 / 60) }
        let resumed = try XCTUnwrap(view.pointerState(of: "face"))
        XCTAssertLessThan(resumed.x, 0)
        XCTAssertGreaterThan(resumed.y, 0)
        XCTAssertEqual(resumed.hover, 1, accuracy: 0.01)
        view.suspendsPointerTransforms = true
        XCTAssertTrue(card.awaitsFrame)
        for _ in 0..<300 { draw(after: 1.0 / 60) }
        XCTAssertEqual(try XCTUnwrap(view.pointerState(of: "face")).hover, 0)
        XCTAssertNil(card.painter.wake)
        mouse(0, 290, 110, 0, 0, 0)
        XCTAssertFalse(card.awaitsFrame)
        for _ in 0..<60 { draw(after: 1.0 / 60) }
        XCTAssertEqual(try XCTUnwrap(view.pointerState(of: "face")).hover, 0)
        view.suspendsPointerTransforms = false
        for _ in 0..<5 { draw(after: 1.0 / 60) }
        XCTAssertEqual(try XCTUnwrap(view.pointerState(of: "face")).hover, 0)
        mouse(0, 290, 110, 0, 0, 0)
        for _ in 0..<120 { draw(after: 1.0 / 60) }
        XCTAssertGreaterThan(try XCTUnwrap(view.pointerState(of: "face")).hover, 0.5)
        view.isHidden = true
        XCTAssertEqual(try XCTUnwrap(view.pointerState(of: "face")).hover, 0)
    }

    func testAHostedDocumentLeavesThePointerToItsHost() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect().frame(width: 40, height: 40)"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 100, y: 100, width: 40, height: 40), trust: .app)
        var points: [CGPoint] = [], wheels = 0
        view.onHostPrimaryPointer = { event, point in
            points.append(point)
            return event.eventKind == .primaryDown
        }
        view.onHostScrollWheel = { _ in
            wheels += 1
            return true
        }
        try show(view)
        XCTAssertTrue(stage.takesMouse(1, CGPoint(x: 110, y: 120), button: 0))
        XCTAssertFalse(stage.takesMouse(2, CGPoint(x: 110, y: 120), button: 0))
        XCTAssertFalse(stage.takesMouse(1, CGPoint(x: 10, y: 10), button: 0))
        XCTAssertEqual(points, [CGPoint(x: 10, y: 20), CGPoint(x: 10, y: 20)])
        XCTAssertTrue(stage.takesScroll(CGPoint(x: 110, y: 120), dx: 0, dy: 5))
        XCTAssertEqual(wheels, 1)
    }

    private func hosted(_ source: String, _ frame: CGRect? = nil, context custom: LoomUIContext? = nil, initialState: [String: Value] = [:], hostTextRegistry: LoomHostText? = nil) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), context: custom ?? context(.standard), initialState: initialState, frame: frame ?? CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: hostTextRegistry)
    }

    private func shownView(_ source: String, _ frame: CGRect? = nil, context: LoomUIContext? = nil, initialState: [String: Value] = [:], hostTextRegistry: LoomHostText? = nil) throws -> LoomView {
        let view = try hosted(source, frame, context: context, initialState: initialState, hostTextRegistry: hostTextRegistry)
        try show(view)
        return view
    }

    private func scrollAndPress(_ p: CGPoint) {
        stage.screen.scroll(p, dx: 0, dy: -30, precise: true)
        stage.screen.click(p)
    }

    func testAViewThatDeclinesThePointerLeavesWheelAndPressToTheViewBelow() throws {
        let list = try hosted(#"Scroll { VStack { for i in range(40) key i { Rect().fillWidth().frame(height: 50).onTap { emit("tap", i) } } } }.id("feed").fillWidth().fillHeight()"#)
        let cover = try hosted("Rect().frame(width: 40, height: 40)"), holder = LoomHostView(frame: CGRect(origin: .zero, size: size))
        var taps = 0, declines = true
        list.onEmit = { _, _ in taps += 1 }
        cover.hostHitTest = { _, fallback in declines ? nil : fallback() }
        [list, cover].forEach(holder.addSubview)
        try show(holder)
        let feed = try XCTUnwrap(list.scrollElement(id: "feed")), p = CGPoint(x: 200, y: 300)
        scrollAndPress(p)
        XCTAssertEqual([feed.scrollOffset.y, CGFloat(taps)], [30, 1])
        declines = false
        scrollAndPress(p)
        XCTAssertEqual([feed.scrollOffset.y, CGFloat(taps)], [30, 1])
    }

    func testAViewThatLetsUnpaintedPointsThroughKeepsPressAndWheelOverWhatItShows() throws {
        let list = try hosted(#"Scroll { VStack { for i in range(40) key i { Rect().fillWidth().frame(height: 50).onTap { emit("tap", i) } } } }.id("feed").fillWidth().fillHeight()"#)
        let cover = try hosted("""
        state name = ""
        ZStack(alignment: .topLeading) {
            TextField(text: $name).frame(width: 100, height: 40).id("field")
            Rect().frame(width: 100, height: 40).margin(top: 50)
            Spacer().frame(width: 100, height: 40).margin(top: 100).onPress { if pressed { emit("press") } }
            Scroll { Spacer().frame(height: 200) }.id("pane").frame(width: 100, height: 40).margin(top: 150)
        }.frame(width: \(Int(size.width)), height: \(Int(size.height)))
        """)
        let holder = LoomHostView(frame: CGRect(origin: .zero, size: size))
        var taps = 0, presses = 0
        list.onEmit = { _, _ in taps += 1 }
        cover.onEmit = { _, _ in presses += 1 }
        (cover.passesThroughUnpainted, cover.backgroundToken) = (true, "clear")
        [list, cover].forEach(holder.addSubview)
        try show(holder)
        let feed = try XCTUnwrap(list.scrollElement(id: "feed")), pane = try XCTUnwrap(cover.scrollElement(id: "pane"))
        func use(_ y: CGFloat) -> [CGFloat] {
            let p = CGPoint(x: 50, y: y)
            scrollAndPress(p)
            return [feed.scrollOffset.y, pane.scrollOffset.y, CGFloat(taps), CGFloat(presses)]
        }
        XCTAssertEqual(use(20), [0, 0, 0, 0])
        XCTAssertEqual((cover.surface as? Screen)?.rustFieldElement?.style.id, "field")
        XCTAssertEqual(use(70), [0, 0, 0, 0])
        XCTAssertEqual(use(120), [0, 0, 0, 1])
        XCTAssertEqual(use(170), [0, 30, 0, 1])
        XCTAssertEqual(use(300), [30, 30, 1, 1])
    }

    func testAHostFindsAnElementWhereAPressReachesIt() throws {
        let view = try shownView("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).transform(matrix: [1, 0, 0, 1, 200, 0]).onTap { emit("tap") }
        }.frame(width: 400, height: 600)
        """)
        var taps = 0
        view.onEmit = { _, _ in taps += 1 }
        for (x, reached) in [(20, false), (220, true)] as [(CGFloat, Bool)] {
            let p = CGPoint(x: x, y: 20)
            XCTAssertEqual(view.interactiveElement(at: p) != nil, reached)
            XCTAssertEqual(view.click(at: p), reached)
            stage.screen.click(p)
            XCTAssertEqual(taps, reached ? 2 : 0)
        }
    }

    func testOnlyTheBackgroundOfAWindowMovesIt() throws {
        let source = #"VStack(spacing: 0) { Rect().frame(width: 400, height: 50); Text("Tap").frame(width: 400, height: 50).onTap { emit("tap") }; Scroll { Rect().frame(width: 100, height: 900) }.frame(width: 400, height: 100) }.frame(width: 400, height: 600)"#
        try show(hosted(source))
        XCTAssertEqual([225, 275, 350].map { stage.screen.isBackground(at: CGPoint(x: 200, y: $0)) }, [true, false, false])
    }

    func testAHostHearsThePointerOverItsDocumentAndTheDragsOfItsPress() throws {
        hold(Screen.isWindowActive, { true }) { Screen.isWindowActive = $0 }
        let view = try shownView("Rect().frame(width: 40, height: 40)", CGRect(x: 100, y: 100, width: 40, height: 40))
        var heard: [String] = []
        view.onHostPointerMove = { heard.append($0.map { "\(Int($0.x)),\(Int($0.y))" } ?? "gone") }
        view.onHostPrimaryPointer = { event, point in
            heard.append("\(event.eventKind) \(Int(point.x))")
            return event.eventKind != .primaryDown
        }
        func after(_ kind: UInt32, _ x: CGFloat, held: UInt32 = 0, taken: Bool = false, line: UInt = #line) -> [String] {
            heard = []
            XCTAssertEqual(stage.takesMouse(kind, CGPoint(x: x, y: 120), button: held), taken, line: line)
            return heard
        }
        XCTAssertEqual(after(0, 110), ["10,20"])
        XCTAssertEqual(after(0, 90), ["gone"])
        XCTAssertEqual(after(0, 110), ["10,20"])
        XCTAssertEqual(after(3, 110), ["gone"])
        XCTAssertFalse(window.root.bounds.contains(window.mouseLocationOutsideOfEventStream))
        XCTAssertEqual(after(1, 110), ["primaryDown 10"])
        XCTAssertEqual(after(0, 90, held: 1, taken: true), ["primaryDragged -10"])
        XCTAssertEqual(after(2, 90, taken: true), ["primaryUp -10"])
        view.tracksPointerDuringDrag = true
        XCTAssertEqual(after(1, 90), [])
        XCTAssertEqual(after(0, 110, held: 1), ["10,20"])
        XCTAssertEqual(after(0, 120, held: 1), [])
        XCTAssertEqual(after(0, 90, held: 2), ["gone"])
    }

    func testAWindowHearsWhichButtonAMoveHoldsAndThatThePointerLeft() throws {
        try show(LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 40, height: 40), trust: .app))
        let kinds: [LoomEventKind] = [.moved, .primaryDragged, .secondaryDragged, .otherDragged, .primaryDown, .primaryUp, .secondaryDown, .secondaryUp, .exited, .exited]
        let inside = CGPoint(x: 10, y: 10), outside = CGPoint(x: -5, y: 10)
        let events: [(kind: UInt32, button: UInt32)] = [(0, 0), (0, 1), (0, 2), (0, 3), (1, 0), (2, 0), (1, 1), (2, 1), (3, 0), (3, 0)]
        var heard: [LoomEventKind] = [], places: [CGPoint] = []
        let monitor = LoomPortableInput.shared.monitor(Set(kinds)) { event in
            heard.append(event.eventKind)
            places.append(event.locationInWindow)
            return true
        }
        defer { monitor.cancel() }
        let taken = events.enumerated().map { index, event in stage.takesMouse(event.kind, index < 9 ? inside : outside, button: event.button) }
        XCTAssertEqual(heard, kinds)
        XCTAssertEqual(places, Array(repeating: inside, count: 8) + [CGPoint(x: -1, y: -1), outside])
        XCTAssertEqual(taken, kinds.map { $0 != .exited })
    }

    func testAWindowHearsWhenAModifierGoesDownAndUp() throws {
        try show(LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 40, height: 40), trust: .app))
        var heard: [LoomModifierFlags] = [], handled: [LoomModifierFlags] = []
        let monitor = LoomPortableInput.shared.monitor([.modifiersChanged]) { event in
            heard.append(event.eventModifiers)
            return false
        }
        defer { monitor.cancel() }
        window.router.setPointer(.modifiersChanged, with: self, priority: .low) { event in
            handled.append(event.eventModifiers)
            return .invoked
        }
        XCTAssertFalse(stage.takesMouse(3, CGPoint(x: 30, y: 10), button: 0))
        let pointer = LoomPortableInput.shared.pointer
        for mask: UInt32 in [18, 19, 18, 0, 4, 0] { key(1, 0, mask) }
        XCTAssertEqual(heard, [.control, [.control, .shift], .control, [], .option, []])
        XCTAssertEqual(handled, heard)
        XCTAssertEqual(LoomPortableInput.shared.pointer, pointer)
        XCTAssertEqual(LoomPortableInput.shared.modifiers, [])
    }

    func testAHostHearsThePointerOverAPaneInsideItsView() throws {
        let window = LoomViewWindow(size: CGSize(width: 200, height: 100)), sheet = TestSheet(frame: CGRect(x: 10, y: 20, width: 50, height: 50))
        let views = try (0..<2).map { _ in LoomView(document: try LoomCompiler.compile("Rect()"), context: context(.standard), frame: window.root.bounds, trust: .app) }
        var heard: [String] = []
        for (index, view) in views.enumerated() {
            view.onHostPointerMove = { heard.append("\(index) " + ($0.map { "\(Int($0.x))" } ?? "gone")) }
            window.root.addSubview(view)
        }
        views[1].addSubview(sheet)
        hold(Screen.isWindowActive, { true }) { Screen.isWindowActive = $0 }
        try openWindow("Pane", in: window)
        stage.arrange(in: CGSize(width: 200, height: 100), scale: 1, time: 0)
        for x: Float in [100, 20, 30] { mouse(0, x, 30, 0, 0, 0) }
        XCTAssertEqual(sheet.log, ["mouse 0 10,10", "mouse 0 20,10"])
        XCTAssertEqual(heard, ["1 100", "1 20", "1 30"])
    }

    func testAHostGetsThePictureOfAnElementOverTheGroundOfItsView() throws {
        let source = """
        state low = 5
        VStack(spacing: 0, alignment: .leading) {
            Rect().fill("#0000ff").frame(width: 30, height: 8)
            VStack(spacing: 0, alignment: .leading) { Rect().fill("#ff0000").frame(width: 10, height: low) Spacer() }.frame(width: 10, height: 20).id("part")
        }
        """
        let view = try shownView(source, CGRect(x: 10, y: 10, width: 30, height: 28))
        view.backgroundToken = "accent"
        let ground = view.shownColor, part = try XCTUnwrap(view.renderedImage(ofElement: "part", scale: 2))
        XCTAssertEqual(part.frame, view.rect(of: try XCTUnwrap(view.element(id: "part"))))
        XCTAssertEqual([part.image.width, part.image.height], [20, 40])
        XCTAssertEqual(pixel(part.image, 3, 4), [0, 0, 255, 255])
        for row in [20, 36] { XCTAssertEqual(pixel(part.image, 3, row), bytes(of: ground)) }
        let preview = LoomView(document: view.runtime.document, theme: view.theme, environment: view.runtime.environment, initialState: ["low": .int(15)], frame: view.bounds, trust: .app, startsSources: false, rendersInitially: false)
        preview.backgroundToken = "clear"
        let other = try XCTUnwrap(preview.renderedImage(ofElement: "part", scale: 2)?.image)
        XCTAssertEqual([4, 20, 34].map { pixel(other, 3, $0) }, [[0, 0, 255, 255], [0, 0, 255, 255], [0, 0, 0, 0]])
        view.runtime.set("low", .int(15))
        let whole = try XCTUnwrap(view.renderedImage(of: view.bounds, scale: 1))
        XCTAssertEqual([4, 20].map { pixel(whole, 3, $0) }, [[255, 0, 0, 255], [0, 0, 255, 255]])
    }

    func testAPictureForTheHostLeavesOutWhatIsHiddenAndKeepsProtectedContentIn() throws {
        let source = """
        state hides = false
        state protects = false
        Rect().fill("#0000ff").fillWidth().fillHeight().hidden(hides).preventsCapture(protects)
        """
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 8, height: 6))
        view.backgroundToken = "accent"
        let ground = view.shownColor
        func first() -> [UInt8]? { view.renderedImage(of: view.bounds, scale: 1).map { Array($0.pixels.prefix(4)) } }
        XCTAssertEqual(first(), [255, 0, 0, 255])
        view.runtime.set("hides", .bool(true))
        XCTAssertEqual(first(), bytes(of: ground))
        view.runtime.set("hides", .bool(false))
        view.runtime.set("protects", .bool(true))
        XCTAssertNil(first())
        view.runtime.set("protects", .bool(false))
        XCTAssertEqual(first(), [255, 0, 0, 255])
        hold(Desktop.drawsFrames, false) { Desktop.drawsFrames = $0 }
        XCTAssertNil(first())
    }

    func testTheClearButtonOfASearchFieldIsSpoken() throws {
        let chrome = "state shown = true\non searchChrome(value, animated) { }\nHStack(spacing: 0) { Media(\"search.editor\").fillWidth().height(30); if shown { Rect().frame(width: 20, height: 20).accessibility(role: \"none\").id(\"search-clear\") } }"
        let (field, presentation) = try shownSearchField(chrome, origin: CGPoint(x: 40, y: 20))
        func clear() -> Access.Node? { stage.screen.accessNodes().first { $0.label == "Clear" } }
        field.setString("ab")
        settle()
        XCTAssertNil(clear())
        field.clearAccessibilityLabel = "Clear"
        XCTAssertEqual(clear()?.role, .button)
        XCTAssertEqual(clear()?.frame, CGRect(x: 220, y: 25, width: 20, height: 20))
        XCTAssertEqual(stage.screen.accessNodes().filter { $0.text != nil }.map(\.value), ["ab"])
        presentation.runtime.set("shown", .bool(false))
        settle()
        XCTAssertNil(clear())
        presentation.runtime.set("shown", .bool(true))
        settle()
        for state in [LoomSearchField.State.focus, .none] {
            try perform(.press, on: "Clear")
            settle()
            XCTAssertTrue(field.query.isEmpty && field.state == state)
        }
        XCTAssertNil(clear())
    }

    private func shownSearchField(_ chrome: String = "state chrome = null\non searchChrome(value, animated) { chrome = value }\non searchResize(animated) { }\non searchPointerDown(x, y) { }\non searchPointerUp(x, y) { }\nMedia(\"search.editor\").fillWidth().fillHeight().id(\"editor\")", origin: CGPoint = .zero, onEditCommand: ((LoomFieldCommand) -> Bool)? = nil) throws -> (LoomSearchField, LoomView) {
        let image = try XCTUnwrap(LoomBitmap.image([UInt8](repeating: 255, count: 16), width: 2, height: 2, bytesPerRow: 8, space: LoomRasterSpace.sRGB))
        let field = LoomSearchField(frame: CGRect(x: 0, y: 0, width: 200, height: 30),
                                    style: .init(background: .clear, searchImage: image, clearImage: image, placeholder: "Search", textColor: .black, placeholderColor: .black))
        let presentation = field.makeLoomPresentation(document: try LoomCompiler.compile(chrome))
        presentation.frame = CGRect(origin: origin, size: CGSize(width: 200, height: 30))
        try show(presentation)
        field.onEditCommand = onEditCommand
        field.focus()
        return (field, presentation)
    }

    func testLettersTypedInTheWindowAreTheQueryOfTheFocusedSearchField() throws {
        let (field, _) = try shownSearchField()
        settle()
        for letter in ["l", "a", "b"] { typeText(0, session: 0, text: letter) }
        settle()
        XCTAssertEqual(field.query, "lab")
    }

    func testTheCommandKeysOfASearchFieldReachItsApp() throws {
        var asked: [LoomFieldCommand] = [], takesThem = true
        let (field, _) = try shownSearchField { asked.append($0); return takesThem }
        settle()
        let typed = try XCTUnwrap((field.textInput as? LoomViewInput)?.view?.surface as? Screen)
        typed.type(" ")
        settle()
        XCTAssertEqual([field.query, typed.painter.field?.edit.text], ["", ""])
        typed.type("a")
        typed.type(" ")
        settle()
        XCTAssertEqual([field.query, typed.painter.field?.edit.text], ["a", "a "])
        field.setString("ab")
        settle()
        try pressAndSettle("end")
        for name in ["backspace", "enter", "escape"] { try pressAndSettle(name) }
        XCTAssertEqual(asked, [.deleteBackward, .submit, .cancel])
        XCTAssertEqual([field.query, field.state == .focus ? "focus" : "none"], ["ab", "focus"])
        takesThem = false
        try pressAndSettle("backspace")
        XCTAssertEqual(field.query, "a")
        try pressAndSettle("backspace", 4)
        try pressAndSettle("backspace", 8 | 16)
        XCTAssertEqual(asked, [.deleteBackward, .submit, .cancel, .deleteBackward])
        let editor = try XCTUnwrap((field.textInput as? LoomViewInput)?.view?.surface as? Screen)
        XCTAssertTrue(editor.imeSetComposingText("ni", cursor: 1, session: try XCTUnwrap(editor.painter.field?.editor.sessionID)))
        settle()
        try pressAndSettle("escape")
        XCTAssertEqual(asked.count, 4)
        XCTAssertEqual(field.state, .focus)
        field.setString("ab")
        settle()
        try pressAndSettle("escape")
        XCTAssertEqual(asked.last, .cancel)
        XCTAssertEqual(field.query, "")
        XCTAssertEqual(field.state, .none)
        XCTAssertFalse(field.isResponder)
    }

    func testTheTextOfASearchFieldStartsAtTheEdgeItsFirstLetterAsksFor() throws {
        defer { LoomView.setInterfaceRightToLeft(false) }
        let (field, _) = try shownSearchField()
        settle()
        let editor = try XCTUnwrap((field.textInput as? LoomViewInput)?.view?.surface as? Screen)
        for rightToLeft in [false, true] {
            LoomView.setInterfaceRightToLeft(rightToLeft)
            for (text, startsRight) in [("שלום", true), ("hello", false), ("سلام", true), ("123", false)] {
                field.setString("")
                settle()
                let typed = try XCTUnwrap(editor.painter.field), name = "\(text) \(rightToLeft)"
                for letter in text { typeText(0, session: typed.session, text: String(letter)) }
                settle()
                XCTAssertEqual(field.query, text, name)
                let word = try XCTUnwrap(stage.screen.caret(typed.session, 0..<typed.edit.length), name)
                XCTAssertEqual(startsRight ? word.maxX : word.minX, startsRight ? 195 : 5, accuracy: 2, name)
                typed.edit.place(0)
                for kind: UInt32 in 0...2 { mouse(kind, 100, Float(word.midY), 0, 1, 0) }
                XCTAssertEqual(typed.edit.caret, typed.edit.length, name)
            }
        }
    }

    func testAHostFindsATokenWhereAClickTakesIt() throws {
        let people = (1...30).map { "[\"id\": \($0), \"title\": \"P\($0)\"]" }.joined(separator: ", ")
        let source = "state query = \"\"\nVStack(spacing: 0, alignment: .leading) { Rect().frame(width: 40, height: 30) TokenField(\"To\", text: $query, tokens: [\(people)]).padding(6).frame(width: 180).id(\"people\") }"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 200, height: 160))
        let field = try XCTUnwrap(view.element(id: "people")), screen = try XCTUnwrap(view.surface as? Screen)
        func selected() -> [String] { screen.accessNodes().filter { $0.role == .button && $0.selected == true }.map(\.label) }
        for (id, wheel) in [(2, 0.0), (30, -400)] {
            _ = screen.scroll(CGPoint(x: 60, y: 60), dx: 0, dy: wheel, precise: true)
            settle()
            let rect = try XCTUnwrap(view.tokenRect(field, token: Int64(id)))
            screen.click(CGPoint(x: rect.minX + 4, y: rect.midY))
            XCTAssertEqual(selected(), ["P\(id)"])
        }
        screen.key("backspace", modifiers: 0)
        XCTAssertNil(view.tokenRect(field, token: 30))
        XCTAssertNil(view.tokenRect(field, token: 31))
        XCTAssertNil(view.tokenRect(try XCTUnwrap(view.runtime.root.children.first), token: 2))
    }

    func testASourceActionAndReplyBelongToTheirOwnView() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "draft", summary: "", functions: [
            LoomFunction("title", [], kind: .source, access: .app, summary: ""),
            LoomFunction("save", [], kind: .action, access: .app, summary: ""),
            LoomFunction("status", [], kind: .async, access: .app, summary: "")
        ])])
        var calls: [LoomCall] = []
        libraries.implementSource("draft.title") { _, call, update in
            calls.append(call)
            if let view = call.origin as? LoomView { update(view.runtime.value(of: "name") ?? .null) }
            return {}
        }
        libraries.implementAction("draft.save") { _, call in
            calls.append(call)
            guard let view = call.origin as? LoomView, view.element(id: "save") != nil else { return }
            view.publish("status", .string("Saving"))
        }
        libraries.implementAsync("draft.status") { _, call in
            calls.append(call)
            call.reply(.string((call.origin as? LoomView)?.runtime.value(of: "status") == .string("Saving") ? "Saved" : "Save"))
        }
        let document = try LoomCompiler.compile("""
        import draft
        state name = ""
        state title = "Waiting" from draft.title()
        state status = "Save"
        Text(title + " " + status).frame(width: 200, height: 60).onTap {
            draft.save()
            status = await draft.status()
            emit("done")
        }.id("save")
        """, libraries: libraries)
        let context = context(libraries)
        let first = LoomView(document: document, context: context, initialState: ["name": .string("First")],
                             frame: CGRect(x: 0, y: 0, width: 200, height: 60), trust: .app)
        let second = LoomView(document: document, context: context, initialState: ["name": .string("Second")],
                              frame: CGRect(x: 0, y: 60, width: 200, height: 60), trust: .app, startsSources: false)
        try show(first)
        window.root.addSubview(second)
        settle()
        XCTAssertEqual(calls.count, 1)
        XCTAssertTrue(calls.first?.origin === first)
        XCTAssertEqual(second.element(id: "save")?.style.text, "Waiting Save")
        var events: [String] = []
        second.onEmit = { name, _ in events.append(name) }
        second.startSources()
        settle()
        XCTAssertEqual(second.element(id: "save")?.style.text, "Second Save")
        try click("save", in: second)
        settle()
        XCTAssertEqual(calls.count, 4)
        XCTAssertTrue(calls.dropFirst().allSatisfy { $0.origin === second })
        XCTAssertEqual(events, ["done"])
        XCTAssertEqual(first.element(id: "save")?.style.text, "First Save")
        XCTAssertEqual(second.element(id: "save")?.style.text, "Second Saved")
    }

    func testReplacingADocumentWhilePausedDoesNotStartOrRetainItsView() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "draft", summary: "", functions: [
            LoomFunction("title", [], kind: .source, access: .app, summary: "")
        ])])
        var calls: [LoomCall] = [], stops = 0
        libraries.implementSource("draft.title") { _, call, _ in
            calls.append(call)
            return { stops += 1 }
        }
        let context = context(libraries)
        let source = "import draft\nstate title = \"\" from draft.title()\nText(title)"
        let document = try LoomCompiler.compile(source, libraries: libraries)
        let next = try LoomCompiler.compile(source + ".id(\"next\")", libraries: libraries)
        _ = LoomView(document: document, context: context, trust: .app, startsSources: false, rendersInitially: false)
        XCTAssertTrue(calls.isEmpty)
        weak var released: LoomView?
        do {
            let view = LoomView(document: document, context: context, trust: .app, rendersInitially: false)
            released = view
            XCTAssertEqual(calls.count, 1)
            XCTAssertTrue(calls.first?.origin === view)
            view.setPlaybackActive(false)
            XCTAssertEqual(stops, 1)
            view.update(context: context, document: next)
            XCTAssertEqual(calls.count, 1)
            view.setPlaybackActive(true)
            XCTAssertEqual(calls.count, 2)
            XCTAssertTrue(calls.last?.origin === view)
        }
        XCTAssertNil(released)
        XCTAssertEqual(stops, 2)
        XCTAssertNil(calls.last?.origin)
    }

    func testCancellingAScrollCanCallTheReplacementDocument() throws {
        let libraries = LoomLibraries([LoomLibrary(name: "draft", summary: "", functions: [
            LoomFunction("save", [], kind: .action, access: .app, summary: "")
        ])])
        weak var origin: AnyObject?
        libraries.implementAction("draft.save") { _, call in origin = call.origin }
        let context = context(libraries)
        let list = try LoomCompiler.compile("Scroll { Rect().frame(width: 40, height: 400) }.frame(width: 40, height: 40)")
        let next = try LoomCompiler.compile("""
        import draft
        on go() { draft.save() emit("saved") }
        Text("Draft")
        """, libraries: libraries)
        let view = LoomView(document: list, context: context, frame: CGRect(x: 0, y: 0, width: 40, height: 40), trust: .app)
        try show(view)
        var events: [String] = []
        view.onEmit = { name, _ in events.append(name) }
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 100, animated: true) { [weak view] finished in
            XCTAssertFalse(finished)
            XCTAssertTrue(view?.handle("go") == true)
        }
        view.update(context: context, document: next)
        XCTAssertIdentical(origin, view)
        XCTAssertEqual(events, ["saved"])
    }

    func testAHostedDocumentKeepsItsFrameClockAndTheme() throws {
        let view = try shownView("""
        import time
        import theme
        state ms = 0 from time.frame()
        state scale = 0 from theme.scale()
        Rect().frame(width: 100, height: 40)
        """, CGRect(x: 0, y: 0, width: 100, height: 40))
        XCTAssertGreaterThan(try XCTUnwrap(view.runtime.value(of: "ms")?.asDouble), 0)
        XCTAssertEqual(view.runtime.value(of: "scale")?.asDouble, 1)
    }

    func testTheRendererDrivesHostedPhysicsAndVolume() throws {
        LoomAudio.install()
        let view = try shownView("""
        import p2d
        import audio
        state position = [0, 0] from p2d.position("ball", 0)
        on go() { p2d.velocity("ball", 100, 0) audio.volume("master", 0.25) }
        Physics(gravity: [0, 0]) {
            Circle().frame(width: 40, height: 40).offset(x: 20, y: 20).body(.dynamic).id("ball")
        }.frame(width: 320, height: 400)
        """, CGRect(x: 0, y: 0, width: 320, height: 400))
        let screen = try XCTUnwrap(view.surface as? Screen)
        func x() -> Double? { view.runtime.value(of: "position")?.asList?.first?.asDouble }
        XCTAssertEqual(x(), 40)
        XCTAssertTrue(view.handle("go"))
        for _ in 0..<8 { draw(after: 1.0 / 60) }
        XCTAssertGreaterThan(try XCTUnwrap(x()), 40)
        XCTAssertEqual(screen.sound?.session.settings.master, 0.25)
        XCTAssertEqual(screen.sound?.session.activeVoices, 0)
    }

    func testAHostDecidesWhetherItsDocumentTakesKeys() throws {
        let source = "state keys = 0\non key(name) { keys = keys + 1 }\nRect().frame(width: 40, height: 40)"
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 40, height: 40), context: LoomUIContext(theme: .light, localize: { $0 }))
        let surface = try XCTUnwrap(view.surface as? Screen)
        XCTAssertTrue(surface.takes("enter", modifiers: 0))
        view.routesKeys = false
        draw()
        XCTAssertFalse(surface.takes("enter", modifiers: 0))
        XCTAssertEqual(view.runtime.value(of: "keys"), .int(1))
        view.inputCaptureHint = "Press Esc"
        view.showInputCaptureHint()
        XCTAssertEqual(surface.inputCaptureHint, "Press Esc")
        XCTAssertNotNil(surface.captureHintStart)
        view.textFieldInset = 0
        XCTAssertEqual(surface.type.textFieldInset, 0)
        XCTAssertEqual(surface.dragThreshold, 3)
        view.dragThreshold = 0
        XCTAssertEqual(surface.dragThreshold, 0)
    }

    private func iconView(_ theme: LoomTheme, _ body: String) throws -> (view: LoomView, screen: Screen) {
        Desktop.drawsFrames = true
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.libraries = .standard
        let view = LoomView(document: try LoomCompiler.compile(body), context: context, frame: CGRect(x: 0, y: 0, width: 200, height: 40))
        return (view, try XCTUnwrap(view.surface as? Screen))
    }

    func testAnIconOfTheThemeIsDrawnFromItsPixelsAndFollowsTheTheme() throws {
        func theme(_ level: UInt8) -> LoomTheme {
            var theme = LoomTheme.light
            theme.imageScale = 2
            theme.images = { name in
                name == "icon.test" ? LoomPixelImage.made(width: 4, height: 6, bytesPerRow: 20, pixels: (0..<6).flatMap { _ in [UInt8](repeating: level, count: 16) + [1, 2, 3, 4] }) : nil
            }
            return theme
        }
        func pixels(_ screen: Screen) throws -> [UInt8] {
            guard case let .bitmap(id, scale)? = screen.images.art("icon.test") else { throw Failure("the icon has no picture") }
            XCTAssertEqual(scale, 2)
            var bytes = [UInt8](repeating: 0, count: 4 * 6 * 4)
            XCTAssertTrue(loom_image_copy(id, &bytes, bytes.count))
            return bytes
        }
        let (view, screen) = try iconView(theme(255), "HStack { Image(\"icon.test\").id(\"icon\") }")
        XCTAssertEqual(screen.images.size("icon.test"), CGSize(width: 2, height: 3))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 2, height: 3))
        XCTAssertEqual(try pixels(screen), [UInt8](repeating: 255, count: 96))
        XCTAssertFalse(screen.images.takesInk("icon.test"))
        XCTAssertNil(screen.images.art("icon.other"))
        view.theme = theme(128)
        XCTAssertEqual(try pixels(screen), [UInt8](repeating: 128, count: 96))
    }

    func testAThemeImageGoesBeforeTheIconSetAndTheIconSetTakesInk() throws {
        let vector = try LoomSVG.compile("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\"><path d=\"M2 2h20v20H2z\"/></svg>").vector
        let icons = LoomIconSet(table: try LoomVectorTable(bytes: LoomVectorTable.encode([("both", vector), ("packed", vector)])))
        var theme = LoomTheme.light
        theme.icons = icons
        theme.images = { $0 == "both" ? LoomPixelImage.made(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 255, 255]) : nil }
        let images = try iconView(theme, "HStack { Image(\"packed\") }").screen.images
        guard case .bitmap? = images.art("both"), case .vector? = images.art("packed") else { return XCTFail("the order is wrong") }
        XCTAssertFalse(images.takesInk("both"))
        XCTAssertTrue(images.takesInk("packed"))
        XCTAssertEqual(images.size("packed"), CGSize(width: 24, height: 24))
    }

    func testAPictureOfAnIconFitsItsViewBox() throws {
        func pixels(_ attributes: String, _ side: Int) throws -> [UInt8]? {
            let vector = try LoomSVG.compile("<svg xmlns=\"http://www.w3.org/2000/svg\" \(attributes)><path d=\"M\(side) 0h\(side)v\(side)h-\(side)z\"/></svg>").vector
            return vector.pixels(width: 8, height: 4, current: Ink(0, 0, 0))
        }
        let plain = try XCTUnwrap(try pixels("width=\"4\" height=\"2\" viewBox=\"0 0 4 2\"", 2))
        XCTAssertEqual(plain.filter { $0 == 255 }.count, 16)
        XCTAssertEqual(try pixels("width=\"4\" height=\"2\" viewBox=\"0 0 40 20\"", 20), plain)
        XCTAssertEqual(try pixels("width=\"4\" height=\"2\" viewBox=\"0 0 2 1\"", 1), plain)
    }

    func testAnIconTheAppTintsItselfIsRasterizedForTheTheme() throws {
        let vector = try LoomSVG.compile("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"2\" viewBox=\"0 0 4 2\"><path d=\"M0 0h2v2H0z\" fill=\"#ffffff\"/></svg>").vector
        var theme = LoomTheme.light
        theme.imageScale = 2
        theme.images = { name in LoomImage(vector: vector)?.precomposed(LoomTheme.rgb(name == "red" ? 0xff0000 : 0x0000ff), scale: 2) }
        let images = try iconView(theme, "HStack { Image(\"red\") Image(\"blue\") }").screen.images
        for (name, ink) in [("red", [0, 0, 255, 255]), ("blue", [255, 0, 0, 255])] as [(String, [UInt8])] {
            guard case let .bitmap(id, _)? = images.art(name) else { return XCTFail(name) }
            XCTAssertEqual(images.size(name), CGSize(width: 4, height: 2))
            var bytes = [UInt8](repeating: 9, count: 8 * 4 * 4)
            XCTAssertTrue(loom_image_copy(id, &bytes, bytes.count))
            let row = (0..<4).flatMap { _ in ink } + [UInt8](repeating: 0, count: 16)
            XCTAssertEqual(bytes, (0..<4).flatMap { _ in row }, name)
        }
    }

    func testASearchFieldGivesItsIconsTheSizeOfTheThemesPictures() throws {
        func place(_ theme: LoomTheme) throws -> (icon: CGRect, clear: CGRect) {
            let (view, screen) = try iconView(theme, "state query = \"a\"\nSearchField(\"Find\", text: $query).frame(width: 200, height: 30).id(\"search\")")
            let e = try XCTUnwrap(view.element(id: "search")), search = try XCTUnwrap(FieldLayout(e, screen.type, field: nil, texts: screen.painter.texts).search)
            return (try XCTUnwrap(search.icon), try XCTUnwrap(search.clear(scale: 2)))
        }
        let glyphs = try place(.light)
        var theme = LoomTheme.light
        theme.imageScale = 2
        theme.images = { name in
            let side = name == "icon.searchField" ? 24 : name == "icon.searchClear" ? 20 : 0
            return side == 0 ? nil : LoomPixelImage.made(width: side, height: side, bytesPerRow: side * 4, pixels: [UInt8](repeating: 255, count: side * side * 4))
        }
        let pictures = try place(theme)
        XCTAssertEqual(glyphs.icon.size, CGSize(width: 20, height: 20))
        XCTAssertEqual(glyphs.clear.size, CGSize(width: 16, height: 16))
        XCTAssertEqual(pictures.icon.size, CGSize(width: 12, height: 12))
        XCTAssertEqual(pictures.clear.size, CGSize(width: 10, height: 10))
        XCTAssertEqual(pictures.icon.midY, glyphs.icon.midY)
    }

    func testASearchFieldWithoutThemePicturesDrawsTheSharedOutlines() throws {
        let (view, screen) = try iconView(.light, "state query = \"a\"\nSearchField(\"Find\", text: $query).frame(width: 200, height: 30).id(\"search\")")
        let e = try XCTUnwrap(view.element(id: "search")), search = try XCTUnwrap(FieldLayout(e, screen.type, field: nil, texts: screen.painter.texts).search)
        let icon = try XCTUnwrap(search.icon), clear = try XCTUnwrap(search.clear(scale: 1)), image = try XCTUnwrap(view.snapshotImage(scale: 1)), field = view.rect(of: e)
        func pixel(_ frame: CGRect, _ x: Int, _ y: Int) -> [UInt8] {
            let start = (Int(field.minY + frame.minY) + y) * image.bytesPerRow + (Int(field.minX + frame.minX) + x) * 4
            return Array(image.pixels[start..<(start + 4)])
        }
        let ground = pixel(.zero, 100, 15)
        XCTAssertEqual([pixel(icon, 8, 8), pixel(icon, 17, 17), pixel(clear, 7, 7)], [ground, ground, ground])
        for inked in [pixel(icon, 12, 8), pixel(icon, 13, 13), pixel(clear, 8, 3)] { XCTAssertNotEqual(inked, ground) }
    }

    func testAPageKeepsItsOwnNightThemeInTheWindow() throws {
        var night = context(.standard)
        night.theme = .dark
        let page = Page("Night", try LoomCompiler.compile("VStack { Text(\"Hello\") }"), night)
        try start(page)
        let screen = try XCTUnwrap(page.document.surface as? Screen)
        XCTAssertTrue(screen.painter.palette.isDark)
        XCTAssertEqual(screen.painter.palette.ink(ColorRef(string: "background"), "text"), Ink(LoomColor.loomSRGB(red: 0x1c / 255, green: 0x1c / 255, blue: 0x1e / 255, alpha: 1)))
    }

    func testSnapshotDrawsTheDocumentBetweenFramesAtTheRequestedScale() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let body = """
        ZStack(alignment: .topLeading) {
            ZStack { Rect().fill("#ff000080").frame(width: 20, height: 16) }
                .frame(width: 8, height: 6).clip().offset(x: 4, y: 2)
        }.fillWidth().fillHeight()
        """
        let view = LoomView(document: try LoomCompiler.compile(body), context: context(.standard), frame: CGRect(x: 17, y: 12, width: 41, height: 21))
        let screen = try XCTUnwrap(view.surface as? Screen)
        let turn = screen.painter.turn
        let image = try XCTUnwrap(view.snapshotImage(scale: 1.5))
        XCTAssertEqual([image.width, image.height, image.bytesPerRow, image.pixels.count], [62, 32, 248, 7936])
        XCTAssertEqual(pixel(image, 10, 6), [0, 0, 128, 128])
        XCTAssertEqual(pixel(image, 3, 6), [0, 0, 0, 0])
        XCTAssertEqual(pixel(image, 20, 6), [0, 0, 0, 0])
        XCTAssertEqual(pixel(image, 10, 14), [0, 0, 0, 0])
        XCTAssertEqual(view.snapshotImage(scale: 1.5)?.pixels, image.pixels)
        XCTAssertEqual(screen.painter.turn, turn)
    }

    func testARegionHasExactlyThePixelsOfTheWholeSnapshot() throws {
        prepareDesktopText()
        func rows(_ image: LoomPixelImage) -> [ArraySlice<UInt8>] {
            let (pixels, stride) = (image.pixels, image.bytesPerRow)
            return (0 ..< image.height).map { pixels[$0 * stride ..< $0 * stride + image.width * 4] }
        }
        let frame = CGRect(x: 0, y: 0, width: 181, height: 113)
        let regions = [CGRect(x: 0, y: 0, width: 86, height: 29), CGRect(x: 13.25, y: 9.7, width: 151.6, height: 92.4),
                       CGRect(x: 46.8, y: 27.3, width: 45.9, height: 41.6), CGRect(x: -5, y: 18, width: 88, height: 120),
                       CGRect(x: 136, y: 43, width: 60, height: 80), CGRect(x: 180, y: 112, width: 1, height: 1)]
        for effect in ["", ".blur(4)", #".backdrop(material: "window")"#, ".glass(radius: 12)", ".shadow(4)",
                       ".rotation(17).scale(1.14)", #".mask("circle")"#, ".preventsCapture()"] {
            let source = """
            ZStack(alignment: .topLeading) {
                ScrollView {
                    VStack(spacing: 0) {
                        for row in range(8) key row {
                            Text("Message \\(row)").frame(width: 120, height: 28)
                        }
                    }
                }.frame(width: 120, height: 87).cornerRadius(9).clip().id("list")
                Rect().fill("#ff4400").frame(width: 90, height: 50).cornerRadius(16).opacity(0.5)\(effect).offset(x: 25, y: 21)
                Media("layer").frame(width: 39, height: 44).offset(x: 125, y: 38)
            }.frame(width: 181, height: 113).background("#eeeeee")
            """
            let layer = SimpleLayer()
            layer.backgroundColor = .loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)
            let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: frame,
                                layers: { $0.kind == .media ? LoomHostedArtwork(layer) : nil }, trust: .app, usesContextInk: true)
            view.setContextualPaint(.fill(.rect(CGRect(x: 80, y: 59, width: 55, height: 24)), .coreGraphics(.black)))
            try show(view)
            XCTAssertTrue(view.scroll(id: "list", toOffset: 17, animated: false))
            settle()
            XCTAssertEqual(try XCTUnwrap(view.element(id: "list")).scrollOffset.y, 17)
            for scale: CGFloat in [1, 1.25, 1.5, 2] {
                window.backingScaleFactor = scale
                if effect == ".preventsCapture()" {
                    XCTAssertNil(view.snapshotImage(scale: scale))
                    for region in regions { XCTAssertNil(view.snapshotPicture(in: region)) }
                    continue
                }
                let whole = try XCTUnwrap(view.snapshotImage(scale: scale))
                let png = try XCTUnwrap(view.snapshotPNG(scale: scale).flatMap(TestPNG.decode))
                XCTAssertEqual(png.rgb(Int(140 * scale), Int(50 * scale)).g, 255)
                XCTAssertEqual(png.rgb(Int(90 * scale), Int(75 * scale)).r, 0)
                XCTAssertEqual(pixel(whole, Int(140 * scale), Int(50 * scale)), [0, 255, 0, 255])
                XCTAssertEqual(pixel(whole, Int(90 * scale), Int(75 * scale)), [0, 0, 0, 255])
                for rect in regions {
                    let cut = CGRect(x: rect.minX * scale, y: rect.minY * scale, width: rect.width * scale, height: rect.height * scale).integral
                    let expected = try XCTUnwrap(whole.cropping(to: cut)), actual = try XCTUnwrap(view.snapshotPicture(in: rect))
                    XCTAssertEqual(actual.pixelSize, expected.pixelSize)
                    XCTAssertTrue(rows(actual) == rows(expected), "\(effect) at \(scale) in \(rect)")
                }
            }
        }
    }

    func testTwentyRegionsDoNotDrawTheRestOfThePage() throws {
        let source = #"VStack(spacing: 0) { Rect().fill(.accent).frame(width: 200, height: 300) Image("marker").frame(width: 40, height: 40) }"#
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 340))
        try show(view)
        var draws = 0
        try XCTUnwrap(view.surface as? Screen).draw { _, _, _ in draws += 1; return true }
        XCTAssertNotNil(view.snapshotImage(scale: 1))
        XCTAssertEqual(draws, 1)
        for row in 0 ..< 20 { XCTAssertNotNil(view.snapshotPicture(in: CGRect(x: 0, y: row * 10, width: 80, height: 10))) }
        XCTAssertEqual(draws, 1)
    }

    func testSnapshotRespectsCaptureProtectionAndBitmapLimits() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let frame = CGRect(x: 0, y: 0, width: 256, height: 1)
        let view = LoomView(document: try LoomCompiler.compile("ZStack { Rect().fill(.red).frame(width: 12, height: 1).preventsCapture() }"), context: context(.standard), frame: frame)
        XCTAssertNil(view.snapshotImage(scale: 1))
        let rect = try XCTUnwrap(view.runtime.root.children.first)
        XCTAssertNil(LoomElementBacking(rect, in: view).picture(scale: 2))
        let empty = LoomView(document: try LoomCompiler.compile("Rect().hidden()"), context: context(.standard), frame: frame)
        for scale: CGFloat in [0, -1, .nan, .infinity] { XCTAssertNil(empty.snapshotImage(scale: scale)) }
        let image = try XCTUnwrap(empty.snapshotImage(scale: 100))
        XCTAssertEqual(image.width, LoomRuntimeLimits.bitmapSide)
        XCTAssertEqual(image.height, LoomRuntimeLimits.bitmapSide / 256)
        XCTAssertTrue(image.pixels.allSatisfy { $0 == 0 })
    }

    func testSnapshotRespectsBothSidesOfAnEmbeddedDocument() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let frame = CGRect(x: 0, y: 0, width: 32, height: 16)
        func document(_ body: String) throws -> LoomView {
            LoomView(document: try LoomCompiler.compile("state hidden = false\n" + body), context: context(.standard), frame: frame, trust: .app)
        }
        let host = try document("Media(\"child\").fillWidth().fillHeight().preventsCapture(hidden)")
        let child = try document("Rect().fill(\"#0000ff\").fillWidth().fillHeight().preventsCapture(hidden)")
        let parent = try XCTUnwrap(host.surface as? Screen), nested = try XCTUnwrap(child.surface as? Screen)
        parent.embedded = { $0 == "child" ? nested : nil }
        func draw() { presentFrame(parent, frame.size, scale: 2) }
        draw()
        let first = try XCTUnwrap(host.snapshotImage(scale: 1))
        XCTAssertEqual(Array(first.pixels.prefix(4)), [255, 0, 0, 255])
        child.runtime.set("hidden", .bool(true))
        draw()
        XCTAssertNil(host.snapshotImage(scale: 1))
        child.runtime.set("hidden", .bool(false))
        host.runtime.set("hidden", .bool(true))
        draw()
        XCTAssertNil(child.snapshotImage(scale: 1))
        host.runtime.set("hidden", .bool(false))
        draw()
        XCTAssertEqual(host.snapshotImage(scale: 1)?.pixels, first.pixels)
    }

    func testNothingIsDrawnUnderAMountedControl() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        func ink(_ control: LoomHostView?) throws -> [UInt8] {
            let view = LoomView(document: try LoomCompiler.compile("Media(\"field\").fillWidth().fillHeight()"), frame: CGRect(x: 0, y: 0, width: 32, height: 16), media: { _, _ in control.map { LoomViewSlot($0) } }, trust: .app)
            view.backgroundToken = "clear"
            view.updateNow()
            (view.surface as? Screen)?.images.host = nil
            (view.surface as? Screen)?.frame(view.frame.size, scale: 1, time: 0)
            return try XCTUnwrap(view.snapshotImage(scale: 1)).pixels
        }
        XCTAssertTrue(try ink(nil).contains { $0 > 0 })
        XCTAssertFalse(try ink(LoomHostView()).contains { $0 > 0 })
    }

    func testSnapshotUpdatesTextWithoutAdvancingTheScreen() throws {
        hold(Desktop.drawsFrames, false) { Desktop.drawsFrames = $0 }
        let body = try LoomCompiler.compile("state title = \"Loom\"\nText(title)")
        let view = LoomView(document: body, context: context(.standard), frame: CGRect(x: 0, y: 0, width: 90, height: 32))
        XCTAssertNil(view.snapshotImage(scale: 2))
        prepareDesktopText()
        Desktop.drawsFrames = true
        let text = try XCTUnwrap(view.snapshotImage(scale: 2))
        XCTAssertTrue(text.pixels.contains { $0 != 0 })
        view.runtime.set("title", .string(""))
        let cleared = try XCTUnwrap(view.snapshotImage(scale: 2))
        XCTAssertTrue(cleared.pixels.allSatisfy { $0 == 0 })
        view.frame = .zero
        XCTAssertNil(view.snapshotImage(scale: 1))
    }

    func testAViewWaitsForTheRendererBeforeItMeasuresText() throws {
        hold(Desktop.drawsFrames, false) { Desktop.drawsFrames = $0 }
        let view = LoomView(document: try LoomCompiler.compile("Text(\"Hello\").id(\"text\")"), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 40))
        XCTAssertTrue(view.hasPendingUpdate)
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "text"))), .zero)
        Desktop.drawsFrames = true
        view.updateIfPending()
        XCTAssertFalse(view.hasPendingUpdate)
        XCTAssertGreaterThan(view.rect(of: try XCTUnwrap(view.element(id: "text"))).height, 0)
    }

    func testTheViewIsInspectedWhereItsScreenDrawsIt() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let source = """
        state name = ""
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 40, height: 20).offset(x: 15, y: 30).id("moved").onTap { }
            Spacer()
            ScrollView {
                List(spacing: 0) { for i in range(9) key i { if i == 0 { Rect().frame(height: 10).fillWidth().sticky().id("header") } else { Rect().frame(height: 10).fillWidth() } } }
            }.frame(width: 60, height: 20).id("list")
            TextField("Name", text: $name).frame(width: 80, height: 20).id("name")
        }
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: 0, width: 200, height: 100), trust: .app)
        view.updateNow()
        view.scroll(try XCTUnwrap(view.element(id: "list")), by: 30)
        try XCTUnwrap(view.surface as? Screen).painter.pressed = view.element(id: "moved")
        let row = try XCTUnwrap(view.agentTree(limit: 10, details: true, element: "moved").first)
        XCTAssertEqual(row["pressed"] as? Bool, true)
        XCTAssertEqual(row["frame"] as? [Int], [15, 30, 40, 20])
        XCTAssertEqual(row["visible"] as? Bool, true)
        XCTAssertNil(row["clippedBy"])
        XCTAssertEqual(view.agentTree(limit: 10, details: true, element: "header").first?["frame"] as? [Int], [0, 60, 60, 10])
        let moved = try XCTUnwrap(view.element(id: "moved"))
        XCTAssertTrue(view.automationVisible(moved))
        let field = try XCTUnwrap(view.element(id: "name"))
        XCTAssertNil(view.agentTree(limit: 10, details: true, element: "name").first?["tappable"])
        XCTAssertEqual(view.automationTapProblem(field)?.hasPrefix("it does not respond to taps"), true)
        XCTAssertEqual(view.layoutFindings().filter { $0["rule"] as? String == "target" }.count, 1)
        view.frame.size.height = 25
        view.updateNow()
        XCTAssertFalse(view.automationVisible(moved))
        XCTAssertEqual(view.automationTapProblem(moved)?.hasPrefix("it is outside the 200×25 viewport (x 15, y 30, 40×20)"), true)
    }

    private func press(_ kind: UInt32, _ point: CGPoint) { mouse(kind, Float(point.x), Float(point.y), kind == 0 ? 1 : 0, 1, 0) }

    func testAHostKeepsTheFocusOfAFieldAfterItsDocumentChanges() throws {
        let source = "state name = \"\"\nVStack(alignment: .leading, spacing: 0) { TextField(\"Name\", text: $name).frame(width: 200, height: 30).id(\"name\") Rect().fill(.accent).frame(width: 200, height: 40).onTap {}.id(\"spot\") }"
        let view = try shownView(source)
        func keeps() throws -> Bool {
            try click("name", in: view)
            XCTAssertEqual(view.focusedFieldId, "name")
            try click("spot", in: view)
            return view.focusedFieldId == "name"
        }
        XCTAssertFalse(try keeps())
        view.preservesPointerFocus = { [weak view] point in view?.deepestElement(at: point, where: { $0.style.id == "spot" }) != nil }
        XCTAssertTrue(try keeps())
        view.update(context: context(.standard), document: try LoomCompiler.compile("state next = 1\n" + source))
        settle()
        XCTAssertTrue(try keeps())
    }

    func testAPressOnAPageThatTakesNoFocusLeavesTheFieldItsKeyboard() throws {
        let root = LoomHostView(frame: CGRect(origin: .zero, size: size))
        func page(_ source: String, at y: CGFloat) throws -> LoomView {
            let view = LoomView(document: try LoomCompiler.compile(source), context: context(.standard), frame: CGRect(x: 0, y: y, width: 200, height: 40), trust: .app)
            root.addSubview(view)
            return view
        }
        let search = try page("state query = \"\"\nTextField(\"Search\", text: $query).frame(width: 200, height: 30).id(\"query\")", at: 0)
        let tabs = try page("state chosen = 0\nHStack(spacing: 0) { Rect().fill(.accent).frame(width: 60, height: 30).onTap { chosen = chosen + 1 }.id(\"tab\") Rect().frame(width: 60, height: 30).id(\"gap\") }", at: 50)
        let name = try page("state name = \"\"\nTextField(\"Name\", text: $name).frame(width: 200, height: 30).id(\"name\")", at: 90)
        name.acceptsFocus = false
        try show(root)
        for (takes, taps) in [(true, 1), (false, 2)] {
            tabs.acceptsFocus = takes
            for part in ["gap", "tab"] {
                try click("query", in: search)
                XCTAssertEqual(search.focusedFieldId, "query")
                try click(part, in: tabs)
                XCTAssertEqual(search.focusedFieldId == "query", !takes, part)
            }
            XCTAssertEqual(tabs.runtime.value(of: "chosen"), .int(taps))
        }
        try click("name", in: name)
        XCTAssertEqual(name.focusedFieldId, "name")
        XCTAssertNotEqual(search.focusedFieldId, "query")
    }

    func testAFieldTakesNoLettersAfterItsWindowOrItsPageTookTheFocus() throws {
        let field = "TextField(text: $%@).frame(width: 200, height: 30).id(\"%@\")"
        let source = "state first = \"\"\nstate last = \"\"\nVStack(alignment: .leading, spacing: 0) { \(field.replacingOccurrences(of: "%@", with: "first")) \(field.replacingOccurrences(of: "%@", with: "last")) }"
        let view = try shownView(source)
        func texts(typing letter: String) -> [String?] {
            Desktop.screen?.type(letter)
            settle()
            return ["first", "last"].map { view.runtime.value(of: $0)?.asString }
        }
        try click("first", in: view)
        XCTAssertEqual(texts(typing: "a"), ["a", ""])
        window.makeFirstResponder(nil)
        XCTAssertEqual(texts(typing: "b"), ["a", ""])
        XCTAssertTrue(view.focusField(id: "first"))
        XCTAssertTrue(view.focusField(id: "last"))
        XCTAssertEqual(view.focusedFieldId, "last")
        XCTAssertEqual(texts(typing: "c"), ["a", "c"])
        view.removeFromSuperview()
        XCTAssertNil(window.focusTarget)
        window.root.addSubview(view)
        XCTAssertEqual(texts(typing: "d"), ["a", "c"])
    }

    func testATapMarkedForTheWindowIgnoresWhatCoversItAtTheRelease() throws {
        let source = """
        state taps = 0
        state plainTaps = 0
        state holds = 0
        state plainHolds = 0
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.accent).frame(width: 80, height: 30).onTap { taps = taps + 1 }.onLongPress { holds = holds + 1 }.windowPointerPress().id("judged")
            Rect().fill(.accent).frame(width: 80, height: 30).onTap { plainTaps = plainTaps + 1 }.onLongPress { plainHolds = plainHolds + 1 }.id("plain")
        }
        """
        let view = try shownView(source, CGRect(x: 15, y: 20, width: 200, height: 100))
        func press(_ id: String, covered: Bool, holds: Bool) throws {
            let rect = view.rect(of: try XCTUnwrap(view.element(id: id))), point = view.convert(CGPoint(x: rect.midX, y: rect.midY), to: nil)
            self.press(1, point)
            let cover = LoomHostView(frame: CGRect(x: point.x - 6, y: point.y - 6, width: 12, height: 12))
            if covered { window.root.addSubview(cover) }
            if holds { draw(after: 0.5) }
            self.press(2, point)
            cover.removeFromSuperview()
            settle()
        }
        for (covered, holds) in [(false, false), (true, false), (false, true), (true, true)] {
            for id in ["judged", "plain"] { try press(id, covered: covered, holds: holds) }
        }
        XCTAssertEqual(["taps", "plainTaps", "holds", "plainHolds"].map(view.runtime.value(of:)), [1, 2, 1, 2].map { .int($0) })
    }

    func testAReleaseOverTheControlInFrontIsNoTapOfTheRowWhenTheHostAsks() throws {
        let source = """
        state rows = 0
        state buttons = 0
        VStack {
            ZStack(alignment: .trailing) {
                Rect().fill(.accent).frame(width: 30, height: 40).onTap { buttons = buttons + 1 }.id("button")
            }.frame(width: 120, height: 40).onTap { rows = rows + 1 }.id("row")
        }
        """
        let view = try shownView(source)
        let row = try XCTUnwrap(view.element(id: "row")), corner = view.rect(of: row).origin, painter = try XCTUnwrap(view.surface as? Screen).painter
        func taps(from start: CGFloat, to end: CGFloat) -> [Value?] {
            press(1, CGPoint(x: corner.x + start, y: corner.y + 20))
            press(0, CGPoint(x: corner.x + end, y: corner.y + 20))
            let left = painter.leftPress === row
            press(2, CGPoint(x: corner.x + end, y: corner.y + 20))
            draw()
            return [view.runtime.value(of: "rows"), view.runtime.value(of: "buttons"), .bool(left)]
        }
        XCTAssertEqual(taps(from: 89, to: 91), [.int(1), .int(0), .bool(false)])
        view.requiresTopmostPressTarget = { $0 === row }
        XCTAssertEqual(taps(from: 89, to: 91), [.int(1), .int(0), .bool(true)])
        XCTAssertEqual(taps(from: 88, to: 89), [.int(2), .int(0), .bool(false)])
        XCTAssertEqual(taps(from: 91, to: 89), [.int(2), .int(0), .bool(false)])
        XCTAssertEqual(taps(from: 91, to: 92), [.int(2), .int(1), .bool(false)])
    }

    private func pulsing(_ source: String) throws -> (view: LoomView, painter: Painter) {
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 40, height: 40))
        let screen = try XCTUnwrap(view.surface as? Screen), since = LoomHostClock.now - 0.25
        view.pulseFocus(id: "row", since: since)
        let pulse = try XCTUnwrap(screen.painter.pulses[try XCTUnwrap(view.element(id: "row"))])
        XCTAssertEqual(screen.clock.now - pulse.start, LoomHostClock.now - since, accuracy: 0.2)
        return (view, screen.painter)
    }

    func testAFocusPulseIsDrawnLikeTheSpringOfTheMacAndEnds() throws {
        let (view, painter) = try pulsing("Rect().fill(\"#000000\").frame(width: 40, height: 40).opacity(0).id(\"row\")")
        let row = try XCTUnwrap(view.element(id: "row")), start = try XCTUnwrap(painter.pulses[row]).start
        func alpha(at passed: Double) throws -> Double {
            painter.time = start + passed
            return Double(try XCTUnwrap(view.snapshotImage(scale: 1)).pixels[20 * 40 * 4 + 20 * 4 + 3]) / 255
        }
        for (passed, share) in [(-1, 0), (0, 0), (0.05, 0.23223), (0.1, 0.54478), (0.25, 0.94203), (0.5, 1), (0.75, 0.94203), (0.9, 0.54478), (0.95, 0.23223), (1, 0)] {
            XCTAssertEqual(try alpha(at: passed), 0.5 * share, accuracy: 0.005, "\(passed)")
        }
        let screen = try XCTUnwrap(view.surface as? Screen)
        var wake: Double? { screen.drawsRustPage ? screen.hostedPage?.nextWake : painter.wake }
        draw()
        XCTAssertEqual(try XCTUnwrap(wake), 1.0 / 60, accuracy: 0.0001)
        draw(after: 1)
        XCTAssertTrue(painter.pulses.isEmpty)
        XCTAssertNil(wake)
        XCTAssertEqual(try alpha(at: 5), 0)
    }

    func testAFocusPulseThatIsStartedAgainGoesOnFromWhatIsShown() throws {
        let (view, painter) = try pulsing("Rect().frame(width: 40, height: 40).id(\"row\")")
        let row = try XCTUnwrap(view.element(id: "row"))
        XCTAssertEqual(painter.pulses[row]?.from, 1)
        view.pulseFocus(id: "row", since: LoomHostClock.now)
        XCTAssertEqual(try XCTUnwrap(painter.pulses[row]).from, 0.53, accuracy: 0.03)
    }

    func testAFocusPulseOfARemovedRowOrViewAsksForNoFrames() throws {
        let source = "state shown = true\nVStack { if shown { Rect().fill(.accent).frame(width: 40, height: 40).opacity(0).id(\"row\") } }"
        let (view, painter) = try pulsing(source)
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        draw()
        XCTAssertNil(painter.wake)
        draw(after: 1)
        XCTAssertTrue(painter.pulses.isEmpty)

        let removed = try pulsing(source).view
        draw()
        removed.removeFromSuperview()
        draw()
        XCTAssertNil(stage.screen.painter.wake)
        XCTAssertTrue(stage.embeddedScreens.isEmpty)
    }

    func testTheRowTheHostKeepsForScreenReadersIsShownBeforeItIsPressed() throws {
        let source = """
        ScrollView {
            List(spacing: 0) {
                for i in range(60) key i {
                    if i == 0 { Rect().frame(width: 100, height: 30).id("review").accessibility("Review", role: "button").onTap { emit("review") }.onMenu { emit("menu") } }
                    else { Rect().frame(width: 100, height: 30).id("row-" + i).accessibility("Row " + i, role: "button").onTap { emit("row") } }
                }
            }
        }.frame(width: 100, height: 100).id("scroll")
        """
        var virtual = context(.standard)
        virtual.virtualizesLists = true
        let view = try shownView(source, CGRect(x: 0, y: 0, width: 100, height: 100), context: virtual)
        let scroll = try XCTUnwrap(view.element(id: "scroll")), model = NSObject()
        var events: [String] = [], policy: (id: String, includes: Bool, model: AnyObject?) = ("review", true, model)
        view.onEmit = { name, _ in events.append("\(name) \(Int(scroll.scrollOffset.y))") }
        func node(_ label: String) -> Access.Node? { stage.screen.accessNodes().first { $0.label == label } }
        func scrollDown() {
            view.scroll(scroll, toOffset: 1_000, animated: false)
            settle()
        }
        scrollDown()
        XCTAssertNil(view.element(id: "review"))
        XCTAssertNil(node("Review"))
        view.usesAccessibilityRowProxy = { $0.style.id == "review" }
        view.accessibilityRowProxyPolicy = { policy }
        settle()
        XCTAssertNil(view.element(id: "row-1"))
        var row = try XCTUnwrap(node("Review"))
        XCTAssertEqual(row.frame, .zero)
        for action in [Access.Action.press, .menu] {
            row.screen?.perform(row, action, value: 0, text: "")
            scrollDown()
        }
        XCTAssertEqual(events, ["review 0", "menu 0"])

        policy.includes = false
        XCTAssertNil(node("Review"))
        settle()
        XCTAssertNil(view.element(id: "review"))
        (policy.includes, policy.model) = (true, nil)
        settle()
        XCTAssertNil(view.element(id: "review"))
        policy.model = model
        settle()
        row = try XCTUnwrap(node("Review"))
        view.usesAccessibilityRowProxy = nil
        row.screen?.perform(row, .press, value: 0, text: "")
        XCTAssertEqual(events, ["review 0", "menu 0", "review 1000"])
    }

    func testAResizedWindowLaysOutThePage() throws {
        let root = try startList()
        size = CGSize(width: 700, height: 500)
        settle()
        XCTAssertEqual(root.document.frame.width, 700)
        XCTAssertEqual((root.document.surface as? Screen)?.viewport.width, 700)
    }

    func testAttributedTextHitsOnlyOverLinksAndPassesPlainClicksThrough() throws {
        typealias Label = LoomCoreTextBackend.Label
        prepareDesktopText()
        size = CGSize(width: 300, height: 80)

        let host = LoomHostView(frame: CGRect(origin: .zero, size: size))
        var underClicks = 0
        let below = LoomView(document: try LoomCompiler.compile("Rect().onTap { emit(\"below\") }.fillWidth().fillHeight()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: host.bounds, trust: .app)
        below.onEmit = { _, _ in underClicks += 1 }
        host.addSubview(below)

        let font = LoomFont.systemFont(ofSize: 13), black = LoomColor(red: 0, green: 0, blue: 0, alpha: 1)
        let text = LoomAttributedText(frame: .zero, alignment: .natural, usesNativeFontSmoothing: true)
        host.addSubview(text)
        let label = Label.markdown("Plain words then [a link](payload)", font: font, boldFont: font, color: black, linkColor: black)
        text.update(label, width: 280, lineLimit: 1)
        text.setFrameOrigin(CGPoint(x: 10, y: 20))
        try show(host)
        settle()

        let loom = try XCTUnwrap(text.subviews.first as? LoomView)
        let plainWidth = try XCTUnwrap(Label.markdown("Plain words then ", font: font, boldFont: font, color: black, linkColor: black).layout(width: 280, lineLimit: 1, alignment: .natural)).size.width
        let linkPoint = CGPoint(x: text.frame.minX + plainWidth + 10, y: text.frame.midY)
        let plainPoint = CGPoint(x: text.frame.minX + 8, y: text.frame.midY)

        XCTAssertTrue(host.hitTest(linkPoint) === below)
        XCTAssertNil(text.hitTest(linkPoint))
        press(linkPoint, moveFirst: true)
        XCTAssertEqual(underClicks, 1)

        var opened: [String] = []
        text.onLink = { opened.append("\($0)") }
        XCTAssertTrue(host.hitTest(linkPoint) === loom)
        XCTAssertTrue(host.hitTest(plainPoint) === below)

        press(linkPoint, moveFirst: true)
        XCTAssertEqual(opened, ["payload"])
        XCTAssertEqual(underClicks, 1)

        press(plainPoint, moveFirst: true)
        XCTAssertEqual(opened, ["payload"])
        XCTAssertEqual(underClicks, 2)

        text.isHidden = true
        XCTAssertNil(text.hitTest(linkPoint))
        text.isHidden = false

        text.update(Label.markdown("No links", font: font, boldFont: font, color: black, linkColor: black), width: 280, lineLimit: 1)
        settle()
        XCTAssertNil(text.hitTest(linkPoint))
        XCTAssertTrue(host.hitTest(linkPoint) === below)
    }

    func testTheSettingsScreenOfTelegramOpensThePeerPage() throws {
        let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../..").standardizedFileURL
        let prelude = folder.appendingPathComponent("assets/prelude/prelude.loom")
        guard FileManager.default.fileExists(atPath: prelude.path) else { throw XCTSkip("assets come from a Telegram checkout") }
        size = CGSize(width: 420, height: 1200)
        let shared = try Prelude.cached(prelude)
        func document(_ name: String) throws -> Document { try Screen.compile(folder.appendingPathComponent("fixtures/\(name).loom"), prelude: shared) }
        func values(_ name: String, _ scenario: String?) throws -> [String: Value] { try Scenario(folder.appendingPathComponent("fixtures/\(name).mock.json"), name: scenario).state }
        let context = context(shared.libraries), profile = try document("peer.info.page"), person = try values("peer.info.page", "user")
        var opened: [String] = []
        shared.libraries.implementAction("settingsRoot.openScreen") { [weak self] arguments, _ in
            opened.append(arguments.first?.asString ?? "")
            self?.navigation.push(Page("Info", profile, context, state: person))
        }
        let settings = Page("Settings", try document("settings.root"), context, state: try values("settings.root", nil))
        try start(settings)
        XCTAssertGreaterThan(settings.document.runtime.root.children.count, 0)
        try click("general", in: settings.document)
        XCTAssertEqual(opened, ["settings.general"])
        let info = try XCTUnwrap(navigation.controller as? Page)
        settle()
        XCTAssertTrue(stage.screen.nestedScreens.contains { $0 === info.document.surface })
        Desktop.leave = { XCTFail("the app is left while a page can go back") }
        defer { Desktop.leave = nil }
        try pressAndSettle("escape")
        XCTAssertTrue(navigation.controller === settings)
        XCTAssertEqual(info.events, ["shown", "hidden"])
    }

    private struct Walk {
        let window: LoomViewWindow
        let stage: DesktopStage
        let views: [String: LoomView]
    }

    private func walk(_ documents: [(stops: [String], frame: CGRect, accepts: Bool, through: Bool)], size: CGSize = CGSize(width: 600, height: 400)) throws -> Walk {
        prepareDesktopText()
        let window = LoomViewWindow(size: size)
        var views: [String: LoomView] = [:]
        for document in documents {
            let rows = document.stops.map { $0.hasPrefix("field") ? "TextField(\"Name\", text: $text).frame(width: 80, height: 20).id(\"\($0)\")" : "Rect().fill(\"#336699\").frame(width: 40, height: 20).id(\"\($0)\").onTap {}" }.joined(separator: "\n")
            let view = LoomView(document: try LoomCompiler.compile("state text = \"\"\nVStack(spacing: 30) {\n\(rows)\nSpacer()\n}"), context: context(.standard), frame: document.frame, trust: .app)
            view.acceptsFocus = document.accepts
            view.passesThroughUnpainted = document.through
            window.root.addSubview(view)
            views[document.stops[0]] = view
        }
        try openWindow("Walk", in: window)
        let (drew, screen, shown) = (Desktop.drawsFrames, Desktop.screen, Desktop.stage)
        addTeardownBlock { (Desktop.drawsFrames, Desktop.screen, Desktop.stage) = (drew, screen, shown) }
        (Desktop.drawsFrames, Desktop.screen, Desktop.stage) = (true, stage.screen, stage)
        for _ in 0 ..< 3 { stage.draw(in: size) }
        return Walk(window: window, stage: stage, views: views)
    }

    private func holder(_ walk: Walk) -> String? {
        walk.views.lazy.compactMap { $0.value.surface as? Screen }.first { $0.holdsKeyboard }.flatMap { ($0.painter.field?.element ?? $0.focused)?.style.id }
    }

    private func begin(_ walk: Walk, at id: String) throws {
        let view = try XCTUnwrap(walk.views[id])
        walk.window.makeFirstResponder(view)
        try XCTUnwrap(view.surface as? Screen).focusControl(try XCTUnwrap(view.element(id: id)))
        XCTAssertEqual(holder(walk), id)
    }

    private func appLike() throws -> Walk {
        try walk([
            (["compose"], CGRect(x: 0, y: 0, width: 200, height: 400), false, true),
            (["query"], CGRect(x: 20, y: 60, width: 150, height: 40), true, false),
            (["row1", "row2"], CGRect(x: 0, y: 120, width: 200, height: 200), true, false),
            (["tabbar"], CGRect(x: 0, y: 350, width: 200, height: 50), false, false),
            (["title"], CGRect(x: 200, y: 0, width: 400, height: 40), false, true),
            (["message"], CGRect(x: 200, y: 50, width: 400, height: 250), true, false),
            (["send"], CGRect(x: 200, y: 340, width: 400, height: 60), true, false),
        ])
    }

    private func tabStops(_ walk: Walk, _ count: Int, shift: Bool = false) throws -> [String] {
        try (0..<count).map { _ in
            try press("tab", shift ? 1 : 0)
            return holder(walk) ?? "none"
        }
    }

    func testTabWalksEveryDocumentOfTheWindowInReadingOrderAndShiftTabWalksBack() throws {
        let walk = try appLike()
        try begin(walk, at: "compose")
        XCTAssertEqual(["compose"] + (try tabStops(walk, 8)), ["compose", "query", "row1", "row2", "tabbar", "title", "message", "send", "compose"])
        XCTAssertEqual((try tabStops(walk, 4, shift: true)), ["send", "message", "title", "tabbar"])
    }

    func testDocumentsThatDeclineClicksOrLetThemThroughAreStillWalked() throws {
        let walk = try appLike()
        try begin(walk, at: "compose")
        for _ in 0 ..< 4 { try press("tab") }
        XCTAssertEqual(holder(walk), "tabbar")
        try press("tab")
        XCTAssertEqual(holder(walk), "title")
    }

    func testHiddenAndOutsideDocumentsAreSkipped() throws {
        let walk = try walk([
            (["a"], CGRect(x: 0, y: 0, width: 100, height: 100), true, false),
            (["ghost"], CGRect(x: 100, y: 0, width: 100, height: 100), true, false),
            (["away"], CGRect(x: 900, y: 0, width: 100, height: 100), true, false),
            (["b"], CGRect(x: 200, y: 0, width: 100, height: 100), true, false),
        ])
        walk.views["ghost"]?.isHidden = true
        for _ in 0 ..< 3 { walk.stage.draw(in: CGSize(width: 600, height: 400)) }
        try begin(walk, at: "a")
        XCTAssertEqual((try tabStops(walk, 3)), ["b", "a", "b"])
    }

    func testTabLeavesATextFieldForTheNextDocumentAfterTheLayoutHasSettled() throws {
        let walk = try walk([
            (["field"], CGRect(x: 0, y: 0, width: 100, height: 100), true, false),
            (["next"], CGRect(x: 200, y: 0, width: 100, height: 100), true, false),
        ])
        try begin(walk, at: "field")
        try press("tab")
        for _ in 0 ..< 4 { walk.stage.draw(in: CGSize(width: 600, height: 400)) }
        XCTAssertEqual(holder(walk), "next")
        try press("tab", 1)
        for _ in 0 ..< 4 { walk.stage.draw(in: CGSize(width: 600, height: 400)) }
        XCTAssertEqual(holder(walk), "field")
    }

    func testOneDocumentAloneStillCycles() throws {
        let walk = try walk([(["first", "last"], CGRect(x: 0, y: 0, width: 100, height: 100), true, false)])
        try begin(walk, at: "first")
        XCTAssertEqual((try tabStops(walk, 3)), ["last", "first", "last"])
    }

    func testDesktopStageReportsComposingForFieldAndEditorAndResetsCursorForModal() throws {
        prepareDesktopText()
        let size = CGSize(width: 400, height: 300)
        let fieldView = try hosted("state text = \"\"\nTextField(text: $text).fillWidth().frame(height: 40).id(\"field\")", CGRect(x: 20, y: 20, width: 200, height: 40))
        let (editorView, editor) = try hostedEditor(CGRect(x: 20, y: 100, width: 200, height: 80))
        try openWindow("IME", with: fieldView, editorView, in: LoomViewWindow(size: size))
        stageFrames(size, 4, step: 0.5)

        let fieldScreen = try XCTUnwrap(fieldView.surface as? Screen)
        fieldScreen.click(CGPoint(x: 40, y: 20))
        stageFrames(size, 2, step: 0.5)
        XCTAssertFalse(window.isComposing)
        let fieldSession = try XCTUnwrap(fieldScreen.editorSession)
        fieldScreen.edit(1, session: fieldSession, range: nil, text: "に", selected: 1..<1)
        XCTAssertTrue(stage.isComposingText)
        XCTAssertTrue(window.isComposing)
        fieldScreen.edit(0, session: fieldSession, range: nil, text: "に", selected: nil)
        XCTAssertFalse(stage.isComposingText)
        XCTAssertFalse(window.isComposing)

        window.makeFirstResponder(editorView)
        editor.mark("漢", selecting: NSRange(location: 1, length: 0), replacing: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(window.isComposing)
        editor.unmark()
        XCTAssertFalse(window.isComposing)

        let renderWindow = TestRenderWindow()
        renderWindow.perform { LoomModalMorph.arrowCursor() }
        XCTAssertEqual(renderWindow.cursors, [UInt32(LOOM_CURSOR_ARROW)])
    }
}
