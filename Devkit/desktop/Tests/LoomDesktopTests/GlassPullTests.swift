@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class GlassPullTests: XCTestCase {
    private struct Shape: Equatable {
        var center: CGPoint
        var size: CGSize
        var stretch: CGSize
        var radius: Double
    }

    private let canvas = CGSize(width: 400, height: 300)
    private var time = 0.0
    private var program: [UInt8] = []
    private var icons: [String: CGRect] = [:]

    override func setUp() {
        super.setUp()
        hold(GlassSetting.requested, .gpui) { GlassSetting.requested = $0 }
        hold(GlassSetting.supported, { true }) { GlassSetting.supported = $0 }
        hold(GlassClock.override, { [unowned self] in time }) { GlassClock.override = $0 }
        hold(LoomStandardLibrary.reduceMotionOverride, nil) { LoomStandardLibrary.reduceMotionOverride = $0 }
    }

    private func screen(_ body: String, scale: Double = 1) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("ZStack(alignment: .topLeading) {\n\(body)\n}.frame(width: 400, height: 300)"), title: "", size: canvas, state: [:])
        screen.painter.glass.keyWindow = { true }
        screen.painter.glass.send = { [unowned self] in
            program = $0
            return true
        }
        screen.draw { [unowned self] name, canvas, rect in
            icons[name] = canvas.t.bounds(rect)
            return true
        }
        show(screen, at: 0, scale: scale)
        return screen
    }

    private func show(_ screen: Screen, at next: Double, scale: Double = 1) {
        time = next
        screen.frame(canvas, scale: scale, time: next)
    }

    private func button(_ size: CGSize, at origin: CGPoint, icon: String = "icon") -> String {
        """
        ZStack { Image("\(icon)").frame(width: 20, height: 20) }.frame(width: \(size.width), height: \(size.height))
            .glass(radius: \(size.height / 2), interactive: true).onTap { emit("tap") }.offset(x: \(origin.x), y: \(origin.y))
        """
    }

    private var uniforms: [[Float]] {
        func float(_ at: Int) -> Float { Float(bitPattern: (0..<4).reduce(UInt32(0)) { $0 | UInt32(program[at + $1]) << UInt32($1 * 8) }) }
        let count = MetalGlassUniforms.count, last = program.count - count * 4
        guard last >= 0 else { return [] }
        return (0...last).compactMap { start in
            guard program[start + MetalGlassUniforms.canvas_size * 4 + 3] == 0x43, float(start + MetalGlassUniforms.canvas_size * 4) == Float(canvas.width), float(start + MetalGlassUniforms.canvas_size * 4 + 4) == Float(canvas.height) else { return nil }
            guard (1...8).contains(float(start + MetalGlassUniforms.element_count * 4)), float(start + (MetalGlassUniforms.elements + 6) * 4) == 4 else { return nil }
            return (0..<count).map { float(start + $0 * 4) }
        }
    }

    private func shapes(_ u: [Float]) -> [Shape] {
        (0..<Int(u[MetalGlassUniforms.element_count])).map { index in
            let e = u[(MetalGlassUniforms.elements + index * MetalGlassUniforms.elementStride)...].prefix(12).map(Double.init)
            let stretch = CGSize(width: e[2] > 0 ? e[2] : 1, height: e[3] > 0 ? e[3] : 1)
            return Shape(center: CGPoint(x: e[0], y: e[1]), size: CGSize(width: e[4] * 2 * Double(stretch.width), height: e[5] * 2 * Double(stretch.height)), stretch: stretch, radius: e[10])
        }
    }

    func testAReleasedGlassAsksForNoFramesOnceItStandsStill() throws {
        let screen = try screen(button(CGSize(width: 40, height: 40), at: CGPoint(x: 100, y: 120))), p = CGPoint(x: 120, y: 140)
        let rest = try XCTUnwrap(icons["icon"])
        screen.down(p, button: 0, clicks: 1, modifiers: 0)
        show(screen, at: 1)
        screen.up(p, button: 0, clicks: 1, modifiers: 0)
        var frames: [CGRect] = []
        repeat {
            show(screen, at: 1 + Double(frames.count) / 60)
            frames.append(try XCTUnwrap(icons["icon"]))
        } while screen.painter.wake != nil && frames.count < 200
        XCTAssertEqual(frames.last, rest)
        XCTAssertEqual(frames[frames.count - 2].minX, rest.minX, accuracy: 0.03)
        XCTAssertTrue((30..<60).contains(frames.count), "\(frames.count)")
    }

    func testAPulledGlassAndItsIconStandWhereTheMacPutsThem() throws {
        for size in [CGSize(width: 36, height: 36), CGSize(width: 40, height: 40), CGSize(width: 200, height: 40)] {
            for scale in [1.0, 2] {
                let screen = try screen(button(size, at: CGPoint(x: 100, y: 120)), scale: scale)
                let start = CGPoint(x: 106, y: 140), center = CGPoint(x: 100 + size.width / 2, y: 120 + size.height / 2)
                screen.down(start, button: 0, clicks: 1, modifiers: 0)
                var next = 2.0
                for pull in [0.0, 10, 30, 60, 120] {
                    for (x, y) in [(pull, 0), (0, pull), (pull, pull), (-pull, 0)] {
                        let note = "\(size) at \(scale): \(x), \(y)"
                        if pull > 0 { screen.move(CGPoint(x: start.x + x, y: start.y + y), held: true) }
                        show(screen, at: next, scale: scale)
                        next += 0.1
                        let mac = LoomGlassTouchPlan.stretch(size: size, tracking: true, delta: CGPoint(x: x, y: y))
                        let icon = try XCTUnwrap(icons["icon"], note)
                        XCTAssertEqual(icon.midX, center.x + mac.tx, accuracy: 0.01, note)
                        XCTAssertEqual(icon.midY, center.y + mac.ty, accuracy: 0.01, note)
                        XCTAssertEqual(icon.width, 20 * mac.scaleX, accuracy: 0.01, note)
                        XCTAssertEqual(icon.height, 20 * mac.scaleY, accuracy: 0.01, note)
                        let glass = try XCTUnwrap(uniforms.first.map(shapes)?.first, note)
                        XCTAssertEqual(glass.center.x, center.x + mac.tx, accuracy: 0.01, note)
                        XCTAssertEqual(glass.center.y, center.y + mac.ty, accuracy: 0.01, note)
                        XCTAssertEqual(glass.size.width, size.width * mac.scaleX, accuracy: 0.01, note)
                        XCTAssertEqual(glass.size.height, size.height * mac.scaleY, accuracy: 0.01, note)
                        XCTAssertEqual(glass.stretch.width / glass.stretch.height, mac.scaleX / mac.scaleY, accuracy: 0.001, note)
                        XCTAssertEqual(glass.radius * Double(glass.stretch.height), size.height / 2 * mac.scaleY, accuracy: 0.01, note)
                    }
                }
                screen.up(start, button: 0, clicks: 1, modifiers: 0)
                show(screen, at: next, scale: scale)
                show(screen, at: next + 8, scale: scale)
                XCTAssertEqual(try XCTUnwrap(icons["icon"]).width, 20, accuracy: 0.001)
            }
        }
    }

    private func spring(_ mass: Double, _ stiffness: Double, _ damping: Double, at t: Double) -> Double {
        let decay = damping / (2 * mass), speed = (stiffness / mass - decay * decay).squareRoot()
        return 1 - exp(-decay * t) * (cos(speed * t) + decay / speed * sin(speed * t))
    }

    func testThePressAndTheReleaseMoveWithTheSpringsOfTheMac() throws {
        let screen = try screen(button(CGSize(width: 40, height: 40), at: CGPoint(x: 100, y: 120)))
        screen.down(CGPoint(x: 120, y: 140), button: 0, clicks: 1, modifiers: 0)
        for t in [0.02, 0.05, 0.1, 0.15, 0.3] {
            show(screen, at: t)
            XCTAssertEqual(try XCTUnwrap(icons["icon"]).width, 20 * (1 + 0.1 * spring(1.36, 568, 39.7, at: t)), accuracy: 0.002, "press \(t)")
        }
        show(screen, at: 3)
        screen.move(CGPoint(x: 180, y: 140), held: true)
        show(screen, at: 3)
        let pulled = try XCTUnwrap(icons["icon"]), mac = LoomGlassTouchPlan.stretch(size: CGSize(width: 40, height: 40), tracking: true, delta: CGPoint(x: 60, y: 0))
        XCTAssertEqual(pulled.width, 20 * mac.scaleX, accuracy: 0.001)
        screen.up(CGPoint(x: 180, y: 140), button: 0, clicks: 1, modifiers: 0)
        for t in [0.02, 0.05, 0.1, 0.2, 0.4] {
            show(screen, at: 3 + t)
            let left = 1 - spring(2, 460, 21.8, at: t), icon = try XCTUnwrap(icons["icon"])
            XCTAssertEqual(icon.width, 20 * (1 + (mac.scaleX - 1) * left), accuracy: 0.002, "release \(t)")
            XCTAssertEqual(icon.midX, 120 + mac.tx * left, accuracy: 0.002, "release \(t)")
        }
    }

    func testOnlyThePressedBlockOfAGroupLightsUpAndStretches() throws {
        let blocks = [CGPoint(x: 20, y: 20), CGPoint(x: 100, y: 20), CGPoint(x: 180, y: 20)]
        let body = blocks.enumerated().map { button(CGSize(width: 60, height: 40), at: $1, icon: "icon\($0)") }.joined(separator: "\n")
        for pressed in blocks.indices {
            let screen = try screen("ZStack(alignment: .topLeading) {\n\(body)\n}.frame(width: 400, height: 300).glassGroup(spacing: 5)")
            let resting = icons
            XCTAssertEqual(uniforms.map { shapes($0).count }.filter { $0 != 3 }, [])
            screen.down(CGPoint(x: blocks[pressed].x + 30, y: 40), button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: blocks[pressed].x + 50, y: 40), held: true)
            show(screen, at: 2)
            let lit = uniforms.map(shapes).filter { $0.count != 3 }
            XCTAssertEqual(lit.map(\.count), [1], "block \(pressed)")
            let x = Double(blocks[pressed].x) + 30 + LoomGlassTouchPlan.stretch(size: CGSize(width: 60, height: 40), tracking: true, delta: CGPoint(x: 20, y: 0)).tx
            XCTAssertEqual(try XCTUnwrap(lit.first?.first).center.x, x, accuracy: 0.01)
            for index in blocks.indices { XCTAssertEqual(icons["icon\(index)"] == resting["icon\(index)"], index != pressed, "block \(index), pressed \(pressed)") }
        }
    }

    func testAFlatPanelFollowsThePointerWithoutGlass() throws {
        GlassSetting.requested = .flat
        let screen = try screen(button(CGSize(width: 40, height: 40), at: CGPoint(x: 100, y: 120)))
        screen.down(CGPoint(x: 120, y: 140), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 150, y: 140), held: true)
        show(screen, at: 2)
        let mac = LoomGlassTouchPlan.stretch(size: CGSize(width: 40, height: 40), tracking: true, delta: CGPoint(x: 30, y: 0))
        XCTAssertEqual(try XCTUnwrap(icons["icon"]).width, 20 * mac.scaleX, accuracy: 0.001)
        XCTAssertEqual(try XCTUnwrap(icons["icon"]).midX, 120 + mac.tx, accuracy: 0.001)
        XCTAssertTrue(screen.painter.swells.isEmpty)
    }

    func testReducedMotionKeepsTheGlassStill() throws {
        for backend in [GlassBackend.gpui, .flat] {
            GlassSetting.requested = backend
            let screen = try screen(button(CGSize(width: 40, height: 40), at: CGPoint(x: 100, y: 120)))
            let resting = icons
            LoomStandardLibrary.reduceMotionOverride = true
            show(screen, at: 0)
            screen.down(CGPoint(x: 120, y: 140), button: 0, clicks: 1, modifiers: 0)
            screen.move(CGPoint(x: 150, y: 140), held: true)
            show(screen, at: 2)
            XCTAssertEqual(icons, resting)
            XCTAssertTrue(screen.painter.externalGlassPresses.isEmpty)
        }
    }

    func testAPullEndsWhenTheReleaseIsLost() throws {
        let screen = try screen(button(CGSize(width: 40, height: 40), at: CGPoint(x: 100, y: 120)))
        let resting = icons
        screen.down(CGPoint(x: 120, y: 140), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 160, y: 140), held: true)
        show(screen, at: 1)
        XCTAssertNotEqual(icons, resting)
        screen.move(CGPoint(x: 160, y: 140), held: false)
        show(screen, at: 1)
        show(screen, at: 8)
        XCTAssertEqual(icons, resting)
        XCTAssertTrue(screen.painter.externalGlassPresses.isEmpty)
    }
}
