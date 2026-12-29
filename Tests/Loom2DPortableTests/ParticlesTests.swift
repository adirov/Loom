import Foundation
import XCTest
@testable import Loom2D

final class ParticlesTests: XCTestCase {
    func testSpawnHonorsTheLimitAndCountsRandomCalls() {
        let particles = P2Particles(limit: 5)
        XCTAssertEqual(particles.count, 0)
        XCTAssertEqual(particles.limit, 5)

        var randomCalls = 0
        let random: () -> Float = {
            randomCalls += 1
            return 0.25
        }
        particles.spawn(3, colors: [0xFF0000], random: random) { i in (Float(i) * 10, Float(i) * 20, Float(i), -Float(i)) }
        XCTAssertEqual(particles.count, 3)
        XCTAssertEqual(randomCalls, 24)

        particles.spawn(4, colors: [0x00FF00], random: random) { i in (100 + Float(i), 200, 1, 2) }
        XCTAssertEqual(particles.count, 5)
        XCTAssertEqual(randomCalls, 40)

        particles.spawn(2, colors: [0x0000FF], random: random) { _ in (9, 9, 9, 9) }
        XCTAssertEqual(particles.count, 5)
        XCTAssertEqual(randomCalls, 40)
        XCTAssertEqual(particles.instances()[0].px, 0)
        XCTAssertEqual(particles.instances()[2].px, 20)
        XCTAssertEqual(particles.instances()[3].px, 100)
        XCTAssertEqual(particles.instances()[4].px, 101)

        particles.spawn(0, colors: [0xFF0000], random: random) { _ in (1, 2, 3, 4) }
        XCTAssertEqual(particles.count, 5)
        XCTAssertEqual(randomCalls, 40)
    }

    func testSpawnUsesTheDefaultOrProvidedPalette() {
        let fallback = P2Particles(limit: 2)
        fallback.spawn(1, colors: [], random: { 0 }) { _ in (0, 0, 0, 0) }
        XCTAssertEqual(fallback.instances()[0].color, 0xFF303BFF)

        let custom = P2Particles(limit: 2)
        let random = sequence([0, 0, 0, 0, 0, 0, 0, 0.75])
        custom.spawn(1, colors: [0x112233, 0x445566], random: random) { _ in (0, 0, 0, 0) }
        XCTAssertEqual(custom.instances()[0].color, 0xFF665544)
    }

    func testSpawnDerivesTheInitialInstanceFromRandomValues() {
        let particles = P2Particles(limit: 1)
        let random = sequence([0, 0.5, 0, 0, 0, 0.75, 0.5, 0.75])
        particles.spawn(1, colors: [], random: random) { _ in (12, 34, 5, -6) }
        XCTAssertEqual(particles[0].life, 2.4, accuracy: 1e-5)
        XCTAssertEqual(particles[0].maxLife, 2.4, accuracy: 1e-5)
        XCTAssertEqual(particles[0].spin, 0, accuracy: 1e-5)
        XCTAssertEqual(particles[0].flipSpeed, 6, accuracy: 1e-5)
        XCTAssertEqual(particles[0].halfW, 3.6, accuracy: 1e-5)
        XCTAssertEqual(particles[0].halfH, 3, accuracy: 1e-5)
        let instance = particles.instances()[0]
        XCTAssertEqual(instance.px, 12)
        XCTAssertEqual(instance.py, 34)
        XCTAssertEqual(instance.axx, 3.6, accuracy: 1e-5)
        XCTAssertEqual(instance.axy, 0, accuracy: 1e-5)
        XCTAssertEqual(instance.ayx, 0, accuracy: 1e-5)
        XCTAssertEqual(instance.ayy, 3, accuracy: 1e-5)
        XCTAssertEqual(instance.shape, 1)
        XCTAssertEqual(instance.color, 0xFF552DFF)
    }

    func testSpawnChoosesShapeAndAspectFromKind() {
        let cases: [(Float, UInt32, Float, Float)] = [(0.25, 0, 3.6, 6), (0.5, 0, 2.1, 6), (0.75, 1, 3.6, 3)]
        for (kindValue, expectedShape, expectedWidth, expectedHeight) in cases {
            let particles = P2Particles(limit: 1)
            let random = sequence([0, 0, 0, 0, 0, kindValue, 0.5, 0])
            particles.spawn(1, colors: [], random: random) { _ in (0, 0, 0, 0) }
            let instance = particles.instances()[0]
            XCTAssertEqual(instance.shape, expectedShape)
            XCTAssertEqual(instance.axx, expectedWidth, accuracy: 1e-5)
            XCTAssertEqual(instance.ayy, expectedHeight, accuracy: 1e-5)
            XCTAssertEqual(instance.color, 0xFF303BFF)
        }
    }

    func testStepUpdatesPositionVelocityPhaseAndTransform() {
        let particles = P2Particles(limit: 1)
        particles.spawn(1, colors: [0xFF0000], random: { 0 }) { _ in (10, 20, 3, -4) }
        let dt: Float = 0.1
        particles.step(dt, gravity: V2(0, 10), floor: nil)
        let damp: Float = 1 / (1 + 2.6 * dt)
        let phase: Float = 6 * dt
        let sway = sin(phase * 0.5) * 120
        let expectedVx = 3 * damp + sway * dt
        let expectedVy = (-4 + 10 * dt) * damp
        let angle: Float = -8 * dt
        XCTAssertEqual(particles[0].vx, expectedVx, accuracy: 1e-4)
        XCTAssertEqual(particles[0].vy, expectedVy, accuracy: 1e-4)
        XCTAssertEqual(particles[0].angle, angle, accuracy: 1e-4)
        XCTAssertEqual(particles[0].phase, phase, accuracy: 1e-4)
        XCTAssertEqual(particles[0].life, 2.4 - dt, accuracy: 1e-4)
        let instance = particles.instances()[0]
        XCTAssertEqual(instance.px, 10 + expectedVx * dt, accuracy: 1e-4)
        XCTAssertEqual(instance.py, 20 + expectedVy * dt, accuracy: 1e-4)
        XCTAssertEqual(instance.axx, cos(angle) * 2.4, accuracy: 1e-4)
        XCTAssertEqual(instance.axy, sin(angle) * 2.4, accuracy: 1e-4)
        XCTAssertEqual(instance.ayx, -sin(angle) * 4 * cos(phase), accuracy: 1e-4)
        XCTAssertEqual(instance.ayy, cos(angle) * 4 * cos(phase), accuracy: 1e-4)
    }

    func testStepBouncesAtTheFloorAndDampensMotion() {
        let particles = P2Particles(limit: 1)
        particles.spawn(1, colors: [0xFF0000], random: { 0 }) { _ in (10, 99, 100, 50) }
        let dt: Float = 0.1
        particles.step(dt, gravity: .zero, floor: 100)
        let damp: Float = 1 / (1 + 2.6 * dt)
        let phase: Float = 6 * dt
        let sway = sin(phase * 0.5) * 120
        let freeVx = 100 * damp + sway * dt
        let freeVy = 50 * damp
        let instance = particles.instances()[0]
        XCTAssertEqual(instance.px, 10 + freeVx * dt, accuracy: 1e-4)
        XCTAssertEqual(instance.py, 96, accuracy: 1e-5)
        XCTAssertEqual(particles[0].vx, freeVx * 0.5, accuracy: 1e-4)
        XCTAssertEqual(particles[0].vy, -abs(freeVy) * 0.15, accuracy: 1e-4)
        XCTAssertEqual(particles[0].spin, -4, accuracy: 1e-4)
        XCTAssertEqual(particles[0].flipSpeed, 3.6, accuracy: 1e-4)
        XCTAssertEqual(particles[0].angle, -0.8, accuracy: 1e-4)
        XCTAssertEqual(particles[0].phase, phase, accuracy: 1e-4)
    }

    func testFadeAndLifetimeRemoveParticlesBySwappingTheLastSlot() {
        let particles = P2Particles(limit: 4)
        particles.spawn(1, colors: [0xFF0000], random: { 0 }) { _ in (10, 20, 0, 0) }
        particles.spawn(1, colors: [0x0000FF], random: { 0.5 }) { _ in (200, 30, 0, 0) }
        XCTAssertEqual(particles.count, 2)
        XCTAssertEqual(particles.instances()[0].color, 0xFF0000FF)
        XCTAssertEqual(particles.instances()[1].color, 0xFFFF0000)

        particles.step(2.1, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 2)
        let faded = particles.instances()[0]
        let alpha = Int((faded.color >> 24) & 0xFF)
        let red = Int(faded.color & 0xFF)
        XCTAssertTrue((126...128).contains(alpha))
        XCTAssertTrue(abs(red - alpha) <= 1)
        XCTAssertEqual((faded.color >> 8) & 0xFFFF, 0)
        XCTAssertEqual(particles.instances()[1].color, 0xFFFF0000)

        particles.step(0.4, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 1)
        let survivor = particles.instances()[0]
        XCTAssertEqual(survivor.color, 0xFFFF0000)
        XCTAssertEqual(survivor.shape, 0)
        XCTAssertNotEqual(survivor.px, 200)
        XCTAssertEqual(particles[0].life, 0.7, accuracy: 1e-4)
    }

    func testClearRemovesParticlesAndAllowsSpawnToReuseSlots() {
        let particles = P2Particles(limit: 4)
        let random = seeded(7)
        particles.spawn(3, colors: [0xFF0000], random: random) { i in (Float(i), 0, 0, 0) }
        XCTAssertEqual(particles.count, 3)

        particles.clear()
        XCTAssertEqual(particles.count, 0)
        particles.spawn(1, colors: [0x0000FF], random: seeded(11)) { _ in (42, 43, 0, 0) }
        XCTAssertEqual(particles.count, 1)
        let recycled = particles.instances()[0]
        XCTAssertEqual(recycled.px, 42)
        XCTAssertEqual(recycled.py, 43)
        XCTAssertEqual(recycled.color, 0xFFFF0000)
    }

    func testParticleGrowthPreservesEarlierSlotsAndHonorsTheLimit() {
        let particles = P2Particles(limit: 128)
        particles.spawn(64, colors: [0xFF0000], random: { 0.1 }) { i in (Float(i), 7, 1, 2) }
        particles.spawn(1, colors: [0x0000FF], random: { 0.5 }) { _ in (70, 8, 3, 4) }
        XCTAssertEqual(particles.count, 65)
        XCTAssertEqual(particles.capacity, 128)
        XCTAssertEqual(particles.instances()[0].color, 0xFF0000FF)
        XCTAssertEqual(particles.instances()[64].color, 0xFFFF0000)
        particles.step(1 / 60, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 65)
        XCTAssertEqual(particles.instances()[0].color, 0xFF0000FF)
        XCTAssertEqual(particles.instances()[64].color, 0xFFFF0000)
        particles.spawn(127, colors: [0xFF0000], random: { 0.1 }) { i in (Float(i), 7, 1, 2) }
        XCTAssertEqual(particles.count, 128)
        XCTAssertEqual(particles.instances()[64].color, 0xFFFF0000)
        XCTAssertEqual(particles.instances()[65].color, 0xFF0000FF)
        particles.step(1 / 60, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 128)
        XCTAssertEqual(particles.instances()[0].color, 0xFF0000FF)
        XCTAssertEqual(particles.instances()[64].color, 0xFFFF0000)
    }

    func testGrowthPreservesLiveParticleStateAcrossRepeatedGrowth() {
        let particles = P2Particles(limit: 300)
        particles.spawn(64, colors: [0xFF0000], random: { 0.1 }) { i in (Float(i), 7, 1, 2) }
        XCTAssertEqual(particles.capacity, 64)
        XCTAssertEqual(particles[0].life, 2.56, accuracy: 1e-5)
        XCTAssertEqual(particles[0].maxLife, 2.56, accuracy: 1e-5)
        XCTAssertEqual(particles[0].px, 0)
        XCTAssertEqual(particles[0].py, 7)
        XCTAssertEqual(particles.instances()[0].color, 0xFF0000FF)

        particles.spawn(1, colors: [0x0000FF], random: { 0.5 }) { _ in (70, 8, 3, 4) }
        XCTAssertEqual(particles.capacity, 128)
        XCTAssertEqual(particles.count, 65)
        let expectedAngle: Float = 0.1 * 2 * Float.pi
        for i in 0..<64 {
            XCTAssertEqual(particles[i].life, 2.56, accuracy: 1e-5)
            XCTAssertEqual(particles[i].maxLife, 2.56, accuracy: 1e-5)
            XCTAssertEqual(particles[i].px, Float(i))
            XCTAssertEqual(particles[i].py, 7)
            XCTAssertEqual(particles[i].vx, 1)
            XCTAssertEqual(particles[i].vy, 2)
            XCTAssertEqual(particles[i].angle, expectedAngle, accuracy: 1e-5)
            XCTAssertEqual(particles[i].spin, -6.4, accuracy: 1e-5)
            XCTAssertEqual(particles[i].phase, expectedAngle, accuracy: 1e-5)
            XCTAssertEqual(particles[i].flipSpeed, 7, accuracy: 1e-5)
            XCTAssertEqual(particles[i].halfW, 2.64, accuracy: 1e-5)
            XCTAssertEqual(particles[i].halfH, 4.4, accuracy: 1e-5)
            XCTAssertEqual(particles.instances()[i].color, 0xFF0000FF)
            XCTAssertEqual(particles[i].shape, 0)
        }
        XCTAssertEqual(particles[64].life, 3.2, accuracy: 1e-5)
        XCTAssertEqual(particles[64].maxLife, 3.2, accuracy: 1e-5)
        XCTAssertEqual(particles[64].px, 70)
        XCTAssertEqual(particles[64].py, 8)
        XCTAssertEqual(particles[64].vx, 3)
        XCTAssertEqual(particles[64].vy, 4)
        XCTAssertEqual(particles[64].halfW, 2.1, accuracy: 1e-5)
        XCTAssertEqual(particles[64].halfH, 6, accuracy: 1e-5)
        XCTAssertEqual(particles.instances()[64].color, 0xFFFF0000)

        let firstStep: Float = 0.1
        particles.step(firstStep, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 65)
        XCTAssertEqual(particles[0].life, 2.56 - firstStep, accuracy: 1e-5)
        XCTAssertEqual(particles[64].life, 3.2 - firstStep, accuracy: 1e-5)
        let preservedLife = (0..<65).map { particles[$0].life }
        let preservedMaxLife = (0..<65).map { particles[$0].maxLife }
        let preservedPx = (0..<65).map { particles[$0].px }
        let preservedPy = (0..<65).map { particles[$0].py }
        let preservedVx = (0..<65).map { particles[$0].vx }
        let preservedVy = (0..<65).map { particles[$0].vy }
        let preservedAngle = (0..<65).map { particles[$0].angle }
        let preservedColor = (0..<65).map { particles.instances()[$0].color }
        let preservedShape = (0..<65).map { particles[$0].shape }

        particles.spawn(64, colors: [0x00FF00], random: { 0.25 }) { i in (100 + Float(i), 9, 5, 6) }
        XCTAssertEqual(particles.capacity, 256)
        XCTAssertEqual(particles.count, 129)
        for i in 0..<65 {
            XCTAssertEqual(particles[i].life, preservedLife[i])
            XCTAssertEqual(particles[i].maxLife, preservedMaxLife[i])
            XCTAssertEqual(particles[i].px, preservedPx[i])
            XCTAssertEqual(particles[i].py, preservedPy[i])
            XCTAssertEqual(particles[i].vx, preservedVx[i])
            XCTAssertEqual(particles[i].vy, preservedVy[i])
            XCTAssertEqual(particles[i].angle, preservedAngle[i])
            XCTAssertEqual(particles.instances()[i].color, preservedColor[i])
            XCTAssertEqual(particles[i].shape, preservedShape[i])
        }
        XCTAssertEqual(particles[65].px, 100)
        XCTAssertEqual(particles[65].py, 9)
        XCTAssertEqual(particles.instances()[65].color, 0xFF00FF00)
        XCTAssertEqual(particles[65].life, 2.8, accuracy: 1e-5)

        particles.step(firstStep, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 129)
        XCTAssertEqual(particles[0].life, preservedLife[0] - firstStep, accuracy: 1e-5)
        XCTAssertEqual(particles[64].life, preservedLife[64] - firstStep, accuracy: 1e-5)
        XCTAssertEqual(particles[65].life, 2.8 - firstStep, accuracy: 1e-5)
    }

    func testGrowthPreservesNormalExpiryAndSwapRemoval() {
        let particles = P2Particles(limit: 128)
        particles.spawn(64, colors: [0xFF0000], random: { 0 }) { i in (Float(i), 0, 0, 0) }
        particles.spawn(1, colors: [0x0000FF], random: { 0.5 }) { _ in (64, 0, 0, 0) }
        XCTAssertEqual(particles.capacity, 128)
        XCTAssertEqual(particles.count, 65)
        XCTAssertEqual(particles[0].life, 2.4, accuracy: 1e-5)
        XCTAssertEqual(particles[64].life, 3.2, accuracy: 1e-5)

        particles.step(2.0, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 65)
        XCTAssertEqual(particles[0].life, 0.4, accuracy: 1e-5)
        XCTAssertEqual(particles[64].life, 1.2, accuracy: 1e-5)

        particles.step(0.5, gravity: .zero, floor: nil)
        XCTAssertEqual(particles.count, 1)
        XCTAssertEqual(particles.instances()[0].color, 0xFFFF0000)
        XCTAssertEqual(particles[0].life, 0.7, accuracy: 1e-5)
    }
}
