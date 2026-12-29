@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class MediaDustTests: ScreenTestCase {
    func testMediaDustSurvivesAStyleUpdateOnALeaf() throws {
        let size = CGSize(width: 120, height: 80)
        let screen = try make("""
        state shown = false
        Rect().fill("#446688").frame(width: 120, height: 80).cornerRadius(12).clip()
            .particles(style: "spoiler", revealed: shown)
            .onTap { shown = true }
        """, size: size, held: true)
        screen.painter.isActive = { true }
        screen.frame(size, scale: 1, time: 0)
        let point = CGPoint(x: 60, y: 40)
        XCTAssertNotNil(screen.hit(point) { $0.style.onTap != nil })
        let dust = try XCTUnwrap(screen.hostedPage?.particleLayer)
        screen.click(point)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.hostedPage?.particleLayer, dust)
        XCTAssertEqual(screen.hostedPage?.nextWake, 1.0 / 60)
        screen.frame(size, scale: 1, time: 0.15)
        XCTAssertEqual(screen.hostedPage?.nextWake, 1.0 / 60)
        screen.frame(size, scale: 1, time: 0.31)
        XCTAssertNil(screen.hostedPage?.nextWake)
    }

    func testModifierUsesTheEmitterWithoutReplacingTheHostImage() throws {
        for view in ["Rect().fill(\"#222222\")", "Image(\"photo\")"] {
            let size = CGSize(width: 120, height: 80)
            let screen = try make("""
            \(view).frame(width: 120, height: 80)
                .particles(birthRate: 60, lifetime: 1, velocity: 40, emissionRange: 180, color: "#ffcc00", size: 6)
            """, size: size)
            screen.painter.isActive = { true }
            screen.frame(size, scale: 1, time: 0)
            let page = try XCTUnwrap(screen.hostedPage)
            let particles = try XCTUnwrap(page.particles())
            XCTAssertEqual(particles.names, [""])
            XCTAssertEqual(particles.sides, [6])
            XCTAssertEqual(particles.sparks.first?.x, 60)
            XCTAssertEqual(particles.sparks.first?.y, 40)
            screen.frame(size, scale: 1, time: 0.5)
            let before = try XCTUnwrap(page.particles()).sparks
            XCTAssertEqual(before.count, 31)
            screen.painter.glass.keyWindow = { false }
            screen.painter.isActive = { false }
            screen.frame(size, scale: 1, time: 1)
            XCTAssertEqual(try XCTUnwrap(page.particles()).sparks, before)
            screen.painter.isActive = { true }
            screen.frame(size, scale: 1, time: 5)
            XCTAssertEqual(try XCTUnwrap(page.particles()).sparks, before)
        }
    }

    func testInitialRevealAndReversal() {
        let dust = MediaDust()
        XCTAssertEqual(dust.update(revealed: true, at: 0), 0)
        XCTAssertFalse(dust.fading)
        XCTAssertEqual(dust.update(revealed: false, at: 1), 0)
        XCTAssertEqual(dust.update(revealed: true, at: 1.2), 0.5, accuracy: 1e-6)
        XCTAssertEqual(dust.update(revealed: true, at: 1.35), 0.25, accuracy: 1e-6)
        XCTAssertEqual(dust.update(revealed: true, at: 1.51), 0)
        XCTAssertFalse(dust.fading)
        XCTAssertEqual(dust.update(revealed: false, at: 2), 0)
        XCTAssertEqual(dust.update(revealed: false, at: 2.41), 1)
    }

    func testDustMovesWithoutThePageAndGoesOnFromTheSamePictureWhenTheWindowIsActiveAgain() throws {
        let views = ["true", "false"].map { "Rect().frame(width: 120, height: 80).particles(style: \"spoiler\", stationary: \($0), revealed: false)" }
        for view in views + ["Text { Span(\"Hidden words\").spoiler() }.font(24)"] {
            let stage = try PaintStage(view), empty = try PaintStage("Rect()"), before = try PaintStage(view).shot(1, 1.5)
            hold(RenderWindows.parts, [:]) { RenderWindows.parts = $0 }
            XCTAssertNotEqual(try stage.shot(1), before, view)
            XCTAssertEqual([stage.painter.wake, stage.painter.paced], [nil, nil], "\(view) moves without the page")
            let step = try XCTUnwrap(RenderWindows.parts.values.first?.max { $0.key < $1.key }?.value)
            XCTAssertEqual(try paintedData(stage.size) { _ in _ = (empty.frame(1), XCTAssertEqual(step(0.5), Dust.frame)) }, before, view)
            stage.painter.isActive = { false }
            XCTAssertNil(stage.frame(2), view)
            XCTAssertEqual(try stage.shot(4), before, view)
            stage.painter.isActive = { true }
            XCTAssertEqual(try stage.shot(10), before, view)
            XCTAssertNotEqual(try stage.shot(10.25), before, view)
        }
    }

    func testMovingDustUsesTheMarginAndSkipsRoundedHoles() {
        let bounds = CGRect(x: 0, y: 0, width: 120, height: 80)
        let hole = MediaDust.Hole(rect: bounds, radii: Radii(20))
        XCTAssertFalse(hole.contains(CGPoint(x: 1, y: 1)))
        XCTAssertTrue(hole.contains(CGPoint(x: 60, y: 40)))
        func sample(_ time: Double, _ stationary: Bool, _ limit: Int?, _ holes: [MediaDust.Hole]) -> [CGRect] {
            var result: [CGRect] = []
            MediaDust().draw(bounds, stationary: stationary, time: time, limit: limit, holes: holes) { x, y, side, _ in
                let rect = CGRect(x: x, y: y, width: side, height: side)
                if MediaDustLayout(bounds, moving: !stationary).frame.contains(rect) { result.append(rect) }
            }
            return result
        }
        let all = sample(1, false, nil, [])
        XCTAssertFalse(all.isEmpty)
        XCTAssertEqual(all, sample(1, false, nil, []))
        XCTAssertNotEqual(all, sample(1.1, false, nil, []))
        XCTAssertTrue(all.contains { !bounds.contains($0) })
        XCTAssertTrue(all.allSatisfy { bounds.insetBy(dx: -20, dy: -20).contains($0) })
        XCTAssertEqual(sample(1, false, nil, [hole]), all.filter { !hole.contains(CGPoint(x: $0.midX, y: $0.midY)) })
        XCTAssertLessThanOrEqual(sample(1, false, 300, []).count, 300)
        XCTAssertTrue(sample(1, true, nil, []).allSatisfy { bounds.contains($0) })
    }
}
