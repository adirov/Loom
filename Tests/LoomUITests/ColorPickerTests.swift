import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ColorPickerTests: XCTestCase {
    static let legacyBehaviour = [
        "the hue/saturation plane fills the width and height - 40; hue runs left to right, saturation from 1 at the top to 0 at the bottom: testIsALayerWithTheLegacyLayout, testAPressInThePlanePicksHueAndSaturation",
        "the brightness bar is 42 pt in from both sides, 29 pt tall, 40 pt from the bottom; brightness runs from 1 at its left to 0 at its right: testAPressOnTheBarPicksBrightnessAndKeepsTheHue",
        "the 45 pt knob centres on the colour, kept inside the plane; the 12x42 pointer sits at the brightness, 46 pt from the bottom: testIsALayerWithTheLegacyLayout",
        "a press on the bar or the pointer drags brightness, anywhere else drags the colour, for the whole gesture: testAPressOnTheBarPicksBrightnessAndKeepsTheHue, testAGestureStaysOnThePartItStartedOn",
        "drags clamp to the plane and the bar; a drag's x never goes below 1 pt: testDragsClampToThePlane",
        "every press, changed drag step and release reports the colour (onChange, #rrggbb): testPressDragAndReleaseReportTheColour",
        "the screen's colour sets the picker; a colour equal to the picker's own (8-bit hex) keeps its hue and saturation, as at brightness 0: testTheScreensColourSetsThePickerButItsOwnEchoDoesNot",
        "no animations, no work at rest: testNoAnimationsAndNothingRedrawsAtRest",
        "the picker is drawn by the document's layer tree but takes the pointer like the native it replaced: a press anywhere on it is the picker's even under other elements, never moves keyboard focus and doesn't accept the first mouse of an inactive window: testAPressKeepsFocusAndSkipsTheFirstMouse, testThePickerTakesPressesOverLaterSiblings",
    ]

    func make(_ color: String = "#2481cc", keep: Bool = true, width: CGFloat = 350, height: CGFloat = 122) throws -> (NSWindow, LoomView) {
        let doc = try LoomCompiler.compile("""
        state color = "\(color)"
        state seen = []
        VStack(spacing: 0, alignment: .leading) { ColorPicker(color: color).frame(width: \(Int(width)), height: \(Int(height))).id("p").onChange { \(keep ? "color = newValue; " : "")seen = seen + [newValue] } }
        """)
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: width, height: height), trust: .app)
        let window = RetinaTestWindow(view)
        view.updateNow()
        return (window, view)
    }

    func mouse(_ type: NSEvent.EventType, _ view: NSView, _ p: CGPoint) -> NSEvent { event(view, type, p, at: 0) }

    func gesture(_ view: NSView, _ points: [CGPoint], release: Bool = true) {
        view.mouseDown(with: mouse(.leftMouseDown, view, points[0]))
        for p in points.dropFirst() { view.mouseDragged(with: mouse(.leftMouseDragged, view, p)) }
        if release { view.mouseUp(with: mouse(.leftMouseUp, view, points.last!)) }
    }

    func seen(_ view: LoomView) -> [String] {
        view.runtime.value(of: "seen")?.asList?.compactMap(\.asString) ?? []
    }

    private func layers(_ view: LoomView, id: String = "p") throws -> [CALayer] {
        let page = try XCTUnwrap(view.rustPage)
        func descendants(_ layer: CALayer) -> [CALayer] {
            [layer] + (layer.sublayers ?? []).flatMap(descendants)
        }
        let layers = page.layers(id: id).flatMap(descendants)
        XCTAssertFalse(layers.isEmpty)
        return layers
    }

    private func knob(_ view: LoomView, id: String = "p") throws -> CALayer {
        try XCTUnwrap(layers(view, id: id).first { $0.bounds.size == CGSize(width: 40, height: 40) })
    }

    private func pointer(_ view: LoomView) throws -> CGRect {
        try XCTUnwrap(layers(view).first { $0.bounds.size == CGSize(width: 12, height: 42) }).frame
    }

    func testIsALayerWithTheLegacyLayout() throws {
        let (w, view) = try make()
        defer { w.close() }
        XCTAssertEqual(view.element(id: "p")?.kind, .colorPicker)
        XCTAssertNil(view.nativeControl(for: try XCTUnwrap(view.element(id: "p"))))
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertEqual(view.rustPage?.rect(of: "p", skipHidden: true), CGRect(x: 0, y: 0, width: 350, height: 122))
        let parts = try layers(view)
        XCTAssertTrue(parts.allSatisfy { $0.superlayer != nil })
        XCTAssertTrue(parts.contains { $0.frame == CGRect(x: 0, y: 0, width: 350, height: 82) })
        XCTAssertTrue(parts.contains { $0.frame == CGRect(x: 42, y: 82, width: 266, height: 29) })
        let gradients = parts.compactMap { $0 as? CAGradientLayer }
        XCTAssertEqual(gradients.filter { $0.colors?.count == 7 }.count, 1)
        XCTAssertGreaterThanOrEqual(gradients.filter { ($0.colors?.count ?? 0) >= 2 }.count, 3)
        let hsv = try XCTUnwrap(LoomHSV(hex: "#2481cc"))
        let disc = try knob(view)
        let knobX = 350 * hsv.hue - 22.5
        XCTAssertEqual(disc.frame.minX - 3, (knobX * 2).rounded(.down) / 2, accuracy: 0.001)
        XCTAssertEqual(disc.frame.width + 6, 46)
        XCTAssertNotNil(disc.contents)
        let marker = try pointer(view)
        XCTAssertEqual(marker.minX, 42 - 6 + 266 * (1 - hsv.brightness), accuracy: 0.001)
        XCTAssertEqual(marker.minY, 122 - 46)
        XCTAssertEqual(marker.size, CGSize(width: 12, height: 42))
        XCTAssertEqual(parts.filter { $0.bounds.size == marker.size && $0.contents != nil }.count, 2)
    }

    func testAPressInThePlanePicksHueAndSaturation() throws {
        let (w, view) = try make("#ff0000")
        defer { w.close() }
        gesture(view, [CGPoint(x: 175, y: 41)])
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, "#80ffff")
        XCTAssertEqual(seen(view), ["#80ffff", "#80ffff"])
    }

    func testAPressOnTheBarPicksBrightnessAndKeepsTheHue() throws {
        let (w, view) = try make("#2481cc")
        defer { w.close() }
        var before = LoomHSV(packed: 0x2481cc)
        gesture(view, [CGPoint(x: 42 + 266 * 0.75, y: 97)])
        before.brightness = 0.25
        XCTAssertEqual(seen(view), [before.hex, before.hex])
        gesture(view, [CGPoint(x: 100, y: 97), CGPoint(x: 500, y: 97)])
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, "#000000")
        view.updateNow()
        gesture(view, [CGPoint(x: 42, y: 97)])
        before.brightness = 1
        XCTAssertEqual(seen(view).last, before.hex)
    }

    func testAGestureStaysOnThePartItStartedOn() throws {
        let (w, view) = try make("#2481cc")
        defer { w.close() }
        var before = LoomHSV(packed: 0x2481cc)
        gesture(view, [CGPoint(x: 100, y: 97), CGPoint(x: 150, y: 10)])
        before.brightness = 1 - (150 - 42) / 266
        XCTAssertEqual(seen(view).last, before.hex)
        view.updateNow()
        let marker = try pointer(view)
        gesture(view, [CGPoint(x: marker.midX, y: marker.minY + 2), CGPoint(x: 42, y: 30)])
        before.brightness = 1
        XCTAssertEqual(seen(view).last, before.hex)
        gesture(view, [CGPoint(x: 70, y: 30), CGPoint(x: 140, y: 100)])
        XCTAssertEqual(seen(view).last, "#ffffff")
    }

    func testDragsClampToThePlane() throws {
        let (w, view) = try make("#2481cc")
        defer { w.close() }
        gesture(view, [CGPoint(x: 100, y: 30), CGPoint(x: -40, y: -10)])
        XCTAssertEqual(seen(view).last, LoomHSV(hue: 1 / 350, saturation: 1, brightness: 0.8).hex)
        view.updateNow()
        let before = try knob(view).frame
        gesture(view, [CGPoint(x: 100, y: 30), CGPoint(x: 900, y: 300)])
        XCTAssertEqual(seen(view).last, "#cccccc")
        view.updateNow()
        let after = try knob(view).frame
        XCTAssertEqual(after.minX - 3, 350 - 45)
        XCTAssertEqual(after.minY - 3, 82 - 45)
        XCTAssertNotEqual(before, after)
        gesture(view, [CGPoint(x: 0, y: 30)], release: false)
        XCTAssertEqual(seen(view).last, LoomHSV(hue: 0, saturation: 1 - 30 / 82, brightness: 0.8).hex)
        view.mouseUp(with: mouse(.leftMouseUp, view, CGPoint(x: 0, y: 30)))
    }

    func testPressDragAndReleaseReportTheColour() throws {
        let (w, view) = try make("#2481cc")
        defer { w.close() }
        let points = [CGPoint(x: 60, y: 20), CGPoint(x: 120, y: 40), CGPoint(x: 210, y: 55)]
        gesture(view, [points[0]] + points)
        let expected = points.map { LoomHSV(hue: $0.x / 350, saturation: 1 - $0.y / 82, brightness: 0.8).hex }
        XCTAssertEqual(seen(view), expected + [expected[2]])
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, expected.last)
    }

    func testBlockingThePickerEndsTheCurrentGesture() throws {
        let doc = try LoomCompiler.compile("""
        state color = "#2481cc"
        state locked = true
        state saving = false
        state seen = []
        VStack {
            ColorPicker(color: color).frame(width: 350, height: 122).id("p").disabled(locked).onChange {
                color = newValue
                seen = seen + [newValue]
            }
        }.busy(saving)
        """)
        let frame = NSRect(x: 0, y: 0, width: 350, height: 122)
        let view = LoomView(document: doc, frame: frame)
        let window = RetinaTestWindow(view)
        defer { window.close() }
        view.updateNow()
        let initialPointer = try pointer(view)
        let start = CGPoint(x: 70, y: 97)
        let end = CGPoint(x: 270, y: 97)
        gesture(view, [start, end])
        XCTAssertTrue(seen(view).isEmpty)
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, "#2481cc")
        XCTAssertEqual(try pointer(view), initialPointer)

        view.runtime.set("locked", .bool(false))
        view.runtime.set("saving", .bool(true))
        view.updateNow()
        gesture(view, [start, end])
        XCTAssertTrue(seen(view).isEmpty)
        view.runtime.set("saving", .bool(false))
        view.updateNow()
        for key in ["locked", "saving"] {
            let count = seen(view).count
            gesture(view, [start], release: false)
            view.updateNow()
            XCTAssertEqual(seen(view).count, count + 1)
            let color = try XCTUnwrap(seen(view).last)
            let marker = try pointer(view)
            view.runtime.set(key, .bool(true))
            view.updateNow()
            view.runtime.set(key, .bool(false))
            view.updateNow()
            view.mouseDragged(with: mouse(.leftMouseDragged, view, end))
            view.mouseUp(with: mouse(.leftMouseUp, view, end))
            XCTAssertEqual(seen(view).count, count + 1)
            view.updateNow()
            XCTAssertEqual(try pointer(view), marker)
            XCTAssertEqual(view.runtime.value(of: "color")?.asString, color)
        }
        let count = seen(view).count
        gesture(view, [start, end])
        XCTAssertEqual(seen(view).count, count + 3)
    }

    func testTheScreensColourSetsThePickerButItsOwnEchoDoesNot() throws {
        let (w, view) = try make("#2481cc", keep: false)
        defer { w.close() }
        let start = try knob(view).frame
        gesture(view, [CGPoint(x: 175, y: 41)])
        view.updateNow()
        let picked = try knob(view).frame
        XCTAssertNotEqual(start, picked)
        XCTAssertEqual(picked.origin, CGPoint(x: 155.5, y: 21.5))
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, "#2481cc")
        view.runtime.set("color", .string("#ff6a00"))
        view.updateNow()
        let changed = try knob(view).frame
        XCTAssertNotEqual(changed, picked)
        XCTAssertEqual(try pointer(view).midX, 42)
        view.runtime.set("color", .string("not a colour"))
        view.updateNow()
        XCTAssertEqual(try knob(view).frame, changed)
        XCTAssertEqual(try pointer(view).midX, 42)
    }

    func testAPickerWithATapActionIsExposedToVoiceOver() throws {
        let doc = try LoomCompiler.compile("""
        state taps = 0
        ColorPicker(color: "#2481cc").frame(width: 350, height: 122).onTap { taps += 1 }.accessibility("Tint")
        """)
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 350, height: 122), trust: .app)
        let window = RetinaTestWindow(view)
        defer { window.close() }
        view.updateNow()
        let items = (view.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }
        let picker = try XCTUnwrap(items.first { $0.accessibilityLabel() == "Tint" })
        XCTAssertTrue(picker.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 1)
    }

    func testAPressKeepsFocusAndSkipsTheFirstMouse() throws {
        let (w, view) = try make("#2481cc")
        let other = NSView(frame: .zero)
        let field = NSTextField(frame: .zero)
        other.addSubview(field)
        w.contentView = other
        other.addSubview(view)
        XCTAssertTrue(w.makeFirstResponder(field))
        let responder = w.firstResponder
        let down = mouse(.leftMouseDown, view, CGPoint(x: 60, y: 20))
        XCTAssertFalse(view.acceptsFirstMouse(for: down))
        XCTAssertTrue(view.acceptsFirstMouse(for: mouse(.leftMouseDown, view, CGPoint(x: 60, y: 200))))
        view.mouseDown(with: down)
        view.mouseUp(with: mouse(.leftMouseUp, view, CGPoint(x: 60, y: 20)))
        XCTAssertTrue(w.firstResponder === responder)
        XCTAssertEqual(seen(view).count, 2)
        w.close()
    }

    func testThePickerTakesPressesOverLaterSiblings() throws {
        let doc = try LoomCompiler.compile("""
        state color = "#2481cc"
        state taps = 0
        ZStack(alignment: .topLeading) {
            ColorPicker(color: color).frame(width: 350, height: 122).id("p").onChange { color = newValue }
            Rect().frame(width: 60, height: 60).background("#ff0000").onTap { taps = taps + 1 }
        }
        """)
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 350, height: 122), trust: .app)
        let window = RetinaTestWindow(view)
        view.updateNow()
        gesture(view, [CGPoint(x: 30, y: 30)])
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 0)
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, LoomHSV(hue: 30.0 / 350, saturation: 1 - 30.0 / 82, brightness: try XCTUnwrap(LoomHSV(hex: "#2481cc")).brightness).hex)
        window.close()
    }

    func testPickersSharingAColourRedrawAtTheNextLayoutPass() throws {
        let doc = try LoomCompiler.compile("""
        state color = "#2481cc"
        VStack(spacing: 0, alignment: .leading) {
            ColorPicker(color: color).frame(width: 350, height: 122).id("a").onChange { color = newValue }
            ColorPicker(color: color).frame(width: 350, height: 122).id("b")
        }
        """)
        let view = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 350, height: 244), trust: .app)
        let window = RetinaTestWindow(view)
        view.updateNow()
        func position(_ id: String) throws -> CGRect {
            let disc = try knob(view, id: id)
            let frame = try XCTUnwrap(view.rustPage?.rect(of: id, skipHidden: true))
            return disc.convert(disc.bounds, to: view.layer).offsetBy(dx: -frame.minX, dy: -frame.minY)
        }
        let before = try position("b")
        gesture(view, [CGPoint(x: 175, y: 41)])
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "color")?.asString, "#66cccc")
        XCTAssertNotEqual(try position("b"), before)
        XCTAssertEqual(try position("b"), try position("a"))
        window.close()
    }

    func testHexMatchesNSColor() {
        for h in stride(from: 0.0, through: 1.0, by: 0.07) {
            for s in stride(from: 0.0, through: 1.0, by: 0.13) {
                for v in stride(from: 0.0, through: 1.0, by: 0.11) {
                    let hsv = LoomHSV(hue: h, saturation: s, brightness: v)
                    let c = NSColor(hue: h, saturation: s, brightness: v, alpha: 1).usingColorSpace(.deviceRGB)!
                    let expected = String(format: "#%02x%02x%02x", Int((c.redComponent * 255).rounded()), Int((c.greenComponent * 255).rounded()), Int((c.blueComponent * 255).rounded()))
                    XCTAssertEqual(hsv.hex, expected)
                }
            }
        }
    }

    func testNoAnimationsAndNothingRedrawsAtRest() throws {
        let (w, view) = try make("#2481cc")
        defer { w.close() }
        gesture(view, [CGPoint(x: 60, y: 20), CGPoint(x: 200, y: 50)])
        view.updateNow()
        let before = try layers(view)
        for layer in before { XCTAssertNil(layer.animationKeys()) }
        let contents = before.map { $0.contents.map { $0 as AnyObject } }
        view.updateNow()
        let after = try layers(view)
        XCTAssertEqual(before.map(ObjectIdentifier.init), after.map(ObjectIdentifier.init))
        for (old, layer) in zip(contents, after) {
            XCTAssertTrue(old === layer.contents.map { $0 as AnyObject })
            XCTAssertNil(layer.animationKeys())
        }
    }

    func testColorPickerIsFreed() throws {
        weak var weakView: LoomView?
        weak var weakPicker: CALayer?
        try autoreleasepool {
            let (w, view) = try make()
            let p = try knob(view)
            gesture(view, [CGPoint(x: 60, y: 20), CGPoint(x: 200, y: 50)])
            weakView = view
            weakPicker = p
            w.contentView = nil
            w.close()
        }
        let deadline = Date().addingTimeInterval(1.5)
        while (weakView != nil || weakPicker != nil) && Date() < deadline { RunLoop.current.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertNil(weakView, "LoomView leaked")
        XCTAssertNil(weakPicker, "Color picker knob leaked")
    }
}
