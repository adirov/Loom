import Foundation
import LoomCore
import LoomUI
import XCTest
@testable import Loom2D

final class ConfettiTests: XCTestCase {
    func testConfettiCountsKeepTheirDefaultsAndBounds() {
        XCTAssertEqual(P2Confetti.burstCount, 80)
        XCTAssertEqual(P2Confetti.confettiCount, 150)
        XCTAssertEqual(P2Confetti.maxCount, 6000)
        XCTAssertEqual(P2Confetti.count([], at: 2, fallback: P2Confetti.burstCount), 80)
        XCTAssertEqual(P2Confetti.count([], at: 0, fallback: P2Confetti.confettiCount), 150)
        XCTAssertEqual(P2Confetti.count([.int(300), .int(400), .int(7)], at: 2, fallback: 80), 7)
        XCTAssertEqual(P2Confetti.count([.double(120.5)], at: 0, fallback: 150), 120)
        XCTAssertEqual(P2Confetti.count([.double(5999.75)], at: 0, fallback: 150), 5999)
        XCTAssertEqual(P2Confetti.count([.int(6001)], at: 0, fallback: 150), 6000)
        XCTAssertEqual(P2Confetti.count([.int(1_000_000_000)], at: 0, fallback: 150), 6000)
        XCTAssertEqual(P2Confetti.count([.int(0)], at: 0, fallback: 150), 1)
        XCTAssertEqual(P2Confetti.count([.int(-9)], at: 0, fallback: 150), 1)
        XCTAssertEqual(P2Confetti.count([.double(0.4)], at: 0, fallback: 150), 1)
        XCTAssertEqual(P2Confetti.count([.bool(true)], at: 0, fallback: 150), 1)
        XCTAssertEqual(P2Confetti.count([.string("7")], at: 0, fallback: 150), 7)
        XCTAssertEqual(P2Confetti.count([.double(.nan)], at: 0, fallback: 150), 150)
        XCTAssertEqual(P2Confetti.count([.double(.infinity)], at: 0, fallback: 150), 150)
        XCTAssertEqual(P2Confetti.count([.string("x")], at: 0, fallback: 150), 150)
        XCTAssertEqual(P2Confetti.count([.null], at: 0, fallback: 150), 150)
    }

    func testBurstPowerKeepsItsDefaultsAndBounds() {
        XCTAssertEqual(P2Confetti.defaultBurstPower, 900)
        XCTAssertEqual(P2Confetti.maxPower, 5000)
        XCTAssertEqual(P2Confetti.burstPower([]), 900)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .double(2500)]), 2500)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .double(0)]), 0)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .double(-4)]), 0)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .double(1e9)]), 5000)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .string("3000")]), 3000)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .double(.nan)]), 900)
        XCTAssertEqual(P2Confetti.burstPower([.null, .null, .null, .string("x")]), 900)
    }

    func testBurstPointNeedsFiniteNumbers() {
        XCTAssertNil(P2Confetti.point([], at: 0))
        XCTAssertNil(P2Confetti.point([.double(.nan)], at: 0))
        XCTAssertNil(P2Confetti.point([.double(.infinity)], at: 0))
        XCTAssertNil(P2Confetti.point([.string("x")], at: 0))
        XCTAssertNil(P2Confetti.point([.null], at: 0))
        XCTAssertEqual(P2Confetti.point([.int(12)], at: 0), 12)
        XCTAssertEqual(P2Confetti.point([.null, .double(-3.5)], at: 1), -3.5)
        XCTAssertEqual(P2Confetti.point([.double(1e9)], at: 0), 1e9)
    }

    func testParticleLimitsFollowTrustAndBudget() {
        XCTAssertEqual(Loom2D.maxParticles[.untrusted], 300)
        XCTAssertEqual(Loom2D.maxParticles[.user], 2000)
        XCTAssertEqual(Loom2D.maxParticles[.app], 6000)
        XCTAssertEqual(Loom2D.particleLimit(trust: .untrusted, budget: nil), 300)
        XCTAssertEqual(Loom2D.particleLimit(trust: .user, budget: nil), 2000)
        XCTAssertEqual(Loom2D.particleLimit(trust: .app, budget: nil), 6000)
        XCTAssertEqual(Loom2D.particleLimit(trust: .app, budget: .plugin), 300)
        XCTAssertEqual(Loom2D.particleLimit(trust: .untrusted, budget: .plugin), 300)
        var small = LoomEffectBudget.plugin
        small.particles = 12
        XCTAssertEqual(Loom2D.particleLimit(trust: .app, budget: small), 12)
    }

    func testPaletteTakesAtMostEightResolvedThemeColors() {
        let theme = LoomTheme(colors: ["red": LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1),
                                       "green": LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1)], isDark: false)
        XCTAssertEqual(P2Confetti.palette(.null, theme: theme), [])
        XCTAssertEqual(P2Confetti.palette(.string("red"), theme: theme), [])
        XCTAssertEqual(P2Confetti.palette(.list([.int(3), .string("red"), .bool(true), .string("green")]), theme: theme), [0xFF0000, 0x00FF00])
        let many = P2Confetti.palette(.list(Array(repeating: Value.string("red"), count: 12)), theme: theme)
        XCTAssertEqual(many, Array(repeating: 0xFF0000, count: 8))
    }
}
