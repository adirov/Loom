import Foundation
@testable import LoomUI
import XCTest

final class GlassTierPoolTests: XCTestCase {
    private final class Tier: LoomGlassTierMember {
        let spacing: CGFloat
        init(_ spacing: CGFloat) { self.spacing = spacing }
    }

    func testAcquireReusesLastMatchingSpacingAndFallsBackToMake() {
        let pool = LoomGlassTierPool<Tier>()
        let first = Tier(8), second = Tier(8), wide = Tier(16)
        XCTAssertTrue(pool.recycle(first))
        XCTAssertTrue(pool.recycle(wide))
        XCTAssertTrue(pool.recycle(second))
        XCTAssertEqual(pool.count, 3)

        var created = 0
        let a = pool.acquire(existingCount: 0, spacing: 8) { created += 1; return Tier(8) }
        XCTAssertTrue(a === second)
        XCTAssertEqual(created, 0)

        let b = pool.acquire(existingCount: 0, spacing: 16) { created += 1; return Tier(16) }
        XCTAssertTrue(b === wide)
        XCTAssertEqual(created, 0)

        let c = pool.acquire(existingCount: 0, spacing: 24) { created += 1; return Tier(24) }
        XCTAssertNotNil(c)
        XCTAssertEqual(c?.spacing, 24)
        XCTAssertEqual(created, 1)

        let d = pool.acquire(existingCount: 0, spacing: 8) { created += 1; return Tier(8) }
        XCTAssertTrue(d === first)
        XCTAssertEqual(pool.count, 0)
    }

    func testAcquireRespectsTierLimitWithoutConsumingPool() {
        let pool = LoomGlassTierPool<Tier>()
        let pooled = Tier(8)
        pool.recycle(pooled)
        var called = false
        let denied = pool.acquire(existingCount: LoomGlassTierLayoutPlan.tierLimit, spacing: 8) {
            called = true
            return Tier(8)
        }
        XCTAssertNil(denied)
        XCTAssertFalse(called)
        XCTAssertEqual(pool.count, 1)
    }

    func testRecycleCapsAtPoolLimitAndReleasesOverflow() {
        let pool = LoomGlassTierPool<Tier>()
        for _ in 0 ..< LoomGlassTierLayoutPlan.poolLimit {
            XCTAssertTrue(pool.recycle(Tier(4)))
        }
        weak var overflow: Tier?
        do {
            let extra = Tier(4)
            overflow = extra
            XCTAssertFalse(pool.recycle(extra))
        }
        XCTAssertNil(overflow)
        XCTAssertEqual(pool.count, LoomGlassTierLayoutPlan.poolLimit)
        for _ in 0 ..< LoomGlassTierLayoutPlan.poolLimit {
            XCTAssertNotNil(pool.acquire(existingCount: 0, spacing: 4) { nil })
        }
        XCTAssertEqual(pool.count, 0)
    }
}
