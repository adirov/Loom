import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class BoundedEmitterTests: XCTestCase {
    let source = """
    state shown = true
    on go() { }
    ZStack {
        if shown {
            Particles(birthRate: 2000, lifetime: 6, lifetimeRange: 4, velocity: 80, duration: 5).frame(width: 100, height: 100).id("fx")
        }
    }
    """

    func render(budget: LoomEffectBudget?) throws -> (LoomView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .user, rendersInitially: false)
        view.effectBudget = budget
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func emitter(_ view: LoomView) throws -> CAEmitterLayer {
        let layer = try XCTUnwrap(view.element(id: "fx")?.renderObject as? LoomLayer)
        return try XCTUnwrap(layer.surface?.emitter)
    }

    func testPluginEmittersFireOnceWithinTheirCaps() throws {
        let (view, window) = try render(budget: .plugin)
        let fx = try emitter(view)
        let budget = LoomEffectBudget.plugin
        XCTAssertEqual(fx.birthRate, 0, "the emitter rests after its burst")
        let burst = try XCTUnwrap(fx.animation(forKey: LoomPipelineHost.burstKey))
        XCTAssertEqual(burst.duration, budget.emitterSeconds, accuracy: 0.001)
        let cells = try XCTUnwrap(fx.emitterCells)
        for cell in cells { XCTAssertLessThanOrEqual(cell.lifetime + cell.lifetimeRange, Float(budget.emitterLifetime) + 0.001) }
        let emitted = cells.reduce(Float(0)) { $0 + $1.birthRate * Float(budget.emitterSeconds) }
        XCTAssertLessThanOrEqual(emitted, budget.emitterParticles + 0.5)
        _ = window
    }

    func testAPluginEmitterRefiresOnlyAfterAUserAction() throws {
        let (view, window) = try render(budget: .plugin)
        func toggle() throws -> CAEmitterLayer {
            set(view, "shown", .bool(false))
            set(view, "shown", .bool(true))
            return try emitter(view)
        }
        for _ in 0..<(LoomEffectBudget.plugin.emitters - 1) { XCTAssertNotNil(try toggle().animation(forKey: LoomPipelineHost.burstKey)) }
        let refused = try toggle()
        XCTAssertNil(refused.animation(forKey: LoomPipelineHost.burstKey), "a timer can't keep an emitter going")
        XCTAssertEqual(refused.birthRate, 0)
        XCTAssertTrue(view.handle("go", directInput: true))
        XCTAssertNotNil(try toggle().animation(forKey: LoomPipelineHost.burstKey), "a click or key fires the next burst")
        _ = window
    }

    func testDurationMakesAnyEmitterOneShot() throws {
        let (view, window) = try render(budget: nil)
        let fx = try emitter(view)
        XCTAssertEqual(fx.birthRate, 0)
        XCTAssertEqual(try XCTUnwrap(fx.animation(forKey: LoomPipelineHost.burstKey)).duration, 5, accuracy: 0.001)
        _ = window
    }
}
