import AppKit
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class GlassPullTests: LoomUITestCase {
    override func setUp() {
        super.setUp()
        hold(LoomControlTimeline.reducesMotion, { false }) { LoomControlTimeline.reducesMotion = $0 }
        hold(LoomMetalGlass.enabled, false) { LoomMetalGlass.enabled = $0 }
    }

    private func open(_ content: String) throws -> LoomView {
        let view = try loomView("ZStack(alignment: .topLeading) {\n\(content)\n}.frame(width: 400, height: 300)", width: 400, height: 300)
        keepWindow(view, style: [.titled])
        view.updateNow()
        return view
    }

    private func button(_ id: String, _ size: CGSize, at origin: CGPoint) -> String {
        """
        ZStack { Rect().fill(.accent).frame(width: 20, height: 20).id("\(id)Icon") }.frame(width: \(size.width), height: \(size.height))
            .glass(radius: \(size.height / 2), interactive: true).onTap { }.offset(x: \(origin.x), y: \(origin.y)).id("\(id)")
        """
    }

    private func sendPress(_ type: NSEvent.EventType, _ point: CGPoint, to view: LoomView) {
        send(type, to: view, CGPoint(x: point.x, y: view.isFlipped ? point.y : view.bounds.height - point.y), at: ProcessInfo.processInfo.systemUptime)
    }

    func testAPulledGlassAndItsIconMoveInOneLayer() throws {
        for size in [CGSize(width: 36, height: 36), CGSize(width: 40, height: 40), CGSize(width: 200, height: 40)] {
            let view = try open(button("glass", size, at: CGPoint(x: 100, y: 120)))
            let start = CGPoint(x: 106, y: 140), glass = try layer(view, "glass"), icon = try XCTUnwrap(view.element(id: "glassIcon")?.appKitLayer)
            XCTAssertTrue(sequence(first: icon, next: \.superlayer).contains { $0 === glass })
            sendPress(.leftMouseDown, start, to: view)
            let lift = try XCTUnwrap(glass.animation(forKey: LoomGlassTouch.key) as? CASpringAnimation)
            XCTAssertEqual([lift.mass, lift.stiffness, lift.damping], [1.36, 568, 39.7])
            for pull in [10.0, 30, 60, 120] {
                for (x, y) in [(pull, 0), (0, pull), (pull, pull), (-pull, 0)] {
                    sendPress(.leftMouseDragged, CGPoint(x: start.x + x, y: start.y + y), to: view)
                    let shown = glass.transform, rule = LoomGlassTouchPlan.stretch(size: size, tracking: true, delta: CGPoint(x: x, y: y))
                    XCTAssertEqual(Double(shown.m11), rule.scaleX, accuracy: 1e-6)
                    XCTAssertEqual(Double(shown.m22), rule.scaleY, accuracy: 1e-6)
                    XCTAssertEqual(Double(try XCTUnwrap(glass.pressTransform).m41), rule.tx, accuracy: 1e-6)
                    XCTAssertEqual(Double(try XCTUnwrap(glass.pressTransform).m42), rule.ty, accuracy: 1e-6)
                    XCTAssertNil(glass.animation(forKey: LoomGlassTouch.key))
                }
            }
            sendPress(.leftMouseUp, start, to: view)
            let release = try XCTUnwrap(glass.animation(forKey: LoomGlassTouch.key) as? CASpringAnimation)
            XCTAssertEqual([release.mass, release.stiffness, release.damping], [2, 460, 21.8])
        }
    }

    func testOnlyThePressedBlockOfAGroupMoves() throws {
        let blocks = ["title", "call", "strip"], size = CGSize(width: 60, height: 40)
        let content = blocks.enumerated().map { button($1, size, at: CGPoint(x: 20 + 80 * $0, y: 20)) }.joined(separator: "\n")
        for (index, pressed) in blocks.enumerated() {
            let view = try open("ZStack(alignment: .topLeading) {\n\(content)\n}.frame(width: 400, height: 300).glassGroup(spacing: 5)")
            let start = CGPoint(x: 50 + 80 * index, y: 40)
            sendPress(.leftMouseDown, start, to: view)
            sendPress(.leftMouseDragged, CGPoint(x: start.x + 20, y: start.y), to: view)
            XCTAssertEqual(try blocks.filter { try layer(view, $0).pressTransform != nil }, [pressed])
        }
    }

    func testReducedMotionKeepsTheGlassStill() throws {
        LoomControlTimeline.reducesMotion = { true }
        let view = try open(button("glass", CGSize(width: 40, height: 40), at: CGPoint(x: 100, y: 120)))
        let glass = try layer(view, "glass"), resting = glass.transform
        sendPress(.leftMouseDown, CGPoint(x: 120, y: 140), to: view)
        sendPress(.leftMouseDragged, CGPoint(x: 150, y: 140), to: view)
        XCTAssertTrue(CATransform3DEqualToTransform(glass.transform, resting))
        XCTAssertNil(glass.pressTransform)
        sendPress(.leftMouseUp, CGPoint(x: 150, y: 140), to: view)
        XCTAssertTrue(view.pressGlass(id: "glass", transform: CATransform3DMakeScale(1.1, 1.1, 1), motion: .immediate))
        XCTAssertTrue(CATransform3DEqualToTransform(glass.transform, resting))
    }

    func testTheLightOfAPressCoversOnlyThePressedLooks() throws {
        var pressed = MetalGlassLook()
        let resting = pressed
        pressed.interacting = true
        XCTAssertNil(MetalGlassLook.shared([]))
        XCTAssertNil(MetalGlassLook.shared([resting, resting])?.lit)
        XCTAssertNil(MetalGlassLook.shared([pressed, pressed])?.lit)
        XCTAssertEqual(MetalGlassLook.shared([resting, pressed, resting])?.lit, [1])
        XCTAssertEqual(MetalGlassLook.shared([resting, pressed, resting])?.look.interacting, true)
        XCTAssertEqual(MetalGlassLook.shared([resting, resting])?.look.interacting, false)
    }
}
