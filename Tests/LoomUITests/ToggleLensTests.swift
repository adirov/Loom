import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ToggleLensTests: LoomUITestCase {
    private var savedLens: (() -> Bool)?

    override func setUp() {
        super.setUp()
        savedLens = LoomControlLens.enabled
    }

    override func tearDown() {
        if let savedLens { LoomControlLens.enabled = savedLens }
        super.tearDown()
    }

    private func makeView(_ body: String = "Toggle(value: on).onTap { on = !on }") throws -> (LoomView, Element, MountedSwitch) {
        try hostedView("state on = false\nVStack { \(body) }")
    }

    private func mouse(_ type: NSEvent.EventType, at e: Element, dx: CGFloat = 0, in view: LoomView) -> NSEvent {
        let r = view.rect(of: e)
        let p = view.convert(NSPoint(x: r.midX + dx, y: r.midY), to: nil)
        return NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: 0, windowNumber: view.window!.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
    }

    private func show(_ view: LoomView, at time: Double) {
        view.rustPage?.clock = { time }
        view.rustPage?.sync(.motion)
        view.rustPage?.flushPendingSync()
    }

    private func assertOver(_ lens: CGRect?, _ knob: CGRect?, _ note: String = "", line: UInt = #line) {
        guard let lens, let knob else { return XCTFail("no lens or no knob \(note)", line: line) }
        XCTAssertEqual(lens.minX, knob.minX, accuracy: 1e-6, note, line: line)
        XCTAssertEqual(lens.minY, knob.minY, accuracy: 1e-6, note, line: line)
        XCTAssertEqual(lens.width, knob.width, accuracy: 1e-6, note, line: line)
        XCTAssertEqual(lens.height, knob.height, accuracy: 1e-6, note, line: line)
    }

    func testPressShowsTheGlassLensOverTheLiftedThumbAndReleaseDropsIt() throws {
        for lens in [true, false] {
            LoomControlLens.enabled = { lens }
            let glassy = lens && LoomLensLayers.available
            let (view, toggle, shown) = try makeView()
            let start = Date().timeIntervalSince1970
            show(view, at: start)
            let rest = try XCTUnwrap(shown.knobFrame)
            XCTAssertEqual(rest.size, shown.pose(lifted: false).size)
            XCTAssertNil(shown.lens)
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            let lifted = try XCTUnwrap(shown.knobFrame)
            XCTAssertEqual(lifted.size, shown.pose(lifted: true).size)
            XCTAssertEqual(lifted.midY, rest.midY)
            XCTAssertEqual(shown.knob?.cornerRadius, lifted.height / 2)
            XCTAssertEqual(shown.knob?.opacity, 1)
            XCTAssertEqual(shown.lens != nil, glassy)
            show(view, at: start + 0.1)
            XCTAssertEqual(Double(try XCTUnwrap(shown.knob).opacity), glassy ? 0.5 : 1, accuracy: 0.01)
            show(view, at: start + 0.2)
            XCTAssertEqual(shown.knob?.opacity, glassy ? 0 : 1)
            XCTAssertNil(shown.knob?.animation(forKey: "opacity"))
            show(view, at: start + 2)
            XCTAssertEqual(shown.knob?.opacity, glassy ? 0 : 1)
            if glassy {
                let glass = try XCTUnwrap(shown.glass)
                XCTAssertTrue(glass.root.superlayer === shown.lens)
                XCTAssertEqual(try XCTUnwrap(glass.currentProgress), 1, accuracy: 1e-3)
                XCTAssertTrue(glass.hasSurface)
                assertOver(shown.lensFrame, lifted)
            } else {
                XCTAssertNil(shown.lens)
            }
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "on"), .bool(true))
            XCTAssertTrue(shown.isOn)
            XCTAssertEqual(try XCTUnwrap(shown.knobFrame).size, rest.size)
            XCTAssertEqual(shown.knob?.opacity, glassy ? 0 : 1)
            XCTAssertEqual(shown.lens != nil, glassy)
            show(view, at: start + 2.1)
            XCTAssertEqual(Double(try XCTUnwrap(shown.knob).opacity), glassy ? 0.5 : 1, accuracy: 0.01)
            show(view, at: start + 2.2)
            XCTAssertEqual(shown.knob?.opacity, 1)
            show(view, at: start + 5)
            XCTAssertEqual(shown.knob?.opacity, 1)
            XCTAssertNil(shown.lens, "lens \(lens)")
            XCTAssertEqual(view.rustPage?.thumbLenses.count, 0)
        }
    }

    func testDragMovesTheLensWithTheThumb() throws {
        for lens in [true, false] {
            LoomControlLens.enabled = { lens }
            let glassy = lens && LoomLensLayers.available
            let (view, toggle, shown) = try makeView()
            let start = Date().timeIntervalSince1970
            show(view, at: start)
            let rest = try XCTUnwrap(shown.knobFrame)
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            show(view, at: start + 1)
            let held = try XCTUnwrap(shown.knobFrame)
            if glassy { assertOver(shown.lensFrame, held, "held") }
            let from = view.rect(of: toggle)
            var drag = LoomToggleDrag.Session(element: toggle, at: CGPoint(x: from.midX, y: from.midY), shown: false, value: false)
            XCTAssertTrue(drag.move(to: CGPoint(x: from.midX + 6, y: from.midY), unit: shown.unit, mirrored: false))
            XCTAssertNotEqual(drag.motion.offset, 0)
            view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 6, in: view))
            let dragged = try XCTUnwrap(shown.knobFrame)
            XCTAssertEqual(dragged.midX - held.midX, drag.motion.offset, accuracy: 1e-6)
            XCTAssertEqual(dragged.size, held.size)
            if glassy {
                assertOver(shown.lensFrame, dragged, "dragged")
                view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 3, in: view))
                let back = try XCTUnwrap(shown.knobFrame)
                XCTAssertNotEqual(back.midX, dragged.midX)
                assertOver(shown.lensFrame, back, "dragged back")
                XCTAssertEqual(shown.knob?.opacity, 0)
            } else {
                XCTAssertNil(shown.lens)
            }
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 6, in: view))
            XCTAssertEqual(shown.knobFrame, rest)
            show(view, at: start + 4)
            XCTAssertEqual(shown.knobFrame, rest)
            XCTAssertEqual(shown.knob?.opacity, 1)
            XCTAssertNil(shown.lens, "lens \(lens)")
        }
    }

    func testDraggingAMirroredSwitchTowardsItsLeftTurnsItOn() throws {
        LoomControlLens.enabled = { false }
        let (view, toggle, shown) = try makeView()
        view.userInterfaceLayoutDirection = .rightToLeft
        view.updateNow()
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: -30, in: view))
        XCTAssertTrue(shown.isOn)
        view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: -30, in: view))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "on"), .bool(true))
    }

    func testNoLensWhenTheHostTurnsItOff() throws {
        LoomControlLens.enabled = { false }
        let (view, toggle, shown) = try makeView()
        let start = Date().timeIntervalSince1970
        show(view, at: start)
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        XCTAssertTrue(shown.isLifted)
        XCTAssertNil(shown.lens)
        XCTAssertEqual(shown.knob?.opacity, 1)
        for later in [0.1, 0.2, 1] {
            show(view, at: start + later)
            XCTAssertNil(shown.lens)
            XCTAssertEqual(shown.knob?.opacity, 1)
        }
        XCTAssertEqual(view.rustPage?.thumbLenses.count, 0)
        view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
        XCTAssertNil(shown.lens)
        XCTAssertEqual(shown.knob?.opacity, 1)
    }

    func testResigningKeyOrActiveCancelsAPress() throws {
        LoomControlLens.enabled = { true }
        for name in [NSWindow.didResignKeyNotification, NSApplication.didResignActiveNotification] {
            let (view, toggle, shown) = try makeView()
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 12, in: view))
            XCTAssertTrue(shown.isLifted)
            XCTAssertTrue(shown.isOn)
            NotificationCenter.default.post(name: name, object: name == NSWindow.didResignKeyNotification ? view.window : nil)
            XCTAssertFalse(shown.isLifted, name.rawValue)
            XCTAssertFalse(shown.isOn, name.rawValue)
            XCTAssertNil(shown.lens, name.rawValue)
            XCTAssertEqual(shown.knob?.opacity, 1)
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 12, in: view))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "on"), .bool(false), name.rawValue)
        }
    }

    private func hostedView(_ source: String) throws -> (LoomView, Element, MountedSwitch) {
        let view = try loomView(source, width: 200, height: 100, encoded: true)
        shown(view)
        var found: Element?
        view.runtime.root.forEachDescendant { if found == nil, $0.kind == .toggle { found = $0 } }
        let toggle = try XCTUnwrap(found)
        XCTAssertEqual(view.rustPage?.isLive, true)
        let mounted = MountedSwitch(view: view, toggle: toggle)
        XCTAssertNotNil(mounted.knob)
        XCTAssertNotNil(mounted.track)
        return (view, toggle, mounted)
    }

    func testDisablingAButtonCancelsItsDraggedSwitch() throws {
        let (view, toggle, shown) = try hostedView("""
        state locked = false
        state taps = 0
        Button { Toggle(value: false).controlled(true) }.disabled(locked).onTap { taps += 1 }
        """)
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 12, in: view))
        XCTAssertTrue(shown.isOn)
        view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 12, in: view))
        view.updateNow()
        XCTAssertFalse(shown.isOn)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(0))
    }

    func testADisabledViewRunsItsTapAndKeepsItsSwitch() throws {
        for source in [
            "Toggle(value: false).disabled(true).onTap { taps += 1 }",
            "HStack { Toggle(value: false) }.disabled(true).onTap { taps += 1 }",
        ] {
            let (view, toggle, shown) = try hostedView("state taps = 0\nVStack { \(source) }")
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
            let row = try XCTUnwrap(toggle.parent)
            view.activate(toggle.style.disabled ? toggle : row)
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "taps"), .int(2), source)
            XCTAssertFalse(shown.isOn, source)
        }
    }

    func testADisabledBoundToggleTellsWhyWithoutChangingItsValue() throws {
        let (view, toggle, shown) = try hostedView("""
        state on = false
        state taps = 0
        VStack { Toggle(isOn: $on).disabled(true).onTap { taps += 1 } }
        """)
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "on"), .bool(false))
        XCTAssertFalse(shown.isOn)
    }

    func testASwitchDraggedInADisabledRowRunsTheTapAndGoesBack() throws {
        let (view, toggle, shown) = try hostedView("""
        state taps = 0
        HStack { Toggle(value: false) }.disabled(true).onTap { taps += 1 }
        """)
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 12, in: view))
        XCTAssertTrue(shown.isOn)
        view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 12, in: view))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertFalse(shown.isOn)
    }

    func testASwitchDisabledDuringADragInsideATappableRowGoesBack() throws {
        let (view, toggle, shown) = try hostedView("""
        state locked = false
        state taps = 0
        HStack { Toggle(value: false).disabled(locked) }.onTap { taps += 1 }
        """)
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 12, in: view))
        XCTAssertTrue(shown.isOn)
        view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 12, in: view))
        view.updateNow()
        XCTAssertFalse(shown.isOn)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
    }

    func testADraggedSwitchInsideATappableRowKeepsItsPositionUnlessControlled() throws {
        for (allow, controlled) in [(false, false), (true, false), (false, true), (true, true)] {
            let body = "HStack { Text(\"Row\"); Spacer(); Toggle(value: on).controlled(\(controlled)) }.frame(width: 180, height: 44).onTap { taps = taps + 1; if \(allow) { on = !on } }"
            let (view, toggle, shown) = try hostedView("state on = false\nstate taps = 0\nVStack { \(body) }")
            let label = "allow \(allow) controlled \(controlled)"
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 12, in: view))
            XCTAssertTrue(shown.isOn, label)
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 12, in: view))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "taps"), .int(1), label)
            XCTAssertEqual(view.runtime.value(of: "on"), .bool(allow), label)
            XCTAssertEqual(shown.isOn, allow || !controlled, label)
        }
    }

    func testAClickMovesASwitchWhoseHostAnswersLaterUnlessControlled() throws {
        for controlled in [false, true] {
            let (view, toggle, shown) = try hostedView("state on = false\nstate asks = 0\nVStack { Toggle(value: on).controlled(\(controlled)).onTap { asks = asks + 1 } }")
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "asks"), .int(1))
            XCTAssertEqual(shown.isOn, !controlled, "controlled \(controlled)")
            view.runtime.set("on", .bool(true))
            view.updateNow()
            XCTAssertTrue(shown.isOn, "the host's answer settles the switch, controlled \(controlled)")
        }
    }

    func testFlippingASwitchBackBeforeTheHostAnswersAsksForTheShownSide() throws {
        let source = "state on = false\nstate asked = []\nVStack { Toggle(value: on).onChange { asked = asked + [newValue] } }"
        for input in ["click", "drag", "space"] {
            let (view, toggle, shown) = try hostedView(source)
            view.activate(toggle, flipping: toggle)
            XCTAssertTrue(shown.isOn, input)
            switch input {
            case "click":
                view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
                view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
            case "drag":
                view.mouseDown(with: mouse(.leftMouseDown, at: toggle, dx: 10, in: view))
                view.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: -10, in: view))
                view.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: -10, in: view))
            default:
                view.activate(toggle, flipping: toggle)
            }
            view.updateNow()
            XCTAssertFalse(shown.isOn, input)
            XCTAssertEqual(view.runtime.value(of: "asked"), .list([.bool(true), .bool(false)]), input)
        }
    }

    func testADragThatEndsOnTheSideAlreadyAskedForRunsNothing() throws {
        let source = "state on = false\nstate taps = 0\nVStack { Toggle(value: on).onTap { taps += 1 } }"
        let (waiting, toggle, shown) = try hostedView(source)
        waiting.activate(toggle, flipping: toggle)
        waiting.mouseDown(with: mouse(.leftMouseDown, at: toggle, dx: 10, in: waiting))
        waiting.mouseDragged(with: mouse(.leftMouseDragged, at: toggle, dx: 14, in: waiting))
        waiting.mouseUp(with: mouse(.leftMouseUp, at: toggle, dx: 14, in: waiting))
        waiting.updateNow()
        XCTAssertTrue(shown.isOn)
        XCTAssertEqual(waiting.runtime.value(of: "taps"), .int(1))
        let (answered, other, later) = try hostedView(source)
        answered.mouseDown(with: mouse(.leftMouseDown, at: other, dx: -10, in: answered))
        answered.mouseDragged(with: mouse(.leftMouseDragged, at: other, dx: 10, in: answered))
        answered.runtime.set("on", .bool(true))
        answered.updateNow()
        answered.mouseUp(with: mouse(.leftMouseUp, at: other, dx: 10, in: answered))
        answered.updateNow()
        XCTAssertTrue(later.isOn)
        XCTAssertEqual(answered.runtime.value(of: "taps"), .int(0))
    }

    func testAClickOnASwitchWithItsOwnStateFlipsItOnce() throws {
        for body in ["Toggle(value: on).onTap { on = !on }", "Toggle(isOn: $on)", "HStack { Toggle(value: on) }.frame(width: 180, height: 44).onTap { on = !on }"] {
            let (view, toggle, shown) = try hostedView("state on = false\nVStack { \(body) }")
            view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
            view.mouseUp(with: mouse(.leftMouseUp, at: toggle, in: view))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "on"), .bool(true), body)
            XCTAssertTrue(shown.isOn, body)
        }
    }

    func testKeyboardAndVoiceOverPressMoveTheSwitchLikeAClick() throws {
        for controlled in [false, true] {
            let (view, toggle, shown) = try hostedView("state on = false\nstate asks = 0\nVStack { Toggle(value: on).controlled(\(controlled)).onTap { asks = asks + 1 } }")
            view.activate(toggle, flipping: toggle)
            XCTAssertEqual(view.runtime.value(of: "asks"), .int(1))
            XCTAssertEqual(shown.isOn, !controlled, "controlled \(controlled)")
        }
    }

    func testReuseClearsTheLens() throws {
        LoomControlLens.enabled = { true }
        let (view, toggle, shown) = try hostedView("state on = false\nstate round = 0\nVStack { for i in [round] key i { Toggle(value: on).onTap { on = !on } } }")
        let start = Date().timeIntervalSince1970
        show(view, at: start)
        let rest = try XCTUnwrap(shown.knobFrame)
        view.mouseDown(with: mouse(.leftMouseDown, at: toggle, in: view))
        XCTAssertTrue(shown.isLifted)
        show(view, at: start + 1)
        if LoomLensLayers.available {
            assertOver(shown.lensFrame, shown.knobFrame)
            XCTAssertEqual(shown.knob?.opacity, 0)
            XCTAssertEqual(view.rustPage?.thumbLenses.count, 1)
        }
        view.runtime.set("round", .int(1))
        view.updateNow()
        var found: Element?
        view.runtime.root.forEachDescendant { if found == nil, $0.kind == .toggle { found = $0 } }
        let next = try XCTUnwrap(found)
        let reused = MountedSwitch(view: view, toggle: next)
        XCTAssertEqual(reused.knobFrame, rest)
        XCTAssertNil(reused.lens)
        XCTAssertEqual(reused.knob?.opacity, 1)
        XCTAssertEqual(view.rustPage?.thumbLenses.count, 0)
        view.mouseUp(with: mouse(.leftMouseUp, at: next, in: view))
        XCTAssertEqual(reused.knobFrame, rest)
        show(view, at: start + 2)
        XCTAssertNil(reused.lens)
        XCTAssertEqual(reused.knob?.opacity, 1)
    }
}

struct MountedSwitch {
    let view: LoomView
    let toggle: Element

    var layers: [CALayer] {
        view.rustPage?.flushPendingSync()
        CATransaction.flush()
        guard let root = view.layer else { return [] }
        let area = view.rect(of: toggle).insetBy(dx: -12, dy: -12)
        var found: [CALayer] = []
        let hosts = view.rustPage?.thumbLenses.values.map(\.host) ?? []
        func visit(_ layer: CALayer) {
            let frame = root.convert(layer.bounds, from: layer)
            if layer !== root, !frame.isEmpty, area.contains(frame) { found.append(layer) }
            if !hosts.contains(where: { $0 === layer }) { layer.sublayers?.forEach(visit) }
        }
        visit(root)
        return found
    }

    private var parts: [CALayer] { layers.filter { $0.backgroundColor != nil && $0.cornerRadius > 0 } }
    private func frame(_ layer: CALayer?) -> CGRect? { layer.flatMap { view.layer?.convert($0.bounds, from: $0) } }

    var knob: CALayer? { parts.last { $0.shadowOpacity > 0 } }
    var track: CALayer? { parts.first { $0.shadowOpacity == 0 } }
    var lens: CALayer? { layers.first { $0 !== knob && $0 !== track } }
    var glass: LoomLensLayers? { view.rustPage?.thumbLenses.values.first { $0.host === lens }?.lens }
    var lensFrame: CGRect? {
        guard let lens, let frame = glass?.currentFrame else { return nil }
        return view.layer?.convert(frame, from: lens)
    }
    var knobFrame: CGRect? { frame(knob) }
    var trackFrame: CGRect? { frame(track) }
    var unit: CGFloat { LoomToggleDrag.unit(view.rect(of: toggle).size) }
    func pose(lifted: Bool) -> CGRect { LoomToggleDrag.lensPose(lifted: lifted, unit: unit, around: .zero).frame }
    var isLifted: Bool { (knobFrame?.width ?? 0) > pose(lifted: false).width + 0.5 }
    var isOn: Bool {
        guard let knob = knobFrame, let track = trackFrame else { return false }
        return view.userInterfaceLayoutDirection == .rightToLeft ? knob.midX < track.midX : knob.midX > track.midX
    }
}
