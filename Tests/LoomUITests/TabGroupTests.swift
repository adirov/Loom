import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TabGroupTests: LoomUITestCase {
    private var clock: TimeInterval = 100

    override func setUp() {
        LoomTabGroup.install()
        LoomTabGroup.reduceMotion = { false }
        LoomTabGroup.lensEnabled = { false }
        clock = 100
    }

    override func tearDown() {
        LoomTabGroup.reduceMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        LoomTabGroup.lensEnabled = { !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency }
        super.tearDown()
    }

    func makeView(reorder: Bool = true, hidden: Bool = false, locked: Bool = false, meta: Bool = true) throws -> LoomView {
        let view = shown(try loomView("""
        \(meta ? "meta tabGroup = \"tabs\"" : "")
        meta tabGroupState = "group"
        state locked = \(locked)
        state waiting = false
        state group = ["selected": 0, "reorder": \(reorder), "hidden": \(hidden)]
        state tabs = ["a", "b", "c", "d"]
        state log = ""
        on tabPreview(index, animated) { log = log + "p" + str(index) + ";" }
        on tabSelect(index, dragged) {
            log = log + "s" + str(index) + (dragged ? "d" : "") + ";"
            group = ["selected": index, "reorder": group.reorder, "hidden": group.hidden]
        }
        on tabRepeat(index) { log = log + "r" + str(index) + ";" }
        on tabReorder(from, to) { log = log + "m" + str(from) + str(to) + ";" }
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(count(tabs)) key tabs[i] {
                        Rect().background("#ff0000").frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).id("tabs.item." + tabs[i])
                            .accessibility(tabs[i], role: "radioButton", value: i == group.selected)
                    }
                }.id("tabs.items").frame(width: 400, height: 48)
            }.id("tabs").frame(width: 400, height: 48).margin(leading: 0, top: 100)
                .accessibility("Tabs", role: "tabGroup").disabled(locked).busy(waiting)
        }
        """, width: 400, height: 200, encoded: true))
        XCTAssertEqual(view.rustPage?.isLive, true)
        view.rustPage?.clock = { [unowned self] in self.clock }
        show(view)
        return view
    }

    private func show(_ view: LoomView, after time: TimeInterval = 0) {
        clock += time
        view.rustPage?.sync(.motion)
        view.rustPage?.flushPendingSync()
    }

    private func tabs(_ view: LoomView) -> MountedTabs { MountedTabs(view: view, ids: ["a", "b", "c", "d"].map { "tabs.item." + $0 }) }

    private func selected(_ view: LoomView) -> Int? {
        show(view, after: 2)
        return tabs(view).selected
    }

    private func item(_ index: Int) -> CGPoint { CGPoint(x: 4 + CGFloat(index) * 98 + 49, y: 124) }

    private func click(_ view: LoomView, _ index: Int) {
        view.mouseDown(with: event(view, .leftMouseDown, item(index), at: 0))
        view.mouseUp(with: event(view, .leftMouseUp, item(index), at: 0))
    }

    private func drag(_ view: LoomView, from a: CGPoint, to b: CGPoint, hold: TimeInterval) {
        view.mouseDown(with: event(view, .leftMouseDown, a, at: 0))
        clock += hold
        let steps = 6
        for s in 1 ... steps {
            let p = CGPoint(x: a.x + (b.x - a.x) * CGFloat(s) / CGFloat(steps), y: a.y + (b.y - a.y) * CGFloat(s) / CGFloat(steps))
            view.mouseDragged(with: event(view, .leftMouseDragged, p, at: 0))
            clock += 0.016
        }
        view.mouseUp(with: event(view, .leftMouseUp, b, at: 0))
    }

    private func log(_ view: LoomView) -> String { view.runtime.value(of: "log")?.asString ?? "" }

    func testThePluginAttachesOnlyToDocumentsThatNameAGroup() throws {
        let named = try makeView(), plain = try makeView(meta: false)
        XCTAssertEqual(tabs(named).marker, CGRect(x: 4, y: 4, width: 98, height: 40))
        XCTAssertNil(tabs(plain).marker)
        click(named, 2)
        click(plain, 2)
        XCTAssertEqual(log(named), "p2;s2;p-1;")
        XCTAssertEqual(log(plain), "")
    }

    func testTheGroupFindsItsItemsInOrder() throws {
        let shown = tabs(try makeView())
        XCTAssertEqual(shown.ids.map { shown.item($0)?.x }, [4, 102, 200, 298])
        XCTAssertNil(shown.item("tabs.items"))
    }

    func testTheLayoutMatchesTheLegacyFloatingTabBarSlots() {
        let layout = LoomTabGroupLayout(size: CGSize(width: 340, height: 48), count: 3, scale: 2)
        XCTAssertEqual(layout.itemFrames.map(\.minX), [4, 114.5, 225])
        XCTAssertEqual(layout.itemFrames.map(\.width), [110.5, 110.5, 111])
        XCTAssertEqual(layout.itemFrames.first?.minY, 4)
        XCTAssertEqual(layout.itemFrames.first?.height, 40)
        XCTAssertEqual(layout.selectionFrame(at: 0.5, lifted: true, nativeLens: false).height, 56)
        XCTAssertEqual(layout.selectionFrame(at: 0, lifted: true, nativeLens: true).width, 130.5)
    }

    func testRightToLeftSlotsStartAtTheTrailingEdgeAndFollowThePointer() throws {
        let layout = LoomTabGroupLayout(size: CGSize(width: 340, height: 48), count: 3, scale: 2, rightToLeft: true)
        XCTAssertEqual(layout.itemFrames.map(\.minX), [225.5, 115, 4])
        XCTAssertEqual(layout.position(at: layout.itemFrames[2].midX), 2)
        XCTAssertEqual(layout.position(at: layout.itemFrames[0].midX), 0)

        let view = try makeView(reorder: false)
        view.userInterfaceLayoutDirection = .rightToLeft
        view.applyLayoutDirection()
        view.updateNow()
        let mirrored = CGPoint(x: 400 - item(3).x, y: item(3).y)
        view.mouseDown(with: event(view, .leftMouseDown, mirrored, at: 0))
        view.mouseUp(with: event(view, .leftMouseUp, mirrored, at: 0))
        XCTAssertEqual(selected(view), 3)
        XCTAssertEqual(tabs(view).marker?.minX ?? 0, 4, accuracy: 0.5)
    }

    func testAClickOnAnotherTabSelectsItAfterPreviewingItOnPress() throws {
        let view = try makeView()
        click(view, 2)
        XCTAssertEqual(log(view), "p2;s2;p-1;")
        XCTAssertEqual(selected(view), 2)
    }

    func testAClickOnTheSelectedTabIsARepeatClick() throws {
        let view = try makeView()
        click(view, 0)
        XCTAssertEqual(log(view), "p0;r0;p-1;")
    }

    func testPressDragReleaseSelectsTheTabUnderThePointerAndMarksItDragged() throws {
        let view = try makeView(reorder: false)
        drag(view, from: item(0), to: item(2), hold: 0.5)
        XCTAssertTrue(log(view).hasPrefix("p0;p1;"))
        XCTAssertTrue(log(view).contains("s2d;"))
        XCTAssertEqual(selected(view), 2)
    }

    func testAMoveUnderThreePointsStaysAClick() throws {
        let view = try makeView()
        drag(view, from: item(1), to: CGPoint(x: item(1).x + 2, y: item(1).y), hold: 0)
        XCTAssertEqual(log(view), "p1;s1;p-1;")
    }

    func testAQuickDragSelectsEvenWhenReorderingIsAllowed() throws {
        let view = try makeView()
        drag(view, from: item(0), to: item(3), hold: 0.1)
        XCTAssertTrue(log(view).contains("s3d;"))
        XCTAssertFalse(log(view).contains("m"))
    }

    func testHoldingForAQuarterSecondThenDraggingReorders() throws {
        let view = try makeView()
        drag(view, from: item(0), to: item(2), hold: 0.3)
        XCTAssertEqual(log(view), "p0;p-1;m02;")
        XCTAssertFalse(tabs(view).isHeld)
    }

    func testAReorderReleasedFarOutsideTheCapsuleIsCancelled() throws {
        let view = try makeView()
        drag(view, from: item(0), to: CGPoint(x: item(2).x, y: 20), hold: 0.3)
        XCTAssertEqual(log(view), "p0;p-1;")
        XCTAssertFalse(tabs(view).isHeld)
    }

    func testReorderIsOffWhenTheStateDisallowsIt() throws {
        let view = try makeView(reorder: false)
        drag(view, from: item(0), to: item(2), hold: 0.3)
        XCTAssertFalse(log(view).contains("m"))
        XCTAssertTrue(log(view).contains("s2d;"))
    }

    func testCancellingASelectionDragRestoresTheSelectedTab() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, item(0), at: 0))
        view.mouseDragged(with: event(view, .leftMouseDragged, item(2), at: 0))
        view.cancelPressForReorder()
        view.mouseUp(with: event(view, .leftMouseUp, item(2), at: 0))
        XCTAssertFalse(log(view).contains("s"))
        XCTAssertTrue(log(view).hasSuffix("p-1;"))
        XCTAssertEqual(selected(view), 0)
    }

    func testAHiddenGroupIgnoresPresses() throws {
        let view = try makeView(hidden: true)
        click(view, 2)
        XCTAssertEqual(log(view), "")
    }

    func testADisabledGroupIgnoresPressesAndCancelsAnActiveDrag() throws {
        let view = try makeView(locked: true)
        click(view, 2)
        XCTAssertEqual(log(view), "")
        view.mouseDown(with: event(view, .leftMouseDown, item(1), at: 0))
        XCTAssertFalse(tabs(view).isHeld)
        view.mouseUp(with: event(view, .leftMouseUp, item(1), at: 0))
        XCTAssertEqual(log(view), "")

        let enabled = try makeView()
        enabled.mouseDown(with: event(enabled, .leftMouseDown, item(0), at: 0))
        enabled.mouseDragged(with: event(enabled, .leftMouseDragged, item(2), at: 0))
        enabled.runtime.set("locked", .bool(true))
        enabled.updateNow()
        XCTAssertFalse(tabs(enabled).isHeld)
        enabled.mouseUp(with: event(enabled, .leftMouseUp, item(2), at: 0))
        XCTAssertFalse(log(enabled).contains("s"))
        XCTAssertFalse(log(enabled).contains("m"))
    }

    func testAGroupInsideABusyViewIgnoresPressesAndCancelsAnActiveDrag() throws {
        let view = try makeView()
        view.runtime.set("waiting", .bool(true))
        view.updateNow()
        click(view, 2)
        XCTAssertEqual(log(view), "")
        view.mouseDown(with: event(view, .leftMouseDown, item(1), at: 0))
        XCTAssertFalse(tabs(view).isHeld)
        view.mouseUp(with: event(view, .leftMouseUp, item(1), at: 0))
        XCTAssertEqual(log(view), "")

        let dragged = try makeView()
        dragged.mouseDown(with: event(dragged, .leftMouseDown, item(0), at: 0))
        dragged.mouseDragged(with: event(dragged, .leftMouseDragged, item(2), at: 0))
        dragged.runtime.set("waiting", .bool(true))
        dragged.updateNow()
        XCTAssertFalse(tabs(dragged).isHeld)
        dragged.mouseUp(with: event(dragged, .leftMouseUp, item(2), at: 0))
        XCTAssertFalse(log(dragged).contains("s"))
        XCTAssertFalse(log(dragged).contains("m"))
    }

    func testPressesOutsideTheCapsuleCornersFallThrough() throws {
        let view = try makeView()
        let corner = CGPoint(x: 1, y: 101)
        view.mouseDown(with: event(view, .leftMouseDown, corner, at: 0))
        XCTAssertFalse(tabs(view).isHeld)
        view.mouseUp(with: event(view, .leftMouseUp, corner, at: 0))
        XCTAssertEqual(log(view), "")
        view.mouseDown(with: event(view, .leftMouseDown, item(1), at: 0))
        XCTAssertTrue(tabs(view).isHeld)
        view.mouseUp(with: event(view, .leftMouseUp, item(1), at: 0))
        XCTAssertEqual(log(view), "p1;s1;p-1;")
    }

    func testThePreviewedTabGrowsWithoutTheLensAndNotUnderReduceMotion() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, item(1), at: 0))
        XCTAssertEqual(tabs(view).item("tabs.item.b")?.scale, 1)
        show(view, after: 0.1)
        XCTAssertGreaterThan(tabs(view).item("tabs.item.b")?.scale ?? 0, 1.05)
        show(view, after: 1)
        XCTAssertEqual(tabs(view).item("tabs.item.b")?.scale ?? 0, 1.15, accuracy: 0.001)
        XCTAssertEqual(tabs(view).item("tabs.item.c")?.scale, 1)
        view.mouseUp(with: event(view, .leftMouseUp, item(1), at: 0))
        show(view, after: 2)
        XCTAssertEqual(tabs(view).item("tabs.item.b")?.scale, 1)
        LoomTabGroup.reduceMotion = { true }
        show(view)
        view.mouseDown(with: event(view, .leftMouseDown, item(2), at: 0))
        show(view, after: 0.1)
        XCTAssertEqual(tabs(view).item("tabs.item.c")?.scale, 1)
        show(view, after: 1)
        XCTAssertEqual(tabs(view).item("tabs.item.c")?.scale, 1)
        view.mouseUp(with: event(view, .leftMouseUp, item(2), at: 0))
    }

    func testTheSelectionFollowsTheStateSetByTheScreen() throws {
        let view = try makeView()
        view.runtime.set("group", .record(["selected": .int(3), "reorder": .bool(true), "hidden": .bool(false)]))
        view.updateNow()
        XCTAssertEqual(selected(view), 3)
        XCTAssertEqual(tabs(view).marker?.minX ?? 0, 298, accuracy: 0.5)
    }

    func testTheTabGroupRoleIsExposedToVoiceOverWithItsTabsInside() throws {
        let view = try makeView()
        let group = try XCTUnwrap(view.accessibilityChildren()?.compactMap { $0 as? NSAccessibilityElement }.first { $0.accessibilityRole() == .tabGroup })
        let tabs = group.accessibilityChildren()?.compactMap { $0 as? NSAccessibilityElement } ?? []
        XCTAssertEqual(tabs.map { $0.accessibilityRole() }, Array(repeating: .radioButton, count: 4))
        XCTAssertEqual(tabs.map { $0.accessibilityLabel() }, ["a", "b", "c", "d"])
        XCTAssertEqual(tabs.first?.accessibilityValue() as? NSNumber, 1)
    }

    func testThePressAnimationSurvivesTheRenderItsPreviewCauses() throws {
        let view = try makeView()
        let rest = try XCTUnwrap(tabs(view).marker)
        view.mouseDown(with: event(view, .leftMouseDown, item(2), at: 0))
        show(view, after: 0.05)
        let pressed = try XCTUnwrap(tabs(view).marker)
        XCTAssertGreaterThan(pressed.midX, rest.midX)
        XCTAssertLessThan(pressed.midX, item(2).x)
        view.updateNow()
        show(view, after: 0.05)
        let rendered = try XCTUnwrap(tabs(view).marker)
        XCTAssertGreaterThan(rendered.midX, pressed.midX)
        XCTAssertLessThan(rendered.midX, item(2).x)
        view.mouseUp(with: event(view, .leftMouseUp, item(2), at: 0))
        show(view, after: 0.05)
        let released = try XCTUnwrap(tabs(view).marker)
        XCTAssertGreaterThan(released.midX, rendered.midX)
        XCTAssertLessThan(released.midX, item(2).x)
        XCTAssertEqual(selected(view), 2)
        XCTAssertEqual(tabs(view).marker, CGRect(x: 200, y: 4, width: 98, height: 40))
    }

    private func assertCancelled(_ view: LoomView, by cause: String, _ cancel: () throws -> Void) throws {
        view.mouseDown(with: event(view, .leftMouseDown, item(0), at: 0))
        view.mouseDragged(with: event(view, .leftMouseDragged, item(2), at: 0))
        XCTAssertTrue(tabs(view).isHeld, cause)
        try cancel()
        XCTAssertFalse(tabs(view).isHeld, cause)
        view.mouseUp(with: event(view, .leftMouseUp, item(2), at: 0))
        XCTAssertFalse(log(view).contains("s"), cause)
        XCTAssertTrue(log(view).hasSuffix("p-1;"), cause)
        XCTAssertEqual(selected(view), 0, cause)
    }

    func testEscapeCancelsAHeldTab() throws {
        let view = try makeView()
        let window = try XCTUnwrap(view.window)
        try assertCancelled(view, by: "escape") {
            NSApp.sendEvent(try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                                           characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}", isARepeat: false, keyCode: 53)))
        }
    }

    func testResigningKeyOrActiveCancelsAHeldTab() throws {
        for name in [NSWindow.didResignKeyNotification, NSApplication.didResignActiveNotification] {
            let view = try makeView()
            try assertCancelled(view, by: name.rawValue) {
                NotificationCenter.default.post(name: name, object: name == NSWindow.didResignKeyNotification ? view.window : nil)
            }
        }
    }
}

struct MountedTabs {
    let view: LoomView
    let ids: [String]

    private func ask(_ command: [Value]) -> LoomRustReader? {
        view.rustPage?.flushPendingSync()
        return view.rustPage?.observe(command)
    }

    var isHeld: Bool {
        var reply = ask([.string("tabState")])
        return (reply?.byte() ?? 0) & 1 != 0
    }

    var marker: CGRect? {
        var reply = ask([.string("tabMarker")])
        guard reply?.byte() != nil else { return nil }
        return reply?.rect()
    }

    func item(_ id: String) -> (x: CGFloat, scale: CGFloat)? {
        var reply = ask([.string("tabItem"), .string(id)])
        guard let x = reply?.double(), let scale = reply?.double() else { return nil }
        return (CGFloat(x), CGFloat(scale))
    }

    private func floats(_ command: [Value], skipping bytes: Int = 0) -> [Double]? {
        var reply = ask(command)
        for _ in 0 ..< bytes where reply?.byte() == nil { return nil }
        var found: [Double] = []
        while let next = reply?.double() { found.append(next) }
        return found.isEmpty ? nil : found
    }

    var stretch: [Double]? { floats([.string("tabStretch")]) }
    var stretchTarget: [Double]? { floats([.string("tabInteraction")], skipping: 1) }
    var spring: [Double]? { floats([.string("tabSpring")]).map { Array($0.prefix(3)) } }
    var isPicked: Bool {
        var reply = ask([.string("tabInteraction")])
        return (reply?.byte() ?? 0) & 4 != 0
    }

    func lens(at time: TimeInterval) -> CGRect? {
        guard let pose = floats([.string("tabLens"), .double(time)]), pose.count >= 4 else { return nil }
        return CGRect(x: pose[0], y: pose[1], width: pose[2], height: pose[3])
    }

    var layers: [CALayer] {
        view.rustPage?.flushPendingSync()
        func walk(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(walk) }
        return view.layer.map(walk) ?? []
    }

    func frame(_ layer: CALayer) -> CGRect { view.layer.map { $0.convert(layer.bounds, from: layer) } ?? .null }

    var selected: Int? {
        guard let marker else { return nil }
        let gaps = ids.map { item($0).map { abs($0.x - marker.minX) } ?? .infinity }
        return gaps.min().flatMap { $0 < 1 ? gaps.firstIndex(of: $0) : nil }
    }
}
