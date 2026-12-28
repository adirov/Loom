#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedGlassPressTests: DesktopStageTestCase {
    private let size = CGSize(width: 240, height: 120)
    private typealias Step = (wait: Double, act: (LoomView, Screen) -> Void)
    private typealias Shot = (pixels: [UInt8], frame: CGRect?)

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(GlassSetting.systemReducesTransparency, true) { GlassSetting.systemReducesTransparency = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
    }

    private func shots(_ body: String, _ steps: [Step], rust: Bool) throws -> [Shot] {
        RustHostedPage.isOn = rust
        let document = try LoomCompiler.compile("""
        state replaced = false
        ZStack(alignment: .topLeading) { \(body) }.fillWidth().fillHeight().background("#ffffff")
        """)
        let view = LoomView(document: document, frame: CGRect(origin: .zero, size: size), trust: .app)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 0 }
        var time = 1.0
        let previous = GlassClock.override
        defer { GlassClock.override = previous }
        GlassClock.override = { time }
        func shot() throws -> Shot {
            let data = try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: time) })
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            let pixels = try capturedPixels(data, byteCount: Int(size.width * size.height) * 4) { read in
                _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
            }
            return (pixels, view.hostedGlassFrame(id: "pane"))
        }
        var result = [try shot()]
        for step in steps {
            step.act(view, screen)
            time += step.wait
            result.append(try shot())
        }
        return result
    }

    private func compare(_ body: String, _ steps: [Step], line: UInt = #line) throws -> [Shot] {
        let swift = try shots(body, steps, rust: false), rust = try shots(body, steps, rust: true)
        for (at, pair) in zip(swift, rust).enumerated() {
            XCTAssertEqual(pair.0.frame, pair.1.frame, "frame \(at)", line: line)
            let most = zip(pair.0.pixels, pair.1.pixels).map { abs(Int($0) - Int($1)) }.max() ?? 255
            XCTAssertLessThanOrEqual(most, 3, "picture \(at)", line: line)
        }
        return swift
    }

    private func press(_ ids: [String], _ motion: LoomGlassPressMotion, _ wait: Double) -> Step {
        (wait, { view, _ in
            let stretch = motion == .immediate ? CGPoint(x: 60, y: -20) : .zero
            let pose = LoomView.glassPressTransform(size: CGSize(width: 40, height: 40), stretch: stretch)
            for id in ids { XCTAssertTrue(view.pressGlass(id: id, transform: motion == .liftOff ? nil : pose, motion: motion), id) }
        })
    }

    func testTheAppLiftsAndDragsAPaneAndItsSeparateIconThenLetsGo() throws {
        let both = ["pane", "icon"]
        let pictures = try compare("""
        ZStack { Rect().fill("#c02020").frame(width: 16, height: 16) }
            .frame(width: 64, height: 40).glass(radius: 0, interactive: true, tint: "#2060c0", customTint: true, shadow: false, border: false)
            .anchor(x: 0.25, y: 1).offset(x: 24, y: 36).id("pane")
        Rect().fill("#208040").frame(width: 24, height: 20).offset(x: 112, y: 46).id("icon")
        Rect().fill("#404040").frame(width: 24, height: 20).offset(x: 170, y: 46)
        """, [
            press(both, .liftOn, 0.06), (0.9, { _, _ in }), press(both, .immediate, 0),
            press(both, .liftOff, 0.06), (2, { _, _ in })
        ])
        let resting = try XCTUnwrap(pictures.first?.frame)
        XCTAssertGreaterThan(try XCTUnwrap(pictures[1].frame).width, resting.width)
        XCTAssertEqual(try XCTUnwrap(pictures[2].frame).width, resting.width * 1.1, accuracy: 0.001)
        XCTAssertGreaterThan(try XCTUnwrap(pictures[3].frame).midX, resting.midX)
        XCTAssertFalse(pictures[4].pixels == pictures[0].pixels)
        XCTAssertTrue(pictures[5].pixels == pictures[0].pixels)
    }

    func testMovingWithoutTheButtonReleasesAnOutsidePress() throws {
        let pictures = try compare("""
        Rect().fill("#ffffff").frame(width: 40, height: 40).id("attach").onTap { }
        Rect().fill("#208040").frame(width: 24, height: 20).offset(x: 112, y: 46).id("icon")
        """, [
            (0.9, { view, screen in
                view.externalGlassPress = { [weak view] button, pose, motion in
                    button.style.id == "attach" && view?.pressGlass(id: "icon", transform: pose, motion: motion) == true
                }
                screen.down(CGPoint(x: 20, y: 20), button: 0, clicks: 1, modifiers: 0)
            }),
            (2, { _, screen in screen.move(CGPoint(x: 20, y: 20), held: false) })
        ])
        XCTAssertFalse(pictures[0].pixels == pictures[1].pixels)
        XCTAssertTrue(pictures[0].pixels == pictures[2].pixels)
    }

    func testCancellingAndReplacingAViewClearOnlyItsPress() throws {
        let pictures = try compare("""
        if replaced {
            Rect().fill("#c02020").frame(width: 40, height: 40).id("button")
        } else {
            Rect().fill("#c02020").frame(width: 40, height: 40).id("button")
        }
        for i in [7, 42] key i {
            Rect().fill("#208040").frame(width: 24, height: 20).offset(x: 112, y: 46).opacity(i == 7 ? 0 : 1).id("icon")
        }
        """, [
            press(["icon"], .immediate, 0.01), press(["icon", "button"], .immediate, 0.01),
            (0.01, { _, screen in screen.runtime.set("replaced", .bool(true)) }),
            (0.01, { _, screen in screen.settlePress() })
        ])
        XCTAssertFalse(pictures[0].pixels == pictures[1].pixels)
        XCTAssertFalse(pictures[1].pixels == pictures[2].pixels)
        XCTAssertTrue(pictures[1].pixels == pictures[3].pixels)
        XCTAssertTrue(pictures[0].pixels == pictures[4].pixels)
    }
}
#endif
