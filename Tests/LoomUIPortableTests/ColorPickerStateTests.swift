import Foundation
import LoomCore
import XCTest

final class ColorPickerStateTests: XCTestCase {
    private let size = CGSize(width: 350, height: 122)

    private func picker(_ color: String) -> LoomColorPickerState {
        var state = LoomColorPickerState()
        state.show(color)
        return state
    }

    func testTheKnobAndPointerFollowTheColour() {
        let geometry = LoomColorPickerGeometry(size: size)
        XCTAssertEqual(geometry.plane, CGRect(x: 0, y: 0, width: 350, height: 82))
        XCTAssertEqual(geometry.bar, CGRect(x: 42, y: 82, width: 266, height: 29))
        XCTAssertEqual(geometry.knob(LoomHSV(hue: 0.5, saturation: 0.5, brightness: 1)), CGRect(x: 152.5, y: 18.5, width: 45, height: 45))
        XCTAssertEqual(geometry.knob(LoomHSV(hue: 0, saturation: 1, brightness: 1)).origin, .zero)
        XCTAssertEqual(geometry.knob(LoomHSV(hue: 1, saturation: 0, brightness: 1)).origin, CGPoint(x: 305, y: 37))
        XCTAssertEqual(geometry.pointer(1), CGRect(x: 36, y: 76, width: 12, height: 42))
        XCTAssertEqual(geometry.pointer(0), CGRect(x: 302, y: 76, width: 12, height: 42))
        let triangles = LoomColorPickerGeometry.pointerTriangles(in: geometry.pointer(1))
        XCTAssertEqual(triangles.flatMap { [$0.left, $0.right, $0.tip] }, [
            CGPoint(x: 36.5, y: 76.5), CGPoint(x: 47.5, y: 76.5), CGPoint(x: 42, y: 82.5),
            CGPoint(x: 36.5, y: 117.5), CGPoint(x: 47.5, y: 117.5), CGPoint(x: 42, y: 111.5)
        ])
    }

    func testPartBoundariesAndCopyingAnActivePick() {
        let layout = LoomColorPickerGeometry(size: size)
        let point = CGPoint(x: 42, y: 82)
        XCTAssertEqual(layout.part(at: point, pointer: .zero), .brightness)
        XCTAssertEqual(layout.part(at: CGPoint(x: 308, y: 82), pointer: .zero), .color)
        var first = picker("#ff0000")
        XCTAssertEqual(layout.pick(.brightness, at: point, from: first.color), first.color)
        XCTAssertEqual(first.press(at: point, in: size), "#ff0000")
        var second = first
        first.cancel()
        XCTAssertNil(first.release())
        XCTAssertEqual(second.drag(to: CGPoint(x: 175, y: 0), in: size), "#800000")
        XCTAssertEqual(second.release(), "#800000")
        XCTAssertEqual(first.color.hex, "#ff0000")
    }

    func testAPickerWithoutRoomForAPartPicksNothingThere() {
        var narrow = picker("#2481cc")
        let start = narrow.color
        XCTAssertEqual(LoomColorPickerGeometry(size: CGSize(width: 60, height: 122)).bar.width, 0)
        _ = narrow.press(at: CGPoint(x: 30, y: 90), in: CGSize(width: 60, height: 122))
        XCTAssertEqual(narrow.color, LoomHSV(hue: 0.5, saturation: 0, brightness: start.brightness))
        var flat = picker("#2481cc")
        XCTAssertEqual(flat.press(at: CGPoint(x: 0, y: 0), in: CGSize(width: 350, height: 40)), "#2481cc")
        XCTAssertEqual(flat.press(at: .zero, in: .zero), "#2481cc")
        XCTAssertEqual(flat.color, start)
    }

    func testEveryColourSurvivesTheConversion() {
        for packed in stride(from: UInt32(0), through: 0xffffff, by: 4099) {
            let color = LoomHSV(packed: packed)
            XCTAssertEqual(color.packed, packed)
            XCTAssertEqual(LoomHSV.packed(color.hex), packed)
        }
        XCTAssertEqual(LoomHSV(hue: 1, saturation: 1, brightness: 1).hex, "#ff0000")
        XCTAssertEqual(LoomHSV(hue: 0.5, saturation: 0.5, brightness: 0.8).hex, "#66cccc")
        XCTAssertEqual(LoomHSV(packed: 0x00000a).hex, "#00000a")
        for byte in UInt32(0)...255 { XCTAssertEqual(LoomHSV(packed: byte * 0x10101).hex, "#" + String(repeating: String(format: "%02x", Int(byte)), count: 3)) }
    }

    func testOnlySixHexDigitsAreAColour() {
        XCTAssertEqual(["#2481cc", "2481CC", "#2481ccff"].map(LoomHSV.packed), [0x2481cc, 0x2481cc, 0x2481cc])
        XCTAssertEqual(["", "#", "#12345", "+12345", "#zzzzzz", "red", "\u{FF11}23456"].map(LoomHSV.packed), Array(repeating: nil, count: 7))
    }

    func testAPressPicksThePartForTheWholeGesture() {
        var state = picker("#ff0000")
        XCTAssertEqual(state.press(at: CGPoint(x: 175, y: 97), in: size), "#800000")
        XCTAssertEqual(state.drag(to: CGPoint(x: 241.5, y: 10), in: size), "#400000")
        XCTAssertEqual(state.release(), "#400000")
        XCTAssertEqual(state.press(at: CGPoint(x: 241.5, y: 77), in: size), "#400000")
        XCTAssertEqual(state.drag(to: CGPoint(x: 42, y: 40), in: size), "#ff0000")
        _ = state.press(at: CGPoint(x: 70, y: 41), in: size)
        _ = state.drag(to: CGPoint(x: 140, y: 97), in: size)
        XCTAssertEqual(state.color, LoomHSV(hue: 0.4, saturation: 0, brightness: 1))
    }

    func testAPressFollowsThePointerThatIsStillOnScreen() {
        let shown = LoomColorPickerGeometry(size: size).pointer(1), above = CGPoint(x: shown.midX, y: shown.minY + 2)
        var state = picker("#800000")
        XCTAssertEqual(state.press(at: above, in: size, shownPointer: shown), "#ff0000")
        state = picker("#800000")
        _ = state.press(at: above, in: size)
        XCTAssertEqual(state.color.brightness, 128.0 / 255, accuracy: 0.0001)
        XCTAssertLessThan(state.color.saturation, 0.1)
    }

    func testOnlyADragKeepsAPointFromTheLeadingEdge() {
        var state = picker("#2481cc")
        _ = state.press(at: CGPoint(x: 0, y: 30), in: size)
        XCTAssertEqual(state.color.hue, 0)
        _ = state.drag(to: CGPoint(x: -900, y: -900), in: size)
        XCTAssertEqual([state.color.hue, state.color.saturation], [1.0 / 350, 1])
        _ = state.drag(to: CGPoint(x: CGFloat.infinity, y: 900), in: size)
        XCTAssertEqual([state.color.hue, state.color.saturation], [1, 0])
    }

    func testADragReportsOnlyChangesAndAReleaseAlwaysReports() {
        var state = picker("#ff0000")
        XCTAssertNil(state.drag(to: CGPoint(x: 70, y: 0), in: size))
        XCTAssertNil(state.release())
        XCTAssertEqual(state.press(at: CGPoint(x: 175, y: 41), in: size), "#80ffff")
        XCTAssertNil(state.drag(to: CGPoint(x: 175, y: 41), in: size))
        XCTAssertEqual(state.release(), "#80ffff")
        XCTAssertNil(state.release())
        _ = state.press(at: CGPoint(x: 175, y: 41), in: size)
        state.cancel()
        XCTAssertNil(state.drag(to: CGPoint(x: 70, y: 0), in: size))
        XCTAssertNil(state.release())
    }

    func testADragReportsAgainAfterTheScreenChangesTheColour() {
        var state = picker("#ff0000")
        let point = CGPoint(x: 175, y: 41), picked = state.press(at: point, in: size)
        state.show("#ffff00")
        XCTAssertEqual(state.color.hex, "#ffff00")
        XCTAssertEqual(state.drag(to: point, in: size), picked)
    }

    func testTheScreensEchoKeepsTheHueOfBlack() {
        var state = picker("#2481cc")
        let hue = state.color.hue
        _ = state.press(at: CGPoint(x: 100, y: 97), in: size)
        XCTAssertEqual(state.drag(to: CGPoint(x: 500, y: 97), in: size), "#000000")
        state.show("#000000")
        XCTAssertEqual(state.color.hue, hue)
        state.show(nil)
        state.show("not a colour")
        XCTAssertEqual(state.color.hue, hue)
        state.show("#ffffff")
        XCTAssertEqual(state.color, LoomHSV(hue: 0, saturation: 0, brightness: 1))
    }

    func testTheFirstColourIsReadEvenWhenItLooksTheSame() {
        var state = LoomColorPickerState()
        state.show("#ff0000") { _ in LoomHSV(hue: 1, saturation: 1, brightness: 1) }
        XCTAssertEqual(state.color.hue, 1)
        state.show("#ff0000") { _ in LoomHSV(hue: 0, saturation: 1, brightness: 1) }
        XCTAssertEqual(state.color.hue, 1)
    }
}
