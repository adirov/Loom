import Foundation
@testable import LoomUI
import XCTest

final class GlassInteractionPlanTests: XCTestCase {
    private final class Node {
        var speed: Float
        var parent: Node?

        init(speed: Float = 1, parent: Node? = nil) {
            self.speed = speed
            self.parent = parent
        }
    }

    func testHasUnitLayerSpeedRequiresEveryAncestorToBeOne() {
        let root = Node(speed: 1)
        let mid = Node(speed: 1, parent: root)
        let leaf = Node(speed: 1, parent: mid)
        XCTAssertTrue(GlassInteractionPlan.hasUnitLayerSpeed(from: leaf, speed: { $0.speed }, superlayer: { $0.parent }))

        mid.speed = 0.5
        XCTAssertFalse(GlassInteractionPlan.hasUnitLayerSpeed(from: leaf, speed: { $0.speed }, superlayer: { $0.parent }))

        mid.speed = 1
        root.speed = 0
        XCTAssertFalse(GlassInteractionPlan.hasUnitLayerSpeed(from: leaf, speed: { $0.speed }, superlayer: { $0.parent }))
    }

    func testPicksLongestEndingPrefersStrictlyLaterEndTime() {
        XCTAssertTrue(GlassInteractionPlan.picksLongestEnding(currentEnd: nil, candidateStart: 1, candidateDuration: 0.2))
        XCTAssertTrue(GlassInteractionPlan.picksLongestEnding(currentEnd: 1.5, candidateStart: 1.0, candidateDuration: 0.6))
        XCTAssertFalse(GlassInteractionPlan.picksLongestEnding(currentEnd: 1.5, candidateStart: 1.0, candidateDuration: 0.5))
        XCTAssertFalse(GlassInteractionPlan.picksLongestEnding(currentEnd: 2.0, candidateStart: 1.0, candidateDuration: 0.5))
    }

    func testPressOffsetAndScaledSpringMath() {
        XCTAssertEqual(GlassInteractionPlan.pressOffset(origin: CGPoint(x: 10, y: 20), moved: CGPoint(x: 17, y: 14)), CGPoint(x: 7, y: -6))

        let scaled = GlassInteractionPlan.scaledPressSpring(mass: 5, stiffness: 900, damping: 88, settlingDuration: 0.6, targetDuration: 0.3)
        XCTAssertEqual(scaled.mass, 5)
        XCTAssertEqual(scaled.stiffness, 3600, accuracy: 0.0001)
        XCTAssertEqual(scaled.damping, 176, accuracy: 0.0001)
    }
}
