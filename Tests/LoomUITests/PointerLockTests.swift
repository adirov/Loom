import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class PointerLockWindow: NSWindow {
    var key = true
    var shown = true
    override var isKeyWindow: Bool { key }
    override var occlusionState: NSWindow.OcclusionState { shown ? [.visible] : [] }
}

final class PointerLockTests: LoomUITestCase {
    private var locks = 0
    private var unlocks = 0
    private var savedCapture = LoomView.pointerCapture
    private var savedActive = LoomView.appIsActive

    override func setUp() {
        super.setUp()
        _ = NSApplication.shared
        savedCapture = LoomView.pointerCapture
        savedActive = LoomView.appIsActive
        LoomView.pointerCapture = LoomPointerCapture(lock: { [weak self] in self?.locks += 1 }, unlock: { [weak self] in self?.unlocks += 1 })
        LoomView.appIsActive = { true }
    }

    override func tearDown() {
        LoomView.releaseActivePointerLock()
        LoomView.pointerCapture = savedCapture
        LoomView.appIsActive = savedActive
        XCTAssertEqual(locks, unlocks)
        super.tearDown()
    }

    private let source = """
    state lookX = 0.0
    state lookY = 0.0
    state calls = 0
    state isLocked = false
    state taps = 0
    state scrolled = 0.0
    state keys = ""
    state gone = false
    state off = false
    on key(code) { keys = keys + code + "," }
    on poke() { lookX = lookX + 1 }
    ZStack(alignment: .topLeading) {
        if !gone {
            Rect().frame(width: 300, height: 200).fill("#333333")
                .onLook {
                    lookX = lookX + dx
                    lookY = lookY + dy
                    calls += 1
                    isLocked = locked
                }
                .onTap { taps += 1 }
                .onScroll { scrolled = scrolled + dy }
                .disabled(off)
                .id("scene")
        }
        Button("Pause") { taps += 100 }.frame(width: 60, height: 24).id("pause")
    }
    """

    private func makeView(_ text: String? = nil) throws -> (LoomView, PointerLockWindow) {
        let doc = try Document(data: LoomCompiler.compile(text ?? source, trust: .untrusted).encoded())
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 200), trust: .untrusted)
        view.routesKeys = true
        view.inputCaptureHint = "Press Esc to exit"
        let window = PointerLockWindow(view)
        windows.append(window)
        view.updateNow()
        return (view, window)
    }

    private func mouse(_ type: NSEvent.EventType, _ view: LoomView, _ p: CGPoint, modifiers: NSEvent.ModifierFlags = []) throws -> NSEvent { LoomUITests.event(view, type, p, flags: modifiers, at: 0) }

    private func click(_ view: LoomView, _ p: CGPoint = CGPoint(x: 150, y: 120), modifiers: NSEvent.ModifierFlags = []) throws {
        view.mouseDown(with: try mouse(.leftMouseDown, view, p, modifiers: modifiers))
        view.mouseUp(with: try mouse(.leftMouseUp, view, p, modifiers: modifiers))
    }

    private func move(_ dx: Int64, _ dy: Int64, _ type: CGEventType = .mouseMoved) throws -> NSEvent {
        let cg = try XCTUnwrap(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: .zero, mouseButton: .left))
        cg.setIntegerValueField(.mouseEventDeltaX, value: dx)
        cg.setIntegerValueField(.mouseEventDeltaY, value: dy)
        return try XCTUnwrap(NSEvent(cgEvent: cg))
    }

    private func key(_ code: UInt16, _ text: String, modifiers: NSEvent.ModifierFlags = [], window: NSWindow) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0, windowNumber: window.windowNumber,
                                       context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code))
    }

    private func number(_ view: LoomView, _ name: String) -> Double {
        view.runtime.value(of: name)?.asDouble ?? .nan
    }

    private func lockedView() throws -> (LoomView, PointerLockWindow) {
        let (view, window) = try makeView()
        try click(view)
        XCTAssertTrue(view.pointerLocked)
        return (view, window)
    }

    func testAClickLocksThePointerAndMovesArriveCoalescedOncePerFrame() throws {
        let (view, window) = try makeView()
        window.acceptsMouseMovedEvents = false
        try click(view)
        XCTAssertTrue(view.pointerLocked)
        XCTAssertEqual(locks, 1)
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(window.acceptsMouseMovedEvents)
        XCTAssertEqual(view.runtime.value(of: "isLocked"), .bool(true))
        XCTAssertEqual(view.runtime.value(of: "calls"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(0))
        XCTAssertTrue(view.inputCaptureHintShown)
        XCTAssertTrue(view.captureHintPill?.layer.superlayer === view.layer)
        XCTAssertGreaterThan(view.captureHintPill?.layer.zPosition ?? 0, view.content.zPosition)

        for _ in 0..<3 { XCTAssertTrue(view.routeCapturedPointer(try move(3, -2))) }
        XCTAssertTrue(view.routeCapturedPointer(try move(1, 1, .leftMouseDragged)))
        XCTAssertEqual(view.runtime.value(of: "calls"), .int(1))
        view.flushPointerLook()
        XCTAssertEqual(view.runtime.value(of: "calls"), .int(2))
        XCTAssertEqual(number(view, "lookX"), 10, accuracy: 0.001)
        XCTAssertEqual(number(view, "lookY"), -5, accuracy: 0.001)
        view.flushPointerLook()
        XCTAssertEqual(view.runtime.value(of: "calls"), .int(2))

        try click(view)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertTrue(view.pointerLocked)

        view.releasePointerLock()
        XCTAssertFalse(window.acceptsMouseMovedEvents)
        XCTAssertEqual(view.runtime.value(of: "isLocked"), .bool(false))
        XCTAssertFalse(view.routeCapturedPointer(try move(5, 5)))
    }

    func testTheCaptureHintDrawsItsTextUprightInTheMiddle() throws {
        let (view, _) = try lockedView()
        let pill = try XCTUnwrap(view.captureHintPill?.layer), label = try XCTUnwrap(pill.sublayers?.first)
        let ink = view.theme.color(nil, default: "background"), scale = label.contentsScale
        let caption = LoomCoreTextBackend.Label(try XCTUnwrap(view.inputCaptureHint), font: LoomFont.systemFont(ofSize: 12, weight: .medium), color: ink)
        let plan = LoomCaptureHintPlan(text: caption.size, width: view.bounds.width, top: 0)
        XCTAssertEqual(pill.bounds.size, plan.frame.size)
        XCTAssertEqual(pill.cornerRadius, plan.frame.height / 2)
        XCTAssertEqual(label.frame, plan.label)
        let drawn = NSBitmapImageRep(cgImage: label.contents as! CGImage)
        let width = Int(plan.label.width * scale), height = Int(plan.label.height * scale)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.scaleBy(x: scale, y: scale)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        caption.draw(at: .zero)
        NSGraphicsContext.restoreGraphicsState()
        let expected = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        XCTAssertEqual(drawn.pixelsWide, width)
        XCTAssertEqual(drawn.pixelsHigh, height)
        XCTAssertEqual(drawn.tiffRepresentation, expected.tiffRepresentation)
        XCTAssertTrue((0..<height).contains { y in (0..<width).contains { x in (drawn.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.5 } })
    }

    func testThePointerIsNeverLockedWithoutAUserClickInAKeyActiveWindow() throws {
        let (view, window) = try makeView()
        _ = view.handle("poke")
        view.updateNow()
        XCTAssertEqual(number(view, "lookX"), 1, accuracy: 0.001)
        XCTAssertFalse(view.pointerLocked)

        window.key = false
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        window.key = true

        LoomView.appIsActive = { false }
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        LoomView.appIsActive = { true }

        try click(view, modifiers: .control)
        try click(view, modifiers: .command)
        XCTAssertFalse(view.pointerLocked)

        let taps = number(view, "taps")
        try click(view, CGPoint(x: 20, y: 10))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(number(view, "taps"), taps + 100, accuracy: 0.001)

        view.inputCaptureHint = nil
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.inputCaptureHint = "Press Esc to exit"

        view.acceptsFocus = false
        window.makeFirstResponder(nil)
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.acceptsFocus = true

        view.setPlaybackActive(false)
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.setPlaybackActive(true)

        view.runtime.set("off", .bool(true))
        view.updateNow()
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(locks, 0)
    }

    func testEscapeReleasesTheLockAndStillReachesTheDocument() throws {
        let (view, window) = try lockedView()
        view.keyDown(with: try key(53, "\u{1b}", window: window))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 1)
        XCTAssertEqual(view.runtime.value(of: "keys"), .string("escape,"))
        XCTAssertEqual(view.runtime.value(of: "isLocked"), .bool(false))

        try click(view)
        XCTAssertTrue(view.pointerLocked)
        view.routeGameKey(try key(53, "\u{1b}", window: window), down: true)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(view.runtime.value(of: "keys"), .string("escape,escape,"))

        try click(view)
        view.pointerLockMonitor(try key(53, "\u{1b}", window: window))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 3)
    }

    func testSystemShortcutsAndMenuClicksReleaseTheLock() throws {
        let (view, window) = try lockedView()
        view.pointerLockMonitor(try key(0, "a", window: window))
        XCTAssertTrue(view.pointerLocked)
        view.pointerLockMonitor(try key(48, "\t", modifiers: .command, window: window))
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        view.pointerLockMonitor(try mouse(.leftMouseDown, view, CGPoint(x: 150, y: 120)))
        XCTAssertTrue(view.pointerLocked)
        view.pointerLockMonitor(try mouse(.rightMouseDown, view, CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        view.pointerLockMonitor(try mouse(.leftMouseDown, view, CGPoint(x: 150, y: 120), modifiers: .control))
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        view.rightMouseDown(with: try mouse(.rightMouseDown, view, CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 4)
    }

    func testFocusAndWindowChangesReleaseTheLock() throws {
        let (view, window) = try lockedView()
        window.makeFirstResponder(nil)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertFalse(view.inputCaptureHintShown)

        try click(view)
        window.key = false
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        XCTAssertFalse(view.pointerLocked)
        window.key = true

        window.acceptsMouseMovedEvents = true
        try click(view)
        NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
        XCTAssertTrue(view.pointerLocked)
        window.shown = false
        NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
        XCTAssertFalse(view.pointerLocked)
        window.shown = true

        try click(view)
        NotificationCenter.default.post(name: NSWindow.willBeginSheetNotification, object: window)
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        NotificationCenter.default.post(name: NSWindow.didMiniaturizeNotification, object: window)
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        NotificationCenter.default.post(name: NSApplication.willResignActiveNotification, object: NSApp)
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        NotificationCenter.default.post(name: NSWindow.willCloseNotification, object: window)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertTrue(window.acceptsMouseMovedEvents)
        XCTAssertEqual(locks, 7)
        XCTAssertEqual(unlocks, 7)
    }

    func testLeavingTheWindowHidingPausingOrLosingTheViewReleasesTheLock() throws {
        let (view, window) = try lockedView()
        view.isHidden = true
        XCTAssertFalse(view.pointerLocked)
        view.isHidden = false

        try click(view)
        view.setPlaybackActive(false)
        XCTAssertFalse(view.pointerLocked)
        view.setPlaybackActive(true)

        try click(view)
        view.runtime.set("off", .bool(true))
        view.updateNow()
        XCTAssertFalse(view.routeCapturedPointer(try move(1, 1)))
        XCTAssertFalse(view.pointerLocked)
        view.runtime.set("off", .bool(false))
        view.updateNow()

        try click(view)
        _ = view.routeCapturedPointer(try move(4, 0))
        view.runtime.set("gone", .bool(true))
        view.updateNow()
        view.flushPointerLook()
        XCTAssertFalse(view.pointerLocked)
        view.runtime.set("gone", .bool(false))
        view.updateNow()

        try click(view)
        LoomView.releaseActivePointerLock()
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        window.contentView = nil
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 6)
    }

    func testOnlyOneViewHoldsTheLock() throws {
        let (first, _) = try lockedView()
        let (second, _) = try lockedView()
        XCTAssertFalse(first.pointerLocked)
        XCTAssertTrue(second.pointerLocked)
        XCTAssertEqual(unlocks, 1)
    }

    func testADroppedLockRestoresTheCursor() throws {
        let view = try loomView("state n = 0\nRect().onLook { n += 1 }", width: 10, height: 10, encoded: true)
        let window = makeWindow(frame: view.frame)
        defer { window.close() }
        var lock: LoomPointerLock? = LoomPointerLock(element: view.runtime.root, point: .zero, window: window, capture: LoomView.pointerCapture)
        XCTAssertNotNil(lock)
        XCTAssertEqual(locks, 1)
        lock = nil
        XCTAssertEqual(unlocks, 1)
    }

    func testGesturesWhileLockedGoToTheDocumentAtTheLockPoint() throws {
        let (view, _) = try lockedView()
        XCTAssertTrue(view.capturesGesture(try gesture(-4, phase: 1)))
        XCTAssertTrue(view.routeCapturedPointer(try gesture(-4, phase: 1)))
        view.scrollWheel(with: try gesture(-6, phase: 2))
        XCTAssertNotEqual(number(view, "scrolled"), 0)
        view.releasePointerLock()
        XCTAssertFalse(view.routeCapturedPointer(try gesture(-4, phase: 1)))
    }

    func testGestureCaptureDependsOnAHandlerUnderThePointer() throws {
        let (view, _) = try makeView()
        XCTAssertTrue(view.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.capturesGesture(.magnify, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.capturesGesture(.scroll, at: CGPoint(x: 150, y: 400)))
        let (swipe, _) = try makeView("state n = 0\nRect().frame(width: 300, height: 200).onSwipe { n += direction }")
        XCTAssertTrue(swipe.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        let (plain, _) = try makeView("state n = 0\nRect().frame(width: 300, height: 200).onTap { n += 1 }")
        XCTAssertFalse(plain.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(plain.capturesGesture(try gesture(3, phase: 1)))
    }
}
