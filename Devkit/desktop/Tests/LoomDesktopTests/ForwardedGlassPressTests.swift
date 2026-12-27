@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class ForwardedGlassPressTests: DesktopStageTestCase {
    func testForwardedPressesOnGroupedGlass() throws {
        try checkForwardedPresses(grouped: true)
    }

    func testForwardedPressesOnStandaloneGlass() throws {
        try checkForwardedPresses(grouped: false)
    }

    func testForwardedPressInATransformedGroup() throws {
        try checkForwardedPresses(grouped: true, transformed: true)
    }

    private func checkForwardedPresses(grouped: Bool, transformed: Bool = false) throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        let size = CGSize(width: 240, height: 120)
        let window = LoomViewWindow(size: size)
        let anchor = transformed ? ".anchor(x: 0.25, y: 1)" : ""
        let parent = transformed ? ".scale(1.25).offset(x: 7, y: -4)" : ""
        let source = """
        state generation = 0
        ZStack {
            HStack(spacing: 48) {
                if generation == 0 {
                    ZStack { Image("targetFace").frame(width: 32, height: 20) }
                        .frame(width: 64, height: 44).glass(interactive: true)\(anchor).id("target")
                } else if generation == 2 {
                    ZStack { Image("targetFace").frame(width: 32, height: 20).id("newFace") }
                        .frame(width: 64, height: 44).glass(interactive: true)\(anchor).id("target")
                } else {
                    Spacer().frame(width: 64, height: 44)
                }
                ZStack { Image("otherFace").frame(width: 32, height: 20) }
                    .frame(width: 64, height: 44).glass(interactive: true).id("other")
            }\(grouped ? ".glassGroup(spacing: 4)" : "")\(parent)
        }.fillWidth().fillHeight()
        """
        let document = try LoomCompiler.compile(source)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let view = LoomView(document: document, context: context,
                            frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let stage = try DesktopStage(window, title: "Forwarded glass press")
        let screen = stage.embed()
        let surface = try XCTUnwrap(view.surface as? Screen)
        screen.clock.uptime = { 1 }
        surface.clock.uptime = { 1 }
        let origin = LoomHostClock.now
        var time = 0.0
        LoomHostMotion.now = { origin + time }
        hold(GlassClock.override, { time }) { GlassClock.override = $0 }
        var painted: [String: CGRect] = [:]
        surface.draw { name, canvas, rect in
            painted[name] = canvas.t.bounds(rect)
            return true
        }

        func checkFrame(_ id: String, at time: Double, line: UInt) throws -> CGRect {
            let face = try XCTUnwrap(painted["\(id)Face"], line: line)
            let frame = try XCTUnwrap(view.hostedGlassFrame(id: id), line: line)
            XCTAssertEqual(frame.midX, face.midX, accuracy: 0.001, "\(id) at \(time)", line: line)
            XCTAssertEqual(frame.midY, face.midY, accuracy: 0.001, "\(id) at \(time)", line: line)
            XCTAssertEqual(frame.width, face.width * 64 / 32, accuracy: 0.001, "\(id) at \(time)", line: line)
            XCTAssertEqual(frame.height, face.height * 44 / 20, accuracy: 0.001, "\(id) at \(time)", line: line)
            return face
        }

        func draw(at seconds: Double, line: UInt = #line) throws -> CGRect {
            time = seconds
            painted.removeAll()
            screen.frame(size, scale: 1, time: seconds)
            _ = try checkFrame("other", at: seconds, line: line)
            return try checkFrame("target", at: seconds, line: line)
        }

        _ = try draw(at: 0)
        let resting = try draw(at: 0)
        let other = try XCTUnwrap(painted["otherFace"])
        XCTAssertEqual(resting.size, transformed ? CGSize(width: 40, height: 25) : CGSize(width: 32, height: 20))
        XCTAssertGreaterThan(other.minX, resting.maxX)
        let glass = try XCTUnwrap(view.element(id: "target"))
        let glassSize = glass.frame.size
        let lift = LoomView.glassPressTransform(size: glassSize, stretch: .zero)
        XCTAssertFalse(view.pressGlass(id: "missing", transform: lift, motion: .liftOn))
        XCTAssertEqual(try draw(at: 0.1), resting)
        XCTAssertEqual(painted["otherFace"], other)

        XCTAssertTrue(view.pressGlass(id: "target", transform: lift, motion: .liftOn))
        _ = try draw(at: 0.1)
        let rising = try draw(at: 0.13)
        XCTAssertGreaterThan(rising.width, resting.width)
        let shown = try XCTUnwrap(view.hostedGlassFrame(id: "target"))
        time = 0.3
        XCTAssertEqual(view.hostedGlassFrame(id: "target"), shown)
        let lifted = try draw(at: 1.1)
        XCTAssertNotEqual(rising, lifted)
        XCTAssertGreaterThan(lifted.width, resting.width)
        XCTAssertGreaterThan(lifted.height, resting.height)
        XCTAssertEqual(painted["otherFace"], other)

        let drag = LoomView.glassPressTransform(size: glassSize, stretch: CGPoint(x: 72, y: 0))
        XCTAssertTrue(view.pressGlass(id: "target", transform: drag, motion: .immediate))
        let immediate = try XCTUnwrap(view.hostedGlassFrame(id: "target"))
        let dragged = try draw(at: 1.1)
        XCTAssertEqual(view.hostedGlassFrame(id: "target"), immediate)
        XCTAssertEqual(view.rect(of: glass).midX, resting.midX, accuracy: 0.001)
        XCTAssertGreaterThan(dragged.midX, lifted.midX)
        XCTAssertEqual(painted["otherFace"], other)

        XCTAssertTrue(view.pressGlass(id: "target", transform: nil, motion: .liftOff))
        _ = try draw(at: 1.1)
        _ = try draw(at: 1.14)
        XCTAssertEqual(try draw(at: 2.7), resting)
        XCTAssertEqual(painted["otherFace"], other)

        XCTAssertTrue(view.pressGlass(id: "target", transform: drag, motion: .immediate))
        XCTAssertGreaterThan(try draw(at: 3).midX, resting.midX)
        view.publish("generation", .int(1))
        view.updateNow()
        painted.removeAll()
        screen.frame(size, scale: 1, time: 3)
        XCTAssertNil(painted["targetFace"])
        XCTAssertNil(view.hostedGlassFrame(id: "target"))
        XCTAssertFalse(view.pressGlass(id: "target", transform: nil, motion: .liftOff))
        view.publish("generation", .int(2))
        view.updateNow()
        XCTAssertEqual(try draw(at: 3), resting)
        XCTAssertFalse(try XCTUnwrap(view.element(id: "target")) === glass)

        XCTAssertTrue(view.pressGlass(id: "target", transform: drag, motion: .immediate))
        XCTAssertGreaterThan(try draw(at: 3.3).midX, resting.midX)
        let replacement = try LoomCompiler.compile(source.replacingOccurrences(of: "newFace", with: "replacementFace"))
        view.update(context: context, document: replacement)
        let newSurface = try XCTUnwrap(view.surface as? Screen)
        XCTAssertFalse(newSurface === surface)
        newSurface.clock.uptime = { 1 }
        newSurface.draw { name, canvas, rect in
            painted[name] = canvas.t.bounds(rect)
            return true
        }
        XCTAssertEqual(try draw(at: 3.6), resting)
        painted.removeAll()
        surface.frame(size, scale: 1, time: 3.6)
        XCTAssertEqual(painted["targetFace"], resting)

    }
}
