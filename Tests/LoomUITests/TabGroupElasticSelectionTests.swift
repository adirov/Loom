import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TabGroupElasticSelectionTests: XCTestCase {
    private var views: [LoomView] = []
    private var application: NSApplication?
    private var savedReduceMotion = LoomTabGroup.reduceMotion
    private var savedLensEnabled = LoomTabGroup.lensEnabled
    private var savedNow = LoomTabGroup.now
    private var savedEventTime = LoomTabGroup.eventTime
    private var clock: TimeInterval = 1
    private let origin = CGPoint(x: 20, y: 100)
    private let rest: [Double] = [1, 1, 0, 0]

    override func setUp() {
        super.setUp()
        application = NSApp
        if ProcessInfo.processInfo.environment["LOOM_WINDOWLESS_TESTS"] == "1" { XCTAssertNil(application) }
        savedReduceMotion = LoomTabGroup.reduceMotion
        savedLensEnabled = LoomTabGroup.lensEnabled
        savedNow = LoomTabGroup.now
        savedEventTime = LoomTabGroup.eventTime
        LoomTabGroup.install()
        LoomTabGroup.reduceMotion = { false }
        LoomTabGroup.lensEnabled = { false }
        LoomTabGroup.now = { 10 }
        LoomTabGroup.eventTime = { 10 }
    }

    override func tearDown() {
        for view in views {
            XCTAssertNil(view.window)
        }
        views.removeAll()
        LoomTabGroup.reduceMotion = savedReduceMotion
        LoomTabGroup.lensEnabled = savedLensEnabled
        LoomTabGroup.now = savedNow
        LoomTabGroup.eventTime = savedEventTime
        XCTAssertTrue(NSApp === application)
        super.tearDown()
    }

    private func document(elastic: Bool? = true, reorder: Bool = false, width: CGFloat = 333, count: Int = 4, selected: Int = 1) throws -> Document {
        try Document(data: LoomCompiler.compile("""
        meta tabGroup = "tabs"
        meta tabGroupState = "group"
        meta structuralAnimation = 0
        \(elastic.map { "meta tabGroupElasticSelection = \($0)" } ?? "")
        state group = ["selected": \(selected), "reorder": \(reorder), "hidden": false]
        state tabs = range(\(count))
        state width = \(width)
        state log = ""
        on tabPreview(index, animated) { log = log + "p" + str(index) + ";" }
        on tabSelect(index, dragged) {
            log = log + "s" + str(index) + (dragged ? "d" : "") + ";"
            group = ["selected": index, "reorder": group.reorder, "hidden": group.hidden]
        }
        on tabRepeat(index) { log = log + "r" + str(index) + ";" }
        on tabReorder(from, to) { log = log + "m" + str(from) + str(to) + ";" }
        func left(i) = floor((4 + (width - 8) * i / max(1, count(tabs))) * 2) / 2
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(count(tabs)) key tabs[i] {
                        Rect().background(.text).frame(width: left(i + 1) - left(i), height: 40)
                            .margin(leading: left(i), top: 4).id("tabs.item." + str(tabs[i]))
                            .accessibility(str(tabs[i]), role: "radioButton", value: i == group.selected)
                    }
                }.id("tabs.items").frame(width: width, height: 48).background(.surface)
            }.id("tabs").frame(width: width, height: 48).background(.surface)
                .margin(leading: 20, top: 100).accessibility("Tabs", role: "tabGroup")
        }.frame(width: 560, height: 200)
        """).encoded())
    }

    private func makeView(elastic: Bool? = true, reorder: Bool = false, width: CGFloat = 333, count: Int = 4, selected: Int = 1) throws -> LoomView {
        let view = LoomView(document: try document(elastic: elastic, reorder: reorder, width: width, count: count, selected: selected), frame: CGRect(x: 0, y: 0, width: 560, height: 200))
        views.append(view)
        view.updateNow()
        XCTAssertNil(view.window)
        XCTAssertTrue(NSApp === application)
        XCTAssertEqual(view.rustPage?.isLive, true)
        clock = 1
        view.rustPage?.clock = { [unowned self] in self.clock }
        show(view)
        return view
    }

    private func show(_ view: LoomView, at time: TimeInterval? = nil) {
        if let time { clock = time }
        view.rustPage?.sync(.motion)
        view.rustPage?.flushPendingSync()
    }

    private func tabs(_ view: LoomView, _ ids: [Int] = [0, 1, 2, 3]) -> MountedTabs { MountedTabs(view: view, ids: ids.map { "tabs.item.\($0)" }) }

    private func layout(width: CGFloat = 333, count: Int = 4) -> LoomTabGroupLayout {
        LoomTabGroupLayout(size: CGSize(width: width, height: 48), count: count, scale: 2)
    }

    private func center(_ index: Int, width: CGFloat = 333, count: Int = 4) -> CGPoint {
        let frame = layout(width: width, count: count).itemFrames[index]
        return CGPoint(x: frame.midX, y: frame.midY)
    }

    private func send(_ view: LoomView, _ type: NSEvent.EventType, _ point: CGPoint, at time: TimeInterval) {
        clock = time
        let sent = event(view, type, CGPoint(x: origin.x + point.x, y: origin.y + point.y), at: 0)
        switch type {
        case .leftMouseDown: view.mouseDown(with: sent)
        case .leftMouseDragged: view.mouseDragged(with: sent)
        default: view.mouseUp(with: sent)
        }
        show(view)
    }

    private func cancelAtOnce(_ view: LoomView) {
        for reduced in [true, false] {
            LoomTabGroup.reduceMotion = { reduced }
            view.updateNow()
            show(view)
        }
    }

    private func chosen(_ view: LoomView) -> Int? {
        guard case let .record(group)? = view.runtime.value(of: "group"), case let .int(index)? = group["selected"] else { return nil }
        return index
    }

    private func log(_ view: LoomView) -> String { view.runtime.value(of: "log")?.text ?? "" }

    private func values(_ transform: CATransform3D) -> [Double] { [transform.m11, transform.m22, transform.m41, transform.m42].map { Double($0) } }

    private func assertStretch(_ actual: [Double]?, _ expected: [Double], _ message: String = "", file: StaticString = #filePath, line: UInt = #line) {
        guard let actual, actual.count == 4 else { return XCTFail("no stretch " + message, file: file, line: line) }
        for (shown, wanted) in zip(actual, expected) { XCTAssertEqual(shown, wanted, accuracy: 0.000001, message, file: file, line: line) }
    }

    private func assertSpring(_ shown: MountedTabs, _ spring: LoomGlassPressSpringParameters, _ message: String = "", file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(shown.spring, [spring.mass, spring.stiffness, spring.damping].map { Double($0) }, message, file: file, line: line)
    }

    private func assertResting(_ view: LoomView, selected: Int, animated: Bool = false, spring: LoomGlassPressSpringParameters = .liftOff, _ message: String = "", file: StaticString = #filePath, line: UInt = #line) {
        let shown = tabs(view)
        XCTAssertFalse(shown.isHeld, message, file: file, line: line)
        XCTAssertFalse(shown.isPicked, message, file: file, line: line)
        assertStretch(shown.stretchTarget ?? rest, rest, message, file: file, line: line)
        XCTAssertEqual(chosen(view), selected, message, file: file, line: line)
        if animated {
            assertSpring(shown, spring, message, file: file, line: line)
        } else {
            XCTAssertNil(shown.spring, message, file: file, line: line)
            assertStretch(shown.stretch, rest, message, file: file, line: line)
        }
    }

    private func assertSettled(_ view: LoomView, at position: CGFloat, width: CGFloat = 333, count: Int = 4, _ message: String = "", file: StaticString = #filePath, line: UInt = #line) {
        show(view, at: clock + 3)
        let shown = tabs(view)
        XCTAssertNil(shown.spring, message, file: file, line: line)
        assertStretch(shown.stretch, rest, message, file: file, line: line)
        XCTAssertEqual(shown.marker, layout(width: width, count: count).selectionFrame(at: position, lifted: false, nativeLens: false), message, file: file, line: line)
    }

    func testFallbackTwoAxisTrackingAndLensCompensationWithStableSlots() throws {
        try checkTwoAxisTracking(nativeLens: false)
    }

    func testNativeTwoAxisTrackingAndLensCompensationWithStableSlots() throws {
        guard LoomLensRuntime.shared != nil else {
            if ProcessInfo.processInfo.environment["LOOM_REQUIRE_NATIVE_LENS"] == "1" { XCTFail("Native lens runtime required") }
            throw XCTSkip("Native lens runtime unavailable")
        }
        try checkTwoAxisTracking(nativeLens: true)
    }

    private func checkTwoAxisTracking(nativeLens: Bool) throws {
        LoomTabGroup.lensEnabled = { nativeLens }
        for width: CGFloat in [280, 333, 500] {
            for count in [3, 4] {
                let view = try makeView(width: width, count: count)
                let shown = tabs(view, Array(0 ..< count))
                let layout = layout(width: width, count: count)
                XCTAssertEqual(shown.lens(at: clock) != nil, nativeLens)
                let slots = shown.ids.map { shown.item($0)?.x }
                XCTAssertEqual(slots, layout.itemFrames.map { Optional($0.minX) })
                let start = center(1, width: width, count: count)
                send(view, .leftMouseDown, start, at: 1)
                XCTAssertGreaterThan(shown.stretchTarget?.first ?? 0, 1)
                assertSpring(shown, nativeLens ? .barLiftOn : .liftOn)
                var dragging = false
                var time: TimeInterval = 10
                for delta in [CGPoint(x: 0, y: -80), CGPoint(x: 2, y: 70), CGPoint(x: 140, y: -60), CGPoint(x: -1000, y: -1000), CGPoint(x: 1000, y: 1000), .zero] {
                    let point = CGPoint(x: start.x + delta.x, y: start.y + delta.y)
                    send(view, .leftMouseDragged, point, at: time)
                    let expected: [Double]
                    if nativeLens {
                        let pull = LoomGlassTouchPlan.barStretch(size: CGSize(width: width, height: 48), start: start, point: point)
                        expected = [pull.scaleX, pull.scaleY, pull.tx, pull.ty].map { Double($0) }
                        assertStretch(shown.stretchTarget, expected)
                        assertSpring(shown, .barLiftOn)
                        time += 3
                        show(view, at: time)
                    } else {
                        expected = values(LoomGlassTouch.transform(size: CGSize(width: width, height: 48), tracking: true, stretch: delta))
                    }
                    assertStretch(shown.stretch, expected)
                    XCTAssertEqual(shown.ids.map { shown.item($0)?.x }, slots)
                    XCTAssertEqual(chosen(view), 1)
                    XCTAssertTrue(shown.isHeld)
                    XCTAssertFalse(shown.isPicked)
                    XCTAssertNil(shown.spring)
                    dragging = dragging || abs(delta.x) >= LoomTabGroupGesture.dragDistance
                    if nativeLens {
                        XCTAssertNotNil(shown.lens(at: time))
                    } else {
                        XCTAssertLessThan(abs(expected[2]), 24)
                        XCTAssertLessThan(abs(expected[3]), 24)
                        let base = layout.selectionFrame(at: dragging ? layout.position(at: point.x) : 1, lifted: true, nativeLens: false)
                        let frame = try XCTUnwrap(shown.marker)
                        XCTAssertEqual((frame.midX - base.midX) * expected[0], expected[2] / 3, accuracy: 0.000001)
                        XCTAssertEqual((frame.midY - base.midY) * expected[1], expected[3] / 3, accuracy: 0.000001)
                    }
                    view.updateNow()
                    show(view)
                    assertStretch(shown.stretch, expected)
                    XCTAssertFalse(log(view).contains("s"))
                }
                let target = center(count - 1, width: width, count: count)
                send(view, .leftMouseUp, target, at: time)
                assertResting(view, selected: count - 1, animated: true, spring: nativeLens ? .barLiftOff : .liftOff)
                let reported = log(view)
                XCTAssertTrue(reported.contains("s\(count - 1)d;"))
                XCTAssertFalse(reported.contains("m"))
                send(view, .leftMouseUp, target, at: time)
                XCTAssertEqual(log(view), reported)
                if !nativeLens { assertSettled(view, at: CGFloat(count - 1), width: width, count: count) }
            }
        }
    }

    func testSubthresholdAndClampedMovementUpdateTheForegroundOnBothAxes() throws {
        let view = try makeView(selected: 0)
        let shown = tabs(view)
        let start = center(0)
        send(view, .leftMouseDown, start, at: 1)
        for delta in [CGPoint(x: 0, y: -100), CGPoint(x: 2, y: 100), CGPoint(x: -1000, y: 100), CGPoint(x: -1100, y: -200)] {
            send(view, .leftMouseDragged, CGPoint(x: start.x + delta.x, y: start.y + delta.y), at: 5)
            let base = layout().selectionFrame(at: 0, lifted: true, nativeLens: false)
            let pull = try XCTUnwrap(shown.stretch)
            let frame = try XCTUnwrap(shown.marker)
            XCTAssertEqual((frame.midX - base.midX) * pull[0], pull[2] / 3, accuracy: 0.000001)
            XCTAssertEqual((frame.midY - base.midY) * pull[1], pull[3] / 3, accuracy: 0.000001)
            XCTAssertNotEqual(pull[3], 0)
        }
        send(view, .leftMouseUp, CGPoint(x: -1100, y: -200), at: 5)
        assertResting(view, selected: 0, animated: true)
        XCTAssertEqual(log(view), "p0;r0;p-1;")
        assertSettled(view, at: 0)
    }

    func testOptInDoesNotAffectOtherGroupsOrReorderingEnabledSelection() throws {
        for elastic in [nil, false, true] as [Bool?] {
            for reorder in [false, true] where elastic != true || reorder {
                let view = try makeView(elastic: elastic, reorder: reorder)
                let shown = tabs(view)
                send(view, .leftMouseDown, center(0), at: 1)
                send(view, .leftMouseDragged, center(3), at: 1.1)
                assertStretch(shown.stretch, rest)
                assertStretch(shown.stretchTarget ?? rest, rest)
                XCTAssertNil(shown.spring)
                XCTAssertTrue(shown.isHeld)
                XCTAssertFalse(shown.isPicked)
                send(view, .leftMouseUp, center(3), at: 1.1)
                assertResting(view, selected: 3)
                assertSettled(view, at: 3)
            }
        }
    }

    func testAnimatedAndImmediateCancellationAndNewPressCleanup() throws {
        for animated in [false, true] {
            let view = try makeView(selected: 2)
            let shown = tabs(view)
            send(view, .leftMouseDown, center(0), at: 1)
            send(view, .leftMouseDragged, CGPoint(x: 200, y: -100), at: 10)
            XCTAssertNotEqual(shown.stretch, rest)
            if animated { view.cancelPressForReorder() } else { cancelAtOnce(view) }
            show(view)
            assertResting(view, selected: 2, animated: animated)
            cancelAtOnce(view)
            assertResting(view, selected: 2)
            assertSettled(view, at: 2)
            send(view, .leftMouseUp, CGPoint(x: 200, y: -100), at: clock)
            XCTAssertFalse(log(view).contains("s"))
            send(view, .leftMouseDown, center(0), at: 20)
            send(view, .leftMouseDragged, CGPoint(x: 200, y: -100), at: 30)
            XCTAssertTrue(shown.isHeld)
            XCTAssertNotEqual(shown.stretch, rest)
            let before = log(view)
            send(view, .leftMouseDown, center(3), at: 40)
            XCTAssertTrue(shown.isHeld)
            assertStretch(shown.stretchTarget, values(LoomGlassTouch.transform(size: CGSize(width: 333, height: 48), tracking: true, stretch: .zero)))
            XCTAssertEqual(log(view), before + "p-1;p3;")
            cancelAtOnce(view)
            XCTAssertFalse(shown.isHeld)
            XCTAssertNil(shown.spring)
            assertStretch(shown.stretch, rest)
            XCTAssertEqual(chosen(view), 2)
        }
    }

    func testStructuralChangesAndProgrammaticSelectionCancelTracking() throws {
        for change in ["resize", "remove", "replace", "reorder", "hidden", "policy", "selected", "motion", "transparency", "viewHidden", "viewDetached"] {
            let view = try makeView(selected: 2)
            let shown = tabs(view)
            send(view, .leftMouseDown, center(0), at: 1)
            send(view, .leftMouseDragged, CGPoint(x: 200, y: -100), at: 10)
            XCTAssertTrue(shown.isHeld, change)
            XCTAssertNotEqual(shown.stretch, rest, change)
            switch change {
            case "resize": view.runtime.set("width", .int(400))
            case "remove": view.runtime.set("tabs", .list([.int(0), .int(1), .int(2)]))
            case "replace": view.runtime.set("tabs", .list([.int(4), .int(1), .int(2), .int(3)]))
            case "reorder": view.runtime.set("tabs", .list([.int(3), .int(2), .int(1), .int(0)]))
            case "hidden": view.runtime.set("group", .record(["selected": .int(2), "hidden": .bool(true)]))
            case "policy": view.runtime.set("group", .record(["selected": .int(2), "reorder": .bool(true)]))
            case "selected": view.runtime.set("group", .record(["selected": .int(3)]))
            case "motion":
                LoomTabGroup.reduceMotion = { true }
                NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
            case "transparency":
                NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
            case "viewHidden": view.viewDidHide()
            case "viewDetached": view.viewDidMoveToWindow()
            default: XCTFail(change)
            }
            view.updateNow()
            show(view)
            XCTAssertFalse(shown.isHeld, change)
            assertStretch(shown.stretchTarget ?? rest, rest, change)
            if change.hasPrefix("view") || change == "transparency" {
                assertSpring(shown, .liftOff, change)
                show(view, at: clock + 3)
            }
            assertStretch(shown.stretch ?? rest, rest, change)
            XCTAssertNil(shown.spring, change)
            XCTAssertEqual(chosen(view), change == "selected" ? 3 : 2, change)
            let reported = log(view)
            send(view, .leftMouseUp, center(0), at: clock)
            XCTAssertEqual(log(view), reported, change)
            XCTAssertFalse(reported.contains("s"), change)
            LoomTabGroup.reduceMotion = { false }
        }
    }

    func testAPressSurvivesARenderWhileTheStateNamesAMissingTab() throws {
        let view = try makeView(selected: 9)
        let shown = tabs(view)
        XCTAssertEqual(shown.marker, layout().selectionFrame(at: 3, lifted: false, nativeLens: false))
        send(view, .leftMouseDown, center(1), at: 1)
        view.runtime.set("group", .record(["selected": .int(9), "badge": .int(1)]))
        view.updateNow()
        show(view)
        XCTAssertTrue(shown.isHeld)
        send(view, .leftMouseUp, center(1), at: 1)
        XCTAssertEqual(log(view), "p1;s1;p-1;")
    }

    func testStructuralChangesAfterReleaseRemoveTheRemainingSpring() throws {
        for change in ["resize", "replace", "hidden", "motion", "document"] {
            let view = try makeView()
            let shown = tabs(view)
            send(view, .leftMouseDown, center(0), at: 1)
            send(view, .leftMouseDragged, CGPoint(x: 200, y: -100), at: 10)
            send(view, .leftMouseUp, center(3), at: 10)
            assertResting(view, selected: 3, animated: true)
            switch change {
            case "resize": view.runtime.set("width", .int(400))
            case "replace": view.runtime.set("tabs", .list([.int(4), .int(1), .int(2), .int(3)]))
            case "hidden": view.runtime.set("group", .record(["selected": .int(3), "hidden": .bool(true)]))
            case "motion":
                LoomTabGroup.reduceMotion = { true }
                NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
            case "document": view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try document(elastic: false))
            default: XCTFail(change)
            }
            view.updateNow()
            show(view)
            XCTAssertNil(shown.spring, change)
            assertStretch(shown.stretchTarget ?? rest, rest, change)
            assertStretch(shown.stretch ?? rest, rest, change)
            XCTAssertFalse(shown.isHeld, change)
            LoomTabGroup.reduceMotion = { false }
        }
    }

    func testCancellationNeverChangesALayerReusedByAnotherElement() throws {
        let view = try makeView(selected: 2)
        let shown = tabs(view)
        send(view, .leftMouseDown, center(0), at: 1)
        send(view, .leftMouseDragged, CGPoint(x: 200, y: -100), at: 10)
        let lifted = shown.layers.filter { !CATransform3DIsIdentity($0.transform) }
        let oldLayer = try XCTUnwrap(lifted.last?.sublayers?.first)
        let held = shown.frame(oldLayer)
        send(view, .leftMouseUp, CGPoint(x: 200, y: -100), at: 10.01); view.runtime.set("tabs", .list([.int(4), .int(5), .int(6), .int(7)]))
        view.updateNow()
        show(view)
        XCTAssertFalse(shown.isHeld)
        XCTAssertTrue(shown.layers.contains { $0 === oldLayer })
        XCTAssertGreaterThan(abs(shown.frame(oldLayer).minX - held.minX), 40)
        XCTAssertFalse(lifted.contains { $0 === oldLayer.superlayer })
        let unrelated = CATransform3DMakeScale(0.7, 0.8, 1)
        oldLayer.transform = unrelated
        defer { oldLayer.transform = CATransform3DIdentity }
        let position = oldLayer.position, bounds = oldLayer.bounds, opacity = oldLayer.opacity, color = oldLayer.backgroundColor, parent = oldLayer.superlayer
        view.cancelPressForReorder()
        show(view)
        cancelAtOnce(view)
        assertStretch(values(oldLayer.transform), values(unrelated))
        XCTAssertFalse(oldLayer.isHidden)
        XCTAssertEqual(oldLayer.position, position)
        XCTAssertEqual(oldLayer.bounds, bounds)
        XCTAssertEqual(oldLayer.opacity, opacity)
        XCTAssertEqual(oldLayer.backgroundColor, color)
        XCTAssertTrue(oldLayer.superlayer === parent)
    }

    func testReduceMotionPreventsStretchAndReleaseSpringAfterEffectReuse() throws {
        let view = try makeView()
        let shown = tabs(view)
        send(view, .leftMouseDown, center(0), at: 1)
        cancelAtOnce(view)
        send(view, .leftMouseUp, center(0), at: 1)
        LoomTabGroup.reduceMotion = { true }
        view.updateNow()
        show(view)
        send(view, .leftMouseDown, center(0), at: 2)
        send(view, .leftMouseDragged, CGPoint(x: 1000, y: -1000), at: 20)
        assertStretch(shown.stretch, rest)
        XCTAssertNil(shown.spring)
        show(view, at: 23)
        let frame = try XCTUnwrap(shown.marker)
        XCTAssertEqual(frame.height, 40)
        XCTAssertEqual(frame.midY, 24)
        send(view, .leftMouseUp, center(3), at: 23)
        assertResting(view, selected: 3)
        assertSettled(view, at: 3)
    }

    func testDocumentReplacementDetachesTheOldGestureAndLayers() throws {
        let view = try makeView()
        let shown = tabs(view)
        send(view, .leftMouseDown, center(0), at: 1)
        send(view, .leftMouseDragged, CGPoint(x: 200, y: -100), at: 10)
        XCTAssertTrue(shown.isHeld)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try document(elastic: false, selected: 3))
        view.updateNow()
        view.rustPage?.clock = { [unowned self] in self.clock }
        show(view)
        XCTAssertFalse(shown.isHeld)
        XCTAssertNil(shown.spring)
        assertStretch(shown.stretch ?? rest, rest)
        let reported = log(view)
        send(view, .leftMouseUp, center(0), at: 10)
        XCTAssertEqual(log(view), reported)
        assertResting(view, selected: 1)
        assertSettled(view, at: 1)
    }

    func testPluginMouseDispatchUsesUntransformedLayoutCoordinates() throws {
        let view = try makeView()
        let shown = tabs(view)
        let start = center(0)
        send(view, .leftMouseDown, start, at: 1)
        XCTAssertEqual(log(view), "p0;")
        send(view, .leftMouseDragged, CGPoint(x: start.x + 2, y: start.y - 100), at: 10)
        assertStretch(shown.stretch, values(LoomGlassTouch.transform(size: CGSize(width: 333, height: 48), tracking: true, stretch: CGPoint(x: 2, y: -100))))
        send(view, .leftMouseUp, CGPoint(x: start.x + 2, y: start.y - 100), at: 10)
        assertResting(view, selected: 0, animated: true)
        let reported = log(view)
        XCTAssertTrue(reported.hasSuffix("s0;p-1;"))
        send(view, .leftMouseUp, CGPoint(x: start.x + 2, y: start.y - 100), at: 10)
        XCTAssertEqual(log(view), reported)
    }
}
