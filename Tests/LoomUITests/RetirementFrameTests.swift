import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RetirementFrameTests: LoomUITestCase {
    override func tearDown() {
        CATransaction.flush()
        super.tearDown()
    }

    private func makeView(_ source: String, structural: Double = 0, shown: Bool = false) throws -> LoomView {
        let view = try loomView(source, width: 300, height: 100)
        view.structuralAnimation = structural
        let window = keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 100), deferred: true)
        if shown { window.orderFrontRegardless() }
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private let cluster = """
    state items = ["a", "b", "c"]
    HStack(spacing: 0) {
        for b in items key b {
            ZStack { Rect().frame(width: 20, height: 20).fill(.accent) }.frame(width: 40, height: 40).transition("grow|shrink").animation(duration: 0.1, curve: "easeInOut").id(b)
        }
    }
    """

    private let rows = """
    state show = true
    VStack(spacing: 0) { Text("top"); if show { Rect().frame(width: 100, height: 40).fill(.accent).id("gone") }; Text("bottom") }
    """

    private let resizedRow = """
    state tall = false
    ScrollView { List(spacing: 0) { for i in range(8) key i { Rect().fill(.red).frame(height: tall && i == 0 ? 80 : 40).fillWidth() } } }
    """

    private func fadingCopy(in layer: CALayer) -> CALayer? {
        layer.animation(forKey: "ghostRetire") == nil ? layer.sublayers?.lazy.compactMap(fadingCopy).first : layer
    }

    private func appearing(in layer: CALayer) -> CALayer? {
        layer.animation(forKey: "ghostAppear") == nil ? layer.sublayers?.lazy.compactMap(appearing).first : layer
    }

    private func clippedLayers(in layer: CALayer) -> Int {
        (layer.sublayers ?? []).reduce(layer.masksToBounds ? 1 : 0) { $0 + clippedLayers(in: $1) }
    }

    @MainActor private func manualView(_ source: String) throws -> (view: LoomView, clock: LoomTestAnimationClock) {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 300, height: 100), rendersInitially: false)
        let window = keepWindow(frame: view.frame, deferred: true)
        view.structuralAnimation = 0.1
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        window.contentView = view
        clock.advance()
        return (view, clock)
    }

    private func nextTurn() {
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
    }

    private func waitPastAnimations() {
        RunLoop.current.run(until: Date().addingTimeInterval(0.4))
    }

    func testLeavingLayersNeedNoCommitOfTheirOwn() throws {
        for transition in ["", ".transition(\"grow|shrink\").animation(duration: 0.1)", ".transition(\"slideRight|slideLeft\").animation(duration: 0.1)"] {
            let view = try makeView(rows.replacingOccurrences(of: ".id(", with: transition + ".id("), structural: 0.1)
            let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
            XCTAssertEqual(FrameCommitTests.commitsBetweenFrames(of: view, frames: 60) { frame in
                if frame % 30 == 0 { view.runtime.set("show", .bool(frame == 0)) }
            }, 0, transition)
            XCTAssertNil(gone.superlayer)
        }
    }

    func testTheCopyOfAResizedRowNeedsNoCommitOfItsOwn() throws {
        let view = try makeView(resizedRow)
        XCTAssertEqual(FrameCommitTests.commitsBetweenFrames(of: view, frames: 60) { frame in
            guard frame % 30 == 0 else { return }
            view.runtime.set("tall", .bool(frame == 0))
            view.updateNow(movingRows: 0.1)
        }, 0)
    }

    func testExitingChildLeavesInsideTheNextFrameWhileFramesRun() throws {
        for exit in ["shrink", "shrink/0.1/spring"] {
            let view = try makeView(cluster.replacingOccurrences(of: "|shrink", with: "|" + exit))
            let a = try XCTUnwrap(view.element(id: "a")?.renderObject as? LoomLayer)
            let host = try XCTUnwrap(a.superlayer)
            LoomFrameCommit.beginFrames()
            defer { LoomFrameCommit.endFrames() }
            set(view, "items", .list([.string("b"), .string("c")]))
            CATransaction.flush()
            waitPastAnimations()
            XCTAssertTrue(a.superlayer === host, "\(exit) left outside a frame")
            LoomFrameCommit.frame(bracket: true) {}
            XCTAssertNil(a.superlayer, exit)
        }
    }

    func testFadedRowLeavesInsideTheNextFrameWhileFramesRun() throws {
        let view = try makeView(rows, structural: 0.1)
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        let host = try XCTUnwrap(gone.superlayer)
        LoomFrameCommit.beginFrames()
        defer { LoomFrameCommit.endFrames() }
        set(view, "show", .bool(false))
        CATransaction.flush()
        waitPastAnimations()
        XCTAssertTrue(gone.superlayer === host, "the faded row left outside a frame")
        LoomFrameCommit.frame(bracket: true) {}
        XCTAssertNil(gone.superlayer)
    }

    func testTheCopyOfAResizedRowLeavesInsideTheNextFrameWhileFramesRun() throws {
        let view = try makeView(resizedRow), root = try XCTUnwrap(view.layer), clipped = clippedLayers(in: root)
        LoomFrameCommit.beginFrames()
        defer { LoomFrameCommit.endFrames() }
        weak var copy: CALayer?
        autoreleasepool {
            view.runtime.set("tall", .bool(true))
            view.updateNow(movingRows: 0.1)
            copy = fadingCopy(in: root)
            CATransaction.flush()
            waitPastAnimations()
            XCTAssertNotNil(copy?.superlayer, "the copy left outside a frame")
            XCTAssertGreaterThan(clippedLayers(in: root), clipped)
        }
        autoreleasepool {
            LoomFrameCommit.frame(bracket: true) {}
            CATransaction.flush()
        }
        XCTAssertNotNil(copy, "the copy was freed in the frame it left in")
        XCTAssertNil(copy?.superlayer)
        XCTAssertEqual(clippedLayers(in: root), clipped, "the row is still clipped")
    }

    func testMatchesInsideAMatchAreShown() throws {
        for (first, second) in [("Rect().frame(width: 9, height: 9).fill(.green)", "Rect().frame(width: 9, height: 9).fill(.accent)"), ("Text(\"one\")", "Rect().frame(width: 9, height: 9).fill(.accent)")] {
            let inner = "\(first).matchedGeometry(\"first\").id(\"first\"); \(second).matchedGeometry(\"second\").id(\"second\")"
            let view = try makeView("""
            state open = false
            state more = false
            VStack(spacing: 0) {
                if open { HStack { \(inner) }.fill(.blue).frame(width: 80, height: 40).matchedGeometry("card").id("new") }
                else { HStack { \(inner) }.fill(.red).frame(width: 40, height: 20).matchedGeometry("card").id("old") }
                if more { \(first).id("third"); \(second).id("fourth"); Rect().frame(width: 9, height: 9).fill(.red).id("fifth") }
            }
            """, structural: 60)
            set(view, "open", .bool(true))
            set(view, "more", .bool(true))
            for id in ["new", "first", "second", "third", "fourth", "fifth"] {
                XCTAssertFalse(try XCTUnwrap(view.element(id: id)?.renderObject as? LoomLayer).isHidden, "\(first): \(id)")
            }
        }
    }

    func testAMatchWhoseContainerGivesUpItsLayerIsShown() throws {
        let view = try makeView("""
        state open = false
        VStack(spacing: 0) {
            ZStack { if !open { Rect().fill(.red).frame(width: 40, height: 20).matchedGeometry("m").id("old") } }.clip(!open)
            if open { Rect().fill(.blue).frame(width: 40, height: 20).matchedGeometry("m").id("new"); Rect().fill(.green).frame(width: 40, height: 20).id("next") }
        }
        """, structural: 60)
        set(view, "open", .bool(true))
        for id in ["new", "next"] { XCTAssertFalse(try XCTUnwrap(view.element(id: id)?.renderObject as? LoomLayer).isHidden, id) }
    }

    func testAMatchThatWasToSinkLeavesTheNewOrderAlone() throws {
        let view = try makeView("""
        state open = false
        ZStack {
            if open { ZStack { Text("photo").id("photo"); Rect().fill(.green).frame(width: 9, height: 9).id("dot") }.fill(.blue).frame(width: 80, height: 40).matchedGeometry("m") }
            else { Rect().fill(.red).frame(width: 40, height: 20).matchedGeometry("m").transition("fade|fade/60+below") }
        }
        """, structural: 60)
        set(view, "open", .bool(true))
        let photo = try XCTUnwrap(view.element(id: "photo")?.renderObject as? LoomLayer), dot = try XCTUnwrap(view.element(id: "dot")?.renderObject as? LoomLayer)
        let order = try XCTUnwrap(dot.superlayer?.sublayers)
        XCTAssertLessThan(try XCTUnwrap(order.firstIndex { $0 === photo }), try XCTUnwrap(order.firstIndex { $0 === dot }))
    }

    func testALeavingLayerGoesWithItsRecycledRow() throws {
        for effect in ["", ".layerEffect(\"pixellate\", 4)"] {
            let view = try makeView("""
            state show = true
            ScrollView {
                List(spacing: 0) {
                    VStack { if show { Rect().fill(.red).frame(width: 40, height: 40).transition("slideRight|slideLeft").animation(duration: 60, curve: "easeOut").id("gone") } }.fill(.blue).frame(width: 300, height: 50)\(effect).id("row")
                    for i in range(40) { Text("\\(i)").frame(height: 40) }
                }
            }.id("list")
            """)
            let row = try XCTUnwrap(view.element(id: "row")?.renderObject as? LoomLayer)
            let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
            set(view, "show", .bool(false))
            XCTAssertTrue(gone.superlayer === row.contentHost)
            view.scroll(try XCTUnwrap(view.element(id: "list")), by: 900)
            XCTAssertNil(row.owner)
            XCTAssertNil(gone.superlayer)
        }
    }

    func testExitsThatStartLateAreShownToTheirEnd() throws {
        try XCTSkipIf(NSScreen.screens.isEmpty, "Core Animation starts no animation without a display")
        for (transition, length, stall) in [("", 0.3, 0.2), ("", 0.3, 0.4), (".transition(\"|fade/1/spring\")", 1, 0.4)] {
            let view = try makeView(rows.replacingOccurrences(of: "if show { ", with: "if show { Text(\"first\").id(\"first\"); ").replacingOccurrences(of: ".id(", with: transition + ".id("), structural: length, shown: true)
            let leaving = try ["first", "gone"].map { try XCTUnwrap(view.element(id: $0)?.renderObject as? LoomLayer) }
            CATransaction.begin()
            set(view, "show", .bool(false))
            Thread.sleep(forTimeInterval: stall)
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            for layer in leaving { XCTAssertNotNil(layer.superlayer, "left before its exit was committed") }
            CATransaction.commit()
            var start: Double?
            let deadline = Date().addingTimeInterval(5)
            while leaving.contains(where: { $0.superlayer != nil }), Date() < deadline {
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
                start = start ?? leaving[0].timingTracks(for: ["retire"]).first?.startTime
                if leaving.contains(where: { $0.superlayer == nil }) { XCTAssertGreaterThanOrEqual(CACurrentMediaTime(), try XCTUnwrap(start) + length, transition) }
            }
            for layer in leaving { XCTAssertNil(layer.superlayer) }
        }
    }

    func testALayerThatLeavesAsAnotherIsDoneIsShown() throws {
        let view = try makeView(cluster.replacingOccurrences(of: "duration: 0.1", with: "duration: 0.3"), shown: true)
        let (a, b) = (try XCTUnwrap(view.element(id: "a")?.renderObject as? LoomLayer), try XCTUnwrap(view.element(id: "b")?.renderObject as? LoomLayer))
        CATransaction.begin()
        set(view, "items", .list([.string("b"), .string("c")]))
        waitPastAnimations()
        CATransaction.commit()
        CATransaction.flush()
        Thread.sleep(forTimeInterval: 0.35)
        set(view, "items", .list([.string("c")]))
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        XCTAssertNil(a.superlayer)
        XCTAssertNotNil(b.superlayer)
        waitPastAnimations()
        waitPastAnimations()
        XCTAssertNil(b.superlayer)
    }

    func testALeavingLayerIsNotHeldByAPausedView() throws {
        for pausesFirst in [false, true] {
            let view = try makeView(rows, structural: 0.3, shown: true)
            let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
            if pausesFirst { view.setPlaybackActive(false) }
            set(view, "show", .bool(false))
            CATransaction.flush()
            view.setPlaybackActive(false)
            nextTurn()
            XCTAssertNotNil(gone.superlayer)
            waitPastAnimations()
            waitPastAnimations()
            XCTAssertNil(gone.superlayer)
        }
    }

    func testAResizedRowIsShownByAPausedView() throws {
        try XCTSkipIf(NSScreen.screens.isEmpty, "Core Animation starts no animation without a display")
        let view = try makeView(resizedRow, shown: true), root = try XCTUnwrap(view.layer)
        view.runtime.set("tall", .bool(true))
        view.updateNow(movingRows: 0.1)
        CATransaction.flush()
        view.setPlaybackActive(false)
        let copy = try XCTUnwrap(fadingCopy(in: root)), row = try XCTUnwrap(appearing(in: root))
        waitPastAnimations()
        XCTAssertNil(copy.superlayer)
        XCTAssertNil(row.animation(forKey: "ghostAppear"), "the row stays as faint as when the view was paused")
    }

    func testAStillShaderShowsWhatIsLeft() throws {
        try XCTSkipUnless(LoomShaders.isAvailable, "no Metal device")
        LoomShaderState.keepsCaptures = true
        TextLayer.reducesMotion = { false }
        defer {
            LoomShaderState.keepsCaptures = false
            TextLayer.reducesMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        }
        for content in ["if !over { Rect().frame(width: 40, height: 40).fill(\"#ff0000\") }", "Text(over ? \"Alpha gamma\" : \"Alpha beta\").contentTransition(\"textMorph\")"] {
            let source = "state over = false\nVStack { \(content) }.frame(width: 100, height: 40).colorEffect(\"identity\").id(\"shaded\")"
            let view = try makeView(source, structural: 0.2, shown: true), rest = try makeView(source.replacingOccurrences(of: "false", with: "true"), shown: true)
            waitForPictures(of: [view, rest])
            XCTAssertNotEqual(try picture(of: view), try picture(of: rest), content)
            set(view, "over", .bool(true))
            waitPastAnimations()
            waitPastAnimations()
            XCTAssertEqual(try picture(of: view), try picture(of: rest), content)
        }
    }

    private func capture(of view: LoomView) -> CGImage? {
        (view.element(id: "shaded")?.renderObject as? LoomLayer)?.shader?.lastCapture
    }

    private func waitForPictures(of views: [LoomView]) {
        let deadline = Date().addingTimeInterval(30)
        while views.contains(where: { capture(of: $0) == nil }), Date() < deadline { nextTurn() }
    }

    private func picture(of view: LoomView) throws -> Data {
        let image = try XCTUnwrap(capture(of: view))
        let context = try XCTUnwrap(CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return try XCTUnwrap(context.makeImage()?.dataProvider?.data as Data?)
    }

    func testAnExitOnAFastLayerIsOverSooner() throws {
        let view = try makeView(rows.replacingOccurrences(of: ".id(", with: ".transition(\"slideRight|slideLeft\").animation(duration: 1.2).speed(4).id("), shown: true)
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        XCTAssertEqual(gone.speed, 4)
        set(view, "show", .bool(false))
        waitPastAnimations()
        waitPastAnimations()
        XCTAssertNil(gone.superlayer)
    }

    func testALayerLeavesAtOnceWithoutAWindow() throws {
        let view = try loomView(rows, width: 300, height: 100)
        view.structuralAnimation = 60
        view.updateNow()
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        set(view, "show", .bool(false))
        XCTAssertNotNil(gone.superlayer)
        waitPastAnimations()
        XCTAssertNil(gone.superlayer)
    }

    func testAnExitTakesItsTimeOnlyInAWindowThatWasShown() throws {
        try XCTSkipIf(NSScreen.screens.isEmpty, "Core Animation starts no animation without a display")
        for wasShown in [false, true] {
            let view = try makeView(rows.replacingOccurrences(of: ".id(", with: ".transition(\"slideRight|slideLeft\").animation(duration: 0.3).id("), shown: wasShown)
            let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
            view.window?.orderOut(nil)
            set(view, "show", .bool(false))
            CATransaction.flush()
            nextTurn()
            XCTAssertEqual(gone.superlayer != nil, wasShown)
            waitPastAnimations()
            waitPastAnimations()
            XCTAssertNil(gone.superlayer)
        }
    }

    func testALeavingLayerGoesWithTheWindowOfItsView() throws {
        let view = try makeView(rows, structural: 60, shown: true)
        let window = try XCTUnwrap(view.window)
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        set(view, "show", .bool(false))
        window.contentView = nil
        window.contentView = view
        nextTurn()
        XCTAssertNotNil(gone.superlayer)
        window.contentView = nil
        nextTurn()
        XCTAssertNil(gone.superlayer)
    }

    func testNestedLeavingLayersArePooledOnce() throws {
        for outlastsItsBox in [false, true] {
            let view = try makeView("""
            state inner = true
            state boxes = [0, 1, 2, 3, 4, 5, 6, 7]
            state count = 0
            VStack(spacing: 0) {
                for box in boxes key box { ZStack { if inner { Rect().fill(.accent).frame(width: 9, height: 9) } }.fill(.blue).frame(width: 10, height: 10) }
                for row in range(count) key row { Rect().fill(.accent).frame(width: 9, height: 9) }
            }
            """, structural: outlastsItsBox ? 60 : 0.1, shown: true)
            set(view, "inner", .bool(false))
            view.structuralAnimation = 0.1
            set(view, "boxes", .list([]))
            CATransaction.flush()
            if outlastsItsBox { waitPastAnimations() }
            view.window?.contentView = nil
            nextTurn()
            view.structuralAnimation = 0
            set(view, "count", .int(16))
            var layers: [ObjectIdentifier] = []
            view.runtime.root.forEachDescendant { if $0.kind == .rect, let layer = $0.renderObject { layers.append(ObjectIdentifier(layer)) } }
            XCTAssertEqual(layers.count, 16)
            XCTAssertEqual(Set(layers).count, 16)
        }
    }

    func testALongExitDoesNotKeepTheRenderer() throws {
        weak var renderer: LoomPipelineHost?
        try autoreleasepool {
            let view = try makeView(rows, structural: 60, shown: true)
            renderer = view.renderer
            set(view, "show", .bool(false))
            windows.removeLast().contentView = nil
        }
        RunLoop.current.run(until: Date().addingTimeInterval(0.1))
        XCTAssertNil(renderer)
    }

    func testAnExitThatDoesNotBeginIsWaitedForOnceMore() throws {
        for visible in [true, false] {
            let view = try makeView(rows, structural: 0.1, shown: visible)
            let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
            LoomFrameCommit.beginFrames()
            CATransaction.begin()
            defer {
                CATransaction.commit()
                LoomFrameCommit.endFrames()
            }
            set(view, "show", .bool(false))
            waitPastAnimations()
            LoomFrameCommit.frame(bracket: true) {}
            XCTAssertEqual(gone.superlayer != nil, visible)
            waitPastAnimations()
            LoomFrameCommit.frame(bracket: true) {}
            XCTAssertNil(gone.superlayer)
        }
    }

    #if !LOOM_NO_SWIFT_ENGINE
    func testALayerThatLeavesAgainIsShownToItsNewEnd() throws {
        let view = try makeView(rows, structural: 0.1, shown: true)
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        LoomFrameCommit.beginFrames()
        defer { LoomFrameCommit.endFrames() }
        set(view, "show", .bool(false))
        view.renderer.finishRetirements()
        set(view, "show", .bool(true))
        XCTAssertTrue(view.element(id: "gone")?.renderObject === gone)
        view.structuralAnimation = 2
        set(view, "show", .bool(false))
        CATransaction.flush()
        waitPastAnimations()
        LoomFrameCommit.frame(bracket: true) {}
        XCTAssertNotNil(gone.superlayer)
    }
    #endif

    @MainActor func testAManualClockKeepsALeavingLayer() throws {
        let (view, clock) = try manualView(rows)
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        view.runtime.set("show", .bool(false))
        clock.advance()
        waitPastAnimations()
        XCTAssertNotNil(gone.superlayer)
    }

    @MainActor func testAManualClockKeepsTheCopyOfAResizedRow() throws {
        let (view, _) = try manualView(resizedRow)
        view.runtime.set("tall", .bool(true))
        view.updateNow(movingRows: 0.1)
        let copy = try XCTUnwrap(view.layer.flatMap(fadingCopy))
        waitPastAnimations()
        XCTAssertNotNil(copy.superlayer)
    }

    func testALeavingLayerGoesUnderADrivenClock() throws {
        let view = try makeView(rows, structural: 0.1)
        let clock = LoomFrameClock(view: view)
        view.frameClock = clock
        clock.drive(period: 1.0 / 60, from: 1)
        let gone = try XCTUnwrap(view.element(id: "gone")?.renderObject as? LoomLayer)
        view.runtime.set("show", .bool(false))
        clock.advanceManual(to: 1 + 1.0 / 60)
        CATransaction.flush()
        XCTAssertNotNil(gone.superlayer)
        waitPastAnimations()
        clock.advanceManual(to: 1 + 2.0 / 60)
        XCTAssertNil(gone.superlayer)
    }

    func testRetiredLayersStillLeaveWithoutFrames() throws {
        let view = try makeView(cluster)
        let a = try XCTUnwrap(view.element(id: "a")?.renderObject as? LoomLayer)
        set(view, "items", .list([.string("b"), .string("c")]))
        CATransaction.flush()
        XCTAssertNotNil(a.superlayer)
        waitPastAnimations()
        XCTAssertNil(a.superlayer)
    }

    func testRetiredLayersLeaveWhenFramesStopBeforeTheirFrame() throws {
        let view = try makeView(cluster)
        let a = try XCTUnwrap(view.element(id: "a")?.renderObject as? LoomLayer)
        LoomFrameCommit.beginFrames()
        set(view, "items", .list([.string("b"), .string("c")]))
        CATransaction.flush()
        waitPastAnimations()
        XCTAssertNotNil(a.superlayer)
        LoomFrameCommit.endFrames()
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        XCTAssertNil(a.superlayer)
    }
}
