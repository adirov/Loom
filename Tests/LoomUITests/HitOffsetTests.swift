import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable @_spi(LoomTools) import LoomUI

private final class PointerWindow: NSWindow {
    var cursor = CGPoint.zero
    override var mouseLocationOutsideOfEventStream: NSPoint { cursor }
}

final class HitOffsetTests: LoomUITestCase {
    static let behaviors = [
        "1. A view moved with offset takes taps where it is drawn, not at its layout frame",
        "2. Hover (onHover, hoverColor) follows the drawn position",
        "3. A hold (onLongPress) and a context menu (onMenu) start where the view is drawn",
        "4. Accessibility frames, tooltips and the agent tree report the drawn frame, also for layerless children of an offset view",
        "5. Nested offsets add up, and the local point a handler gets is in the view's own coordinates",
        "6. Offsets inside a scrolled ScrollView and in lazy List rows hit where drawn",
        "7. A child offset outside its parent's layout frame still hits where drawn, unless the parent clips",
        "8. An aboveNatives view moved with offset takes clicks where it is drawn and leaves its layout frame to the native below",
        "9. Scale and rotation map hits like they draw; a view scaled to zero takes no hits",
        "10. Layout is unaffected: an offset view keeps its layout frame and its siblings do not move",
        "11. A drag's grab point is in the drawn view's own coordinates",
        "12. A Spacer has no layer of its own and follows the same rules: taps, hover, drags and frames are where its offset and scale put it",
    ]

    private var boxes: [String: NSView] = [:]

    override func tearDown() {
        boxes = [:]
        super.tearDown()
    }

    private func makeView(_ source: String, window: NSWindow? = nil, trust: LoomTrust = .app, configure: (LoomView) -> Void = { _ in }) throws -> LoomView {
        let frame = NSRect(x: 0, y: 0, width: 300, height: 400)
        let window = window ?? NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let container = FlippedContainer(frame: frame)
        let view = LoomView(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: container.bounds, trust: trust)
        configure(view)
        view.media = { [weak self] e, _ in
            let box = EmptyControl()
            self?.boxes[e.style.image] = box.view
            return box
        }
        container.addSubview(view)
        window.contentView = container
        windows.append(window)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func event(_ type: NSEvent.EventType, _ view: LoomView, _ p: CGPoint) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(p, to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: type == .mouseMoved ? 0 : 1, pressure: type == .leftMouseUp || type == .mouseMoved ? 0 : 1))
    }

    private func click(_ view: LoomView, _ p: CGPoint) throws {
        view.mouseDown(with: try event(.leftMouseDown, view, p))
        view.mouseUp(with: try event(.leftMouseUp, view, p))
    }

    private func tapped(_ view: LoomView, at p: CGPoint) -> Element? {
        view.hit(view.runtime.root, p) { $0.style.onTap != nil }?.0
    }

    func testTapsLandWhereTheViewIsDrawn() throws {
        let view = try makeView(Self.fixture("hit-offset-pill"))
        let pill = try XCTUnwrap(view.element(id: "pill"))
        XCTAssertTrue(tapped(view, at: CGPoint(x: 160, y: 210)) === pill, Self.behaviors[0])
        XCTAssertFalse(tapped(view, at: CGPoint(x: 10, y: 10)) === pill, Self.behaviors[0])
        try click(view, CGPoint(x: 205, y: 225))
        XCTAssertEqual(int(view, "taps"), 1, Self.behaviors[0])
        XCTAssertEqual(int(view, "under"), 0, Self.behaviors[0])
        try click(view, CGPoint(x: 20, y: 15))
        XCTAssertEqual(int(view, "taps"), 1, Self.behaviors[0])
        XCTAssertEqual(int(view, "under"), 1, Self.behaviors[0])
        XCTAssertEqual(pill.frame, CGRect(x: 0, y: 0, width: 60, height: 30), Self.behaviors[9])
        XCTAssertEqual(try XCTUnwrap(view.element(id: "sibling")).frame.minX, 70, Self.behaviors[9])
    }

    func testHoverFollowsTheDrawnPosition() throws {
        let view = try makeView(Self.fixture("hit-offset-hover-follows-the-drawn-position"))
        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 10, y: 10)))
        XCTAssertEqual(int(view, "over"), 0, Self.behaviors[1])
        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 170, y: 215)))
        XCTAssertEqual(int(view, "over"), 1, Self.behaviors[1])
        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 30, y: 10)))
        XCTAssertEqual(int(view, "over"), 0, Self.behaviors[1])
        let b = try XCTUnwrap(view.element(id: "b"))
        XCTAssertTrue(view.hit(view.runtime.root, CGPoint(x: 40, y: 310)) { $0.style.hoverColor != nil }?.0 === b, Self.behaviors[1])
        XCTAssertNil(view.hit(view.runtime.root, CGPoint(x: 40, y: 10)) { $0.style.hoverColor != nil }, Self.behaviors[1])
    }

    func testThemeSwitchKeepsPointerBackgroundsInTheNewPalette() throws {
        let view = try makeView(Self.fixture("hit-offset-theme-switch-keeps-pointer-backgrounds-in-the-new-palette"))
        func color(_ id: String) throws -> CGColor? {
            let item = try XCTUnwrap(view.element(id: id))
            return try XCTUnwrap(item.renderObject as? CALayer).backgroundColor
        }
        let point = CGPoint(x: 40, y: 18)
        view.mouseMoved(with: try event(.mouseMoved, view, point))
        XCTAssertEqual(try color("themed"), LoomTheme.light.colors["accent"])
        let originalRenders = view.renderPasses
        view.theme = .dark
        XCTAssertEqual(try color("themed"), LoomTheme.dark.colors["accent"])
        XCTAssertEqual(try color("pressOnly"), LoomTheme.dark.colors["surface"])
        XCTAssertEqual(view.renderPasses, originalRenders)

        view.mouseDown(with: try event(.leftMouseDown, view, point))
        XCTAssertEqual(try color("themed"), LoomTheme.dark.colors["red"])
        view.theme = .light
        XCTAssertEqual(try color("themed"), LoomTheme.light.colors["red"])
        view.mouseUp(with: try event(.leftMouseUp, view, point))
        XCTAssertEqual(try color("themed"), LoomTheme.light.colors["accent"])
        XCTAssertEqual(int(view, "taps"), 1)

        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 130, y: 18)))
        let literal = LoomTheme.rgb(0x008844)
        XCTAssertEqual(try color("literal"), literal)
        view.theme = .dark
        XCTAssertEqual(try color("literal"), literal)
        XCTAssertEqual(try color("themed"), LoomTheme.rgb(0x663399))
        XCTAssertEqual(try color("pressOnly"), LoomTheme.dark.colors["surface"])

        let pressOnlyPoint = CGPoint(x: 220, y: 18)
        view.mouseMoved(with: try event(.mouseMoved, view, pressOnlyPoint))
        view.mouseDown(with: try event(.leftMouseDown, view, pressOnlyPoint))
        XCTAssertEqual(try color("pressOnly"), LoomTheme.dark.colors["green"])
        view.theme = .light
        XCTAssertEqual(try color("pressOnly"), LoomTheme.light.colors["green"])
        view.mouseUp(with: try event(.leftMouseUp, view, pressOnlyPoint))
        XCTAssertEqual(try color("pressOnly"), LoomTheme.light.colors["surface"])
    }

    func testHoldAndMenuStartWhereTheViewIsDrawn() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        let view = try makeView(Self.fixture("hit-offset-pill"), window: window)
        let savedSchedule = LoomView.scheduleLongPressWork
        var pendingLongPress: DispatchWorkItem?
        LoomView.scheduleLongPressWork = { _, item in pendingLongPress = item }
        defer { LoomView.scheduleLongPressWork = savedSchedule }
        func hold(_ p: CGPoint) throws {
            pendingLongPress = nil
            let down = try event(.leftMouseDown, view, p)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            if let item = pendingLongPress, !item.isCancelled { item.perform() }
            view.mouseUp(with: try event(.leftMouseUp, view, p))
        }
        try hold(CGPoint(x: 20, y: 15))
        XCTAssertEqual(int(view, "holds"), 0, Self.behaviors[2])
        try hold(CGPoint(x: 180, y: 215))
        XCTAssertEqual(int(view, "holds"), 1, Self.behaviors[2])
        view.rightMouseDown(with: try event(.rightMouseDown, view, CGPoint(x: 20, y: 15)))
        XCTAssertEqual(int(view, "menus"), 0, Self.behaviors[2])
        view.rightMouseDown(with: try event(.rightMouseDown, view, CGPoint(x: 180, y: 215)))
        XCTAssertEqual(int(view, "menus"), 1, Self.behaviors[2])
    }

    func testAccessibilityTooltipAndTreeFramesAreDrawn() throws {
        let view = try makeView(Self.fixture("hit-offset-accessibility-tooltip-and-tree-frames-are-drawn"))
        let pill = try XCTUnwrap(view.element(id: "pill"))
        let drawn = CGRect(x: 150, y: 200, width: 60, height: 30)
        XCTAssertEqual(view.rect(of: pill), drawn, Self.behaviors[3])
        XCTAssertEqual(view.drawnFrameInRoot(pill), drawn, Self.behaviors[3])
        let window = try XCTUnwrap(view.window)
        XCTAssertEqual(view.screenFrame(pill, clipped: true), window.convertToScreen(view.convert(drawn, to: nil)), Self.behaviors[3])
        XCTAssertEqual(view.tooltipRegions.first { $0.text == "pill" }?.rect, drawn, Self.behaviors[3])
        let inner = try XCTUnwrap(view.element(id: "inner"))
        let innerDrawn = CGRect(x: 44, y: 104, width: inner.frame.width, height: inner.frame.height)
        XCTAssertEqual(view.drawnFrameInRoot(inner), innerDrawn, Self.behaviors[3])
        XCTAssertEqual(view.rect(of: inner), innerDrawn, Self.behaviors[3])
        XCTAssertEqual(view.frameInRoot(inner).origin, CGPoint(x: 4, y: 4), Self.behaviors[9])
        let tree = view.agentTree(limit: 50)
        XCTAssertTrue(tree.contains { ($0["frame"] as? [Int]) == [150, 200, 60, 30] }, Self.behaviors[3])
    }

    func testNestedOffsetsAddUpAndLocalPointsAreOwn() throws {
        let view = try makeView(Self.fixture("hit-offset-nested-offsets-add-up-and-local-points-are-own"))
        let leaf = try XCTUnwrap(view.element(id: "leaf"))
        let r = try XCTUnwrap(view.hit(view.runtime.root, CGPoint(x: 95, y: 125)) { $0.style.onTap != nil })
        XCTAssertTrue(r.0 === leaf, Self.behaviors[4])
        XCTAssertEqual(r.1, CGPoint(x: 5, y: 5), Self.behaviors[4])
        XCTAssertNil(view.hit(view.runtime.root, CGPoint(x: 5, y: 5)) { $0.style.onTap != nil }, Self.behaviors[4])
        XCTAssertEqual(view.drawnFrameInRoot(leaf), CGRect(x: 90, y: 120, width: 50, height: 50), Self.behaviors[4])
        XCTAssertEqual(view.drawnPoint(CGPoint(x: 100, y: 130), in: leaf), CGPoint(x: 10, y: 10), Self.behaviors[4])
        view.doubleTapMouseUp(CGPoint(x: 97, y: 128), clicks: 2)
        XCTAssertEqual(int(view, "lx"), 7, Self.behaviors[4])
        XCTAssertEqual(int(view, "ly"), 8, Self.behaviors[4])
    }

    func testOffsetsInsideAScrolledScrollViewAndLazyRows() throws {
        let view = try makeView("""
        state taps = 0
        state rowTaps = 0
        ScrollView {
            List(spacing: 0) {
                for i in range(200) {
                    ZStack(alignment: .topLeading) {
                        Rect().frame(width: 300, height: 40).background("#ffffff").onTap { rowTaps += 1 }
                        Rect().frame(width: 30, height: 20).background("#ff0000").offset(x: 200, y: 10).onTap { taps = i }.id("pill\\(i)")
                    }.frame(height: 40).fillWidth()
                }
            }
        }.id("scroll")
        """)
        let scroll = try XCTUnwrap(view.element(id: "scroll"))
        view.scroll(scroll, by: 2000)
        view.updateNow()
        CATransaction.flush()
        let offset = scroll.scrollOffset.y
        XCTAssertGreaterThan(offset, 0, Self.behaviors[5])
        let row = Int((offset + 105) / 40)
        let y = CGFloat(row * 40) - offset + 15
        let pill = try XCTUnwrap(view.element(id: "pill\(row)"))
        XCTAssertTrue(tapped(view, at: CGPoint(x: 210, y: y)) === pill, Self.behaviors[5])
        XCTAssertFalse(tapped(view, at: CGPoint(x: 10, y: y)) === pill, Self.behaviors[5])
        try click(view, CGPoint(x: 210, y: y))
        XCTAssertEqual(int(view, "taps"), row, Self.behaviors[5])
        XCTAssertEqual(int(view, "rowTaps"), 0, Self.behaviors[5])
        XCTAssertEqual(view.rect(of: pill).minX, 200, accuracy: 0.001, Self.behaviors[5])
        XCTAssertEqual(view.drawnFrameInRoot(pill).minY, y - 5, accuracy: 0.001, Self.behaviors[5])
    }

    func testChildrenOutsideTheParentFrameHitUnlessTheParentClips() throws {
        let view = try makeView(Self.fixture("hit-offset-children-outside-the-parent-frame-hit-unless-the-parent-clips"))
        let out = try XCTUnwrap(view.element(id: "out"))
        XCTAssertTrue(tapped(view, at: CGPoint(x: 170, y: 30)) === out, Self.behaviors[6])
        try click(view, CGPoint(x: 170, y: 30))
        XCTAssertEqual(int(view, "taps"), 1, Self.behaviors[6])
        XCTAssertNil(view.hit(view.runtime.root, CGPoint(x: 170, y: 30)) { $0.style.id == "box" }, Self.behaviors[6])
        try click(view, CGPoint(x: 170, y: 80))
        XCTAssertEqual(int(view, "clipped"), 0, Self.behaviors[6])
        try click(view, CGPoint(x: 20, y: 120))
        XCTAssertEqual(int(view, "kept"), 1, Self.behaviors[6])
    }

    func testAnAboveNativesViewMovedWithOffsetTakesItsDrawnClicks() throws {
        let view = try makeView(Self.fixture("hit-offset-an-above-natives-view-moved-with-offset-takes-its-drawn-clicks"))
        let native = try XCTUnwrap(boxes["under"])
        let container = try XCTUnwrap(view.superview)
        func hit(_ p: CGPoint) -> NSView? { container.hitTest(container.convert(p, to: container.superview)) }
        XCTAssertNotNil(view.raisedView, Self.behaviors[7])
        XCTAssertTrue(hit(CGPoint(x: 130, y: 210)) === view, Self.behaviors[7])
        XCTAssertTrue(hit(CGPoint(x: 10, y: 10)) === native, Self.behaviors[7])
        try click(view, CGPoint(x: 130, y: 210))
        XCTAssertEqual(int(view, "taps"), 1, Self.behaviors[7])
    }

    func testAnAboveNativesViewInsideAScrollMovedWithOffset() throws {
        let view = try makeView(Self.fixture("hit-offset-an-above-natives-view-inside-a-scroll-moved-with-offset")) {
            $0.hostedViewsFollowScroll = true
            $0.aboveNativesInScrolls = true
        }
        let avatar = try XCTUnwrap(boxes["avatar"])
        func hit(_ p: CGPoint) -> NSView? { view.hitTest(view.convert(p, to: view.superview)) }
        XCTAssertEqual(view.scrollRaisedViews.count, 1, Self.behaviors[7])
        XCTAssertTrue(hit(CGPoint(x: 70, y: 92)) === view, Self.behaviors[7])
        XCTAssertTrue(hit(CGPoint(x: 30, y: 20)) === avatar, Self.behaviors[7])
        try click(view, CGPoint(x: 70, y: 92))
        XCTAssertEqual(int(view, "taps"), 1, Self.behaviors[7])
    }

    func testScaleAndRotationMapHits() throws {
        let view = try makeView(Self.fixture("hit-offset-scale-and-rotation-map-hits"))
        let big = try XCTUnwrap(view.element(id: "big"))
        let turned = try XCTUnwrap(view.element(id: "turned"))
        XCTAssertTrue(tapped(view, at: CGPoint(x: 85, y: 85)) === big, Self.behaviors[8])
        XCTAssertTrue(tapped(view, at: CGPoint(x: 155, y: 155)) === big, Self.behaviors[8])
        XCTAssertNil(tapped(view, at: CGPoint(x: 75, y: 75)), Self.behaviors[8])
        XCTAssertTrue(tapped(view, at: CGPoint(x: 150, y: 220)) === turned, Self.behaviors[8])
        XCTAssertNil(tapped(view, at: CGPoint(x: 105, y: 260)), Self.behaviors[8])
        XCTAssertNil(tapped(view, at: CGPoint(x: 30, y: 30)), Self.behaviors[8])
        XCTAssertEqual(view.drawnFrameInRoot(big), CGRect(x: 80, y: 80, width: 80, height: 80), Self.behaviors[8])
    }

    func testDrawnCardLayersUnderAZeroSizeGroupHitWhereDrawn() throws {
        let view = try makeView(Self.fixture("hit-offset-drawn-card-layers-under-a-zero-size-group-hit-where-drawn"))
        try click(view, CGPoint(x: 20, y: 30))
        XCTAssertEqual(view.runtime.value(of: "taps"), .string(""), Self.behaviors[6])
        try click(view, CGPoint(x: 100, y: 40))
        XCTAssertEqual(view.runtime.value(of: "taps"), .string("open"), Self.behaviors[6])
        XCTAssertNotNil(view.hit(view.runtime.root, CGPoint(x: 100, y: 90)) { $0.style.hoverColor != nil }, Self.behaviors[6])
        XCTAssertEqual(view.tooltipRegions.first { $0.text == "Details" }?.rect, CGRect(x: 70, y: 80, width: 120, height: 30), Self.behaviors[3])
    }

    func testDragGrabIsInTheDrawnViewsCoordinates() throws {
        let view = try makeView(Self.fixture("hit-offset-drag-grab-is-in-the-drawn-views-coordinates"))
        view.mouseDown(with: try event(.leftMouseDown, view, CGPoint(x: 110, y: 70)))
        view.mouseDragged(with: try event(.leftMouseDragged, view, CGPoint(x: 130, y: 90)))
        view.mouseUp(with: try event(.leftMouseUp, view, CGPoint(x: 130, y: 90)))
        XCTAssertEqual(int(view, "gx"), 10, Self.behaviors[10])
        XCTAssertEqual(int(view, "gy"), 20, Self.behaviors[10])
    }

    func testASpacerTakesThePointerWhereItsOffsetPutsIt() throws {
        let view = try makeView(Self.fixture("hit-offset-a-spacer-takes-the-pointer-where-its-offset-puts-it"))
        let moved = try XCTUnwrap(view.element(id: "moved")), scaled = try XCTUnwrap(view.element(id: "scaled"))
        XCTAssertTrue(tapped(view, at: CGPoint(x: 160, y: 210)) === moved, Self.behaviors[11])
        XCTAssertNil(tapped(view, at: CGPoint(x: 10, y: 10)), Self.behaviors[11])
        XCTAssertTrue(tapped(view, at: CGPoint(x: 205, y: 85)) === scaled, Self.behaviors[11])
        XCTAssertEqual(view.drawnFrameInRoot(moved), CGRect(x: 150, y: 200, width: 60, height: 30), Self.behaviors[11])
        XCTAssertEqual(view.rect(of: moved), CGRect(x: 150, y: 200, width: 60, height: 30), Self.behaviors[11])
        XCTAssertEqual(view.drawnFrameInRoot(scaled), CGRect(x: 200, y: 80, width: 80, height: 80), Self.behaviors[11])
        try click(view, CGPoint(x: 10, y: 10))
        XCTAssertEqual(int(view, "taps"), 0, Self.behaviors[11])
        try click(view, CGPoint(x: 205, y: 225))
        XCTAssertEqual(int(view, "taps"), 1, Self.behaviors[11])
        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 170, y: 215)))
        XCTAssertEqual(int(view, "over"), 1, Self.behaviors[11])
        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 10, y: 10)))
        XCTAssertEqual(int(view, "over"), 0, Self.behaviors[11])
        view.rightMouseDown(with: try event(.rightMouseDown, view, CGPoint(x: 10, y: 10)))
        XCTAssertEqual(int(view, "menus"), 0, Self.behaviors[11])
        view.rightMouseDown(with: try event(.rightMouseDown, view, CGPoint(x: 180, y: 215)))
        XCTAssertEqual(int(view, "menus"), 1, Self.behaviors[11])
        view.mouseDown(with: try event(.leftMouseDown, view, CGPoint(x: 30, y: 320)))
        view.mouseDragged(with: try event(.leftMouseDragged, view, CGPoint(x: 50, y: 340)))
        view.mouseUp(with: try event(.leftMouseUp, view, CGPoint(x: 50, y: 340)))
        XCTAssertEqual([int(view, "gx"), int(view, "gy")], [10, 20], Self.behaviors[11])
    }

    func testAMovedSpacerInsideMovedAndScaledParents() throws {
        let view = try makeView(Self.fixture("hit-offset-a-moved-spacer-inside-moved-and-scaled-parents"))
        for (id, frame) in [("still", CGRect(x: 40, y: 100, width: 20, height: 20)), ("moved", CGRect(x: 100, y: 110, width: 20, height: 20)),
                            ("doubled", CGRect(x: 95, y: 265, width: 40, height: 40))] {
            let spacer = try XCTUnwrap(view.element(id: id))
            XCTAssertEqual(view.drawnFrameInRoot(spacer), frame, id)
            for p in [CGPoint(x: frame.minX + 1, y: frame.minY + 1), CGPoint(x: frame.maxX - 1, y: frame.maxY - 1)] {
                XCTAssertTrue(tapped(view, at: p) === spacer, "\(id) at \(p)")
            }
        }
        XCTAssertNil(tapped(view, at: CGPoint(x: 80, y: 230)), Self.behaviors[11])
    }

    func testASpacerFollowsAChangingOffsetAndAScroll() throws {
        let view = try makeView("""
        state shift = 100
        ScrollView {
            List(spacing: 0) {
                for i in range(100) {
                    ZStack(alignment: .topLeading) {
                        Spacer().frame(width: 30, height: 20).offset(x: shift, y: 10).onTap {}.id("spot\\(i)")
                    }.frame(height: 40).fillWidth()
                }
            }
        }.id("scroll")
        """)
        let scroll = try XCTUnwrap(view.element(id: "scroll"))
        for (shift, scrolled) in [(100, 0), (200, 0), (200, 2000), (0, 2000), (150, 2000)] {
            view.runtime.set("shift", .int(shift))
            view.scroll(scroll, by: CGFloat(scrolled) - scroll.scrollOffset.y)
            view.updateNow()
            CATransaction.flush()
            let row = scrolled / 40 + 2, spot = try XCTUnwrap(view.element(id: "spot\(row)"))
            for x in [0, 100, 150, 200] {
                XCTAssertEqual(tapped(view, at: CGPoint(x: x + 5, y: 95)) === spot, x == shift, "shift \(shift), scrolled \(scrolled), x \(x)")
            }
        }
    }

    func testADragOfASpacerGoesOnWhenItsOffsetChanges() throws {
        for area in ["Rect()", "Spacer()"] {
            let view = try makeView("""
            state lift = 40
            state starts = 0
            state ends = 0
            state mx = 0
            state my = 0
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 200, height: 200).background("#eeeeee")
                \(area).frame(width: 44, height: 44).offset(x: 78, y: 78 + lift).onDrag {
                    if began { starts += 1; lift = 0 }
                    mx = dx
                    my = dy
                    if ended { ends += 1 }
                }
            }.fillWidth().fillHeight()
            """)
            func drag(from p: CGPoint) throws {
                view.mouseDown(with: try event(.leftMouseDown, view, p))
                for step in [10, 20] as [CGFloat] {
                    view.mouseDragged(with: try event(.leftMouseDragged, view, CGPoint(x: p.x + step, y: p.y + step / 2)))
                    view.updateNow()
                }
                view.mouseUp(with: try event(.leftMouseUp, view, CGPoint(x: p.x + 20, y: p.y + 10)))
            }
            try drag(from: CGPoint(x: 10, y: 10))
            XCTAssertEqual(["starts", "ends", "mx", "my"].map { int(view, $0) }, [0, 0, 0, 0], area)
            try drag(from: CGPoint(x: 100, y: 140))
            XCTAssertEqual(["starts", "ends", "mx", "my", "lift"].map { int(view, $0) }, [1, 1, 20, 10, 0], area)
            try drag(from: CGPoint(x: 100, y: 100))
            XCTAssertEqual(["starts", "ends"].map { int(view, $0) }, [2, 2], area)
        }
    }

    func testASpacerPushedOutOfItsParentByATextTakesClicksThere() throws {
        let view = try makeView(Self.fixture("hit-offset-a-spacer-pushed-out-of-its-parent-by-a-text-takes-clicks-there"))
        let spot = try XCTUnwrap(view.element(id: "spot"))
        #if !LOOM_NO_SWIFT_ENGINE
        let motions = view.renderer.motionRenders
        #endif
        XCTAssertLessThan(spot.frame.maxX + 60, 100)
        set(view, "label", .string("aaaaaa"))
        CATransaction.flush()
        #if !LOOM_NO_SWIFT_ENGINE
        XCTAssertEqual(view.renderer.motionRenders, motions + 1)
        #endif
        XCTAssertLessThan(spot.frame.maxX, 100)
        XCTAssertGreaterThan(spot.frame.maxX + 60, 104)
        XCTAssertTrue(tapped(view, at: CGPoint(x: spot.frame.maxX + 58, y: spot.frame.midY)) === spot, Self.behaviors[11])
    }

    func testHoverAndPressColoursFillABoxWithUnequalCorners() throws {
        for corners in ["cornerRadius(12).cornerRadius(bottomLeading: 4)", "cornerRadius(12, curve: \"path\")", "cornerRadius(12, curve: \"drawn\")"] {
            for base in ["", ".background(\"#0000ff\")"] {
                let view = try makeView("""
                ZStack(alignment: .topLeading) {
                    HStack { }.frame(width: 80, height: 36)\(base).\(corners).hoverColor("#00ff00").pressColor("#ff0000").onTap { }.id("button")
                }.fillWidth().fillHeight()
                """)
                let button = try XCTUnwrap(view.element(id: "button")?.renderObject as? LoomLayer)
                func shown() -> CGColor? {
                    XCTAssertNil(button.backgroundColor, "\(corners)\(base): the colour must not leave the rounded shape")
                    return button.drawnBox?.color ?? (button.sublayers?.first { $0 is LoomBoxFillLayer } as? LoomBoxFillLayer)?.fillColor
                }
                let resting = base.isEmpty ? nil : LoomTheme.rgb(0x0000ff), point = CGPoint(x: 40, y: 18)
                XCTAssertEqual(shown(), resting, corners)
                view.mouseMoved(with: try event(.mouseMoved, view, point))
                XCTAssertEqual(shown(), LoomTheme.rgb(0x00ff00), "\(corners)\(base) hovered")
                view.mouseDown(with: try event(.leftMouseDown, view, point))
                XCTAssertEqual(shown(), LoomTheme.rgb(0xff0000), "\(corners)\(base) pressed")
                view.mouseUp(with: try event(.leftMouseUp, view, point))
                view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 200, y: 200)))
                XCTAssertEqual(shown(), resting, "\(corners)\(base) after the pointer left")
            }
        }
    }

    func testAPressedBadgeWithDrawnCornersKeepsItsText() throws {
        let view = try makeView(Self.fixture("hit-offset-a-pressed-badge-with-drawn-corners-keeps-its-text"))
        let badge = try XCTUnwrap(view.element(id: "badge")?.renderObject as? LoomLayer), point = CGPoint(x: 20, y: 10)
        for (press, colour) in [(true, 0xff0000), (false, 0x0000ff)] as [(Bool, UInt32)] {
            if press { view.mouseDown(with: try event(.leftMouseDown, view, point)) } else { view.mouseUp(with: try event(.leftMouseUp, view, point)) }
            XCTAssertEqual(badge.drawnBox?.color, LoomTheme.rgb(colour))
            XCTAssertNil(badge.backgroundColor, "the colour must not leave the rounded shape")
            XCTAssertTrue((view.element(id: "count")?.renderObject as? CALayer)?.superlayer === badge)
        }
    }
}
