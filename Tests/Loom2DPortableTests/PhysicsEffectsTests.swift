import Foundation
import LoomCore
import LoomGeometry
import LoomUI
import XCTest
@testable import Loom2D

final class PhysicsEffectsTests: XCTestCase {
    private final class FakeLetters: LoomPhysicsLetters {
        let frames: [CGRect]
        var transforms: [P2LetterTransform]
        var isActive = true
        var endCount = 0

        init(count: Int) {
            frames = (0..<count).map { CGRect(x: CGFloat($0) * 12, y: 0, width: 10, height: 16) }
            transforms = Array(repeating: P2LetterTransform(dx: 0, dy: 0, cos: 1, sin: 0), count: count)
        }

        func setTransform(_ index: Int, _ transform: P2LetterTransform) {
            transforms[index] = transform
        }

        func end() {
            guard isActive else { return }
            isActive = false
            endCount += 1
        }
    }

    private final class Host: PhysicsHost {
        override var usesPortableEffects: Bool { true }
        override var hasPhysicsWindow: Bool { true }
        override var physicsTheme: LoomTheme {
            LoomTheme(colors: [
                "red": LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1),
                "blue": LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1),
            ], isDark: false)
        }
        var madeLetters: [FakeLetters] = []

        override func tick(_ seconds: Double) { frames.deliver(at: now, ordered: true) }

        override func beginPhysicsLetters(_ element: Element) -> LoomPhysicsLetters? {
            let made = FakeLetters(count: max(0, element.style.text.filter { !$0.isWhitespace }.count))
            madeLetters.append(made)
            return made
        }
        override func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) { events.append(name) }
        override func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { update() }
    }

    func testParticleSamplePreservesRGBOrderAndFade() {
        let particles = P2Particles(limit: 4)
        particles.spawn(1, colors: [0x12AB34], random: { 0.5 }) { _ in (10, 20, 0, 0) }
        let full = particles.samples()[0]
        XCTAssertEqual(full.rgb, 0x12AB34)
        XCTAssertEqual(full.alpha, 1, accuracy: 1e-6)
        particles.step(particles[0].life - 0.3, gravity: .zero, floor: nil)
        let fading = particles.samples()[0]
        XCTAssertEqual(fading.rgb, 0x12AB34)
        XCTAssertEqual(fading.alpha, 0.5, accuracy: 1e-4)
    }

    func testPortableConfettiReproducibleLimitsAndSettleOnce() throws {
        let source = """
        import p2d
        state rests = 0
        on settle() { rests += 1 }
        Physics(gravity: [0, 1200]) {
            Rect().frame(width: 20, height: 20).opacity(0)
        }.frame(width: 320, height: 240).id("world")
        """
        let first = try Host(source, trust: .app)
        let second = try Host(source, trust: .app)
        let c1 = try XCTUnwrap(first.element(withId: "world"))
        let c2 = try XCTUnwrap(second.element(withId: "world"))
        first.physics.perform("p2d.burst", [.double(100), .double(100), .double(12), .double(600), .list([.string("red"), .string("blue")])])
        second.physics.perform("p2d.burst", [.double(100), .double(100), .double(12), .double(600), .list([.string("red"), .string("blue")])])
        let s1 = first.physics.particleSamples(in: c1)
        let s2 = second.physics.particleSamples(in: c2)
        XCTAssertEqual(s1, s2)
        XCTAssertTrue(s1.allSatisfy { $0.rgb == 0xFF0000 || $0.rgb == 0x0000FF })
        XCTAssertGreaterThan(first.pictureChanges, 0)

        first.run(5.0)
        XCTAssertEqual(first.physics.portableParticleCount, 0)
        XCTAssertFalse(first.physics.stats.running)
        XCTAssertTrue(first.frames.isEmpty)
        XCTAssertNil(first.frames.nextTick(after: first.now))
        XCTAssertEqual(first.events.filter { $0 == "settle" }.count, 1)
        let steps = first.physics.stats.steps
        first.run(0.5)
        XCTAssertEqual(first.physics.stats.steps, steps)
        XCTAssertEqual(first.events.filter { $0 == "settle" }.count, 1)

        var small = LoomEffectBudget.plugin
        small.particles = 5
        let capped = try Host(source, trust: .app, budget: small)
        capped.physics.perform("p2d.confetti", [.double(100)])
        XCTAssertEqual(capped.physics.portableParticleCount, 5)
    }

    func testPortableLettersActionsLifecycleAndSingleSettle() throws {
        let host = try Host("""
        import p2d
        state rests = 0
        on settle() { rests += 1 }
        Physics(gravity: [0, 1500]) {
            Text("Hi ya").letters().id("msg")
        }.frame(width: 320, height: 240).id("world")
        """)
        XCTAssertEqual(host.physics.activePortableLetterSets, 0)
        host.physics.perform("p2d.jump", [.string("msg")])
        XCTAssertEqual(host.physics.activePortableLetterSets, 1)
        XCTAssertEqual(host.physics.portableLetterBodies, 4)
        let letters = try XCTUnwrap(host.madeLetters.first)
        XCTAssertTrue(letters.isActive)

        host.run(0.1)
        XCTAssertTrue(letters.transforms.contains { $0.dx != 0 || $0.dy != 0 })
        host.physics.perform("p2d.push", [.string("msg"), .double(10), .double(-20)])
        host.physics.perform("p2d.velocity", [.string("msg"), .double(0), .double(-80)])
        host.physics.perform("p2d.spin", [.string("msg"), .double(90)])
        host.physics.perform("p2d.toss", [.string("msg")])
        host.physics.perform("p2d.wake", [])

        host.run(7.0)
        XCTAssertEqual(host.physics.activePortableLetterSets, 0)
        XCTAssertEqual(host.physics.portableLetterBodies, 0)
        XCTAssertFalse(letters.isActive)
        XCTAssertEqual(letters.endCount, 1)
        XCTAssertFalse(host.physics.stats.running)
        XCTAssertEqual(host.events.filter { $0 == "settle" }.count, 1)

        host.run(0.5)
        XCTAssertEqual(host.events.filter { $0 == "settle" }.count, 1)
    }
    func testParticleBudgetIsSharedAcrossContainers() throws {
        var budget = LoomEffectBudget.plugin
        budget.particles = 5
        budget.containers = 2
        let host = try Host("""
        VStack {
            Physics { Rect().frame(width: 10, height: 10) }.frame(width: 100, height: 100)
            Physics { Rect().frame(width: 10, height: 10) }.frame(width: 100, height: 100)
        }
        """, budget: budget)
        let worlds = host.physics.worlds
        XCTAssertEqual(worlds.count, 2)
        for world in worlds { world.performHere("p2d.confetti", [.int(5)]) }
        XCTAssertEqual(worlds.reduce(0) { $0 + $1.portableParticleCount }, 5)
    }

    func testPortableBoundedRunFreezesReleasesParticlesAndResumesOnUserAction() throws {
        let host = try Host("""
        import p2d
        on go() { }
        Physics(gravity: [0, 300], hz: 240, substeps: 8) {
            Rect().frame(width: 20, height: 20).offset(x: 100, y: 0).body(.dynamic).id("a")
        }.frame(width: 400, height: 6000).id("world")
        """, trust: .user, budget: .plugin)
        let world = try XCTUnwrap(host.element(withId: "world"))
        XCTAssertTrue(host.physics.stats.running)
        XCTAssertEqual(host.physics.stats.runs, 1)
        host.physics.perform("p2d.burst", [.double(100), .double(100), .double(10)])
        XCTAssertEqual(host.physics.portableParticleCount, 10)
        XCTAssertEqual(host.physics.particleSamples(in: world).count, 10)

        host.run(2.2, fps: 30)
        XCTAssertTrue(host.physics.stats.frozen)
        XCTAssertFalse(host.physics.stats.running)
        XCTAssertEqual(host.physics.portableParticleCount, 0)
        XCTAssertTrue(host.physics.particleSamples(in: world).isEmpty)

        host.physics.perform("p2d.burst", [.double(100), .double(100), .double(10)])
        XCTAssertEqual(host.physics.portableParticleCount, 0)
        XCTAssertGreaterThan(host.physics.stats.refusedRuns, 0)

        XCTAssertTrue(host.runtime.handle("go", directInput: true))
        host.physics.perform("p2d.burst", [.double(100), .double(100), .double(10)])
        XCTAssertEqual(host.physics.portableParticleCount, 10)
        XCTAssertTrue(host.physics.stats.running)
        XCTAssertFalse(host.physics.stats.frozen)
        XCTAssertEqual(host.physics.stats.runs, 2)

        let changesBeforeDetach = host.pictureChanges
        host.physics.detach()
        XCTAssertEqual(host.physics.portableParticleCount, 0)
        XCTAssertGreaterThan(host.pictureChanges, changesBeforeDetach)
    }

    func testPortableContinuousRunTracksFocusAndIdlePause() throws {
        var budget = LoomEffectBudget.pluginGame
        budget.continuous?.idleSeconds = 0.5
        let host = try Host("""
        import p2d
        on go() { }
        Physics(continuous: true, gravity: [0, 0], bounds: true) {
            Rect().frame(width: 20, height: 20).offset(x: 40, y: 190).body(.dynamic, fixedRotation: true).id("cow")
        }.frame(width: 400, height: 400)
        """, trust: .user, budget: budget)
        XCTAssertTrue(host.physics.config.continuous)
        host.physics.perform("p2d.velocity", [.string("cow"), .int(20), .int(0)])
        XCTAssertTrue(host.physics.stats.running)
        host.run(0.2, fps: 30)
        XCTAssertTrue(host.physics.stats.running)

        host.isPhysicsFocused = false
        host.physics.tick(1 / 30)
        XCTAssertFalse(host.physics.stats.running)
        XCTAssertEqual(host.physics.stats.pause, "focus")
        XCTAssertFalse(host.physics.stats.frozen)

        host.isPhysicsFocused = true
        host.physics.perform("p2d.velocity", [.string("cow"), .int(20), .int(0)])
        XCTAssertTrue(host.physics.stats.running)
        XCTAssertEqual(host.physics.stats.pause, "")

        host.run(0.6, fps: 30)
        XCTAssertFalse(host.physics.stats.running)
        XCTAssertEqual(host.physics.stats.pause, "idle")
        XCTAssertTrue(host.physics.stats.frozen)

        host.physics.perform("p2d.velocity", [.string("cow"), .int(20), .int(0)])
        XCTAssertFalse(host.physics.stats.running)
        XCTAssertTrue(host.runtime.handle("go", directInput: true))
        host.physics.perform("p2d.velocity", [.string("cow"), .int(20), .int(0)])
        XCTAssertTrue(host.physics.stats.running)
        XCTAssertEqual(host.physics.stats.pause, "")
    }
}
