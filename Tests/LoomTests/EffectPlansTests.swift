import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class EffectPlansTests: XCTestCase {
    func testGradientPlanOrdersUnsortedStopsAndNormalizesConicAngles() {
        let sorted = LoomGradientPlan.orderedStops(stops: [0.8, 0.2, 0.5, 0.2], colors: ["a", "b", "c", "d"])
        XCTAssertEqual(sorted.stops, [0.2, 0.2, 0.5, 0.8])
        XCTAssertEqual(sorted.colors, ["b", "d", "c", "a"])

        let single = LoomGradientPlan.orderedStops(stops: [0.3], colors: ["only"])
        XCTAssertEqual(single.stops, [0, 1])
        XCTAssertEqual(single.colors, ["only", "only"])

        let invalidStops = LoomGradientPlan(["stops": .list([.double(0), .double(.nan)])], colorCount: 2)
        XCTAssertNil(invalidStops.locations)

        let overflowPoint = LoomGradientPlan.unitPoint(.list([.double(1e300), .double(0.5)]))
        XCTAssertNil(overflowPoint)

        let nanAngle = LoomGradientPlan(["type": .string("conic"), "startAngle": .double(.nan)], colorCount: 2)
        XCTAssertEqual(nanAngle.conicAngle, 0)
        XCTAssertEqual(nanAngle.endPoint.x, 1, accuracy: 1e-6)
        XCTAssertEqual(nanAngle.endPoint.y, 0.5, accuracy: 1e-6)

        XCTAssertEqual(LoomGradientPlan.normalizedConicAngle(2 * .pi), 0)
        XCTAssertEqual(LoomGradientPlan.normalizedConicAngle(.infinity), 0)
        XCTAssertEqual(LoomGradientPlan.normalizedConicAngle(5 * .pi / 2), .pi / 2, accuracy: 1e-9)

        let conicEnd = LoomGradientPlan(["type": .string("conic"), "center": .list([.double(0.5), .double(0.5)]), "end": .list([.double(0.5), .double(1)])], colorCount: 2)
        XCTAssertEqual(conicEnd.conicAngle, .pi / 2, accuracy: 1e-9)
    }

    func testFittedBorderSidesClampOverlappingAndOverflowingEdges() {
        let normal = Insets(borderSides: .record(["top": .double(2), "bottom": .double(4), "leading": .double(3), "trailing": .double(5)]))
        XCTAssertEqual(normal.fittedBorderRects(in: CGSize(width: 100, height: 40)), normal.borderRects(in: CGSize(width: 100, height: 40)))

        let overlap = Insets(borderSides: .record(["top": .double(30), "bottom": .double(30), "leading": .double(20), "trailing": .double(40)]))
        XCTAssertEqual(overlap.fittedBorderSides(in: CGSize(width: 50, height: 40)), Insets(top: 30, leading: 20, bottom: 10, trailing: 30))
        XCTAssertEqual(overlap.fittedBorderRects(in: CGSize(width: 50, height: 40)), [
            CGRect(x: 0, y: 0, width: 50, height: 30),
            CGRect(x: 0, y: 30, width: 50, height: 10),
            CGRect(x: 0, y: 30, width: 20, height: 0),
            CGRect(x: 20, y: 30, width: 30, height: 0),
        ])

        let thick = Insets(borderSides: .record(["top": .double(42)]))
        XCTAssertEqual(thick.fittedBorderRects(in: CGSize(width: 60, height: 18)), [CGRect(x: 0, y: 0, width: 60, height: 18)])
        XCTAssertEqual(thick.fittedBorderRects(in: .zero), [])
    }

    func testCornerUniformStrokeBorderAndDashIntervalRules() throws {
        XCTAssertEqual(LoomCornerGeometry(topLeading: 0, topTrailing: 0, bottomLeading: 0, bottomTrailing: 0).uniform, 0)
        XCTAssertEqual(LoomCornerGeometry(topLeading: 8, topTrailing: 0, bottomLeading: 8, bottomTrailing: 0).uniform, 8)
        XCTAssertNil(LoomCornerGeometry(topLeading: 8, topTrailing: 4, bottomLeading: 0, bottomTrailing: 0).uniform)

        XCTAssertEqual(LoomStrokeDash.borderIntervals([]), [])
        XCTAssertEqual(LoomStrokeDash.borderIntervals([6, 4]), [6, 4])
        XCTAssertEqual(LoomStrokeDash.borderIntervals([6, 0, 4, 8]), [10, 8])
        XCTAssertEqual(LoomStrokeDash.borderIntervals([6, 4, 0, 4]), [6, 8])
        XCTAssertEqual(LoomStrokeDash.borderIntervals([6, 0]), [])
        XCTAssertNil(LoomStrokeDash.borderIntervals([0, 4]))
        XCTAssertNil(LoomStrokeDash.borderIntervals([0, 2, 0, 4]))
        XCTAssertEqual(LoomStrokeDash.borderIntervals([6, 0, 4]), [10, 10])

        func element(_ source: String) throws -> Element {
            try LoomTestPage(document: LoomCompiler.compile(source)).root
        }
        XCTAssertFalse(try LoomBoxBorder.usesStroke(element("Rect().border(.accent, 2)")))
        XCTAssertTrue(try LoomBoxBorder.usesStroke(element("Rect().border(.accent, 2, dash: [4, 2])")))
        XCTAssertTrue(try LoomBoxBorder.usesStroke(element("Circle().border(.accent, 2, dash: [4, 2])")))
        XCTAssertFalse(try LoomBoxBorder.usesStroke(element("Circle().border(.accent, 2)")))
        XCTAssertTrue(try LoomBoxBorder.usesStroke(element("Rect().cornerRadius(topLeading: 10, bottomTrailing: 6).border(.accent, 2)")))
        XCTAssertTrue(try LoomBoxBorder.usesStroke(element("Rect().cornerRadius(8, curve: \"drawn\").border(.accent, 2)")))
        XCTAssertTrue(try LoomBoxBorder.usesStroke(element("Rect().cornerRadius(8, curve: \"path\").border(.accent, 2)")))
        XCTAssertFalse(try LoomBoxBorder.usesStroke(element("Rect().cornerRadius(0, curve: \"path\").border(.accent, 2)")))
        XCTAssertFalse(try LoomBoxBorder.usesStroke(element("Rect().border(.accent, top: 2)")))
        XCTAssertFalse(try LoomBoxBorder.usesStroke(element("Segments(titles: [\"A\", \"B\"], selected: 0).border(.accent, 2, dash: [4, 2])")))
    }

    func testPathPlacementAndMaskPlansHandleBoundsAndInvalidInputs() {
        let fitted = LoomPathPlacement.fit(CGRect(x: 10, y: 20, width: 40, height: 20), in: CGSize(width: 80, height: 80))
        XCTAssertEqual(fitted.a, 2, accuracy: 1e-6)
        XCTAssertEqual(fitted.d, 2, accuracy: 1e-6)
        XCTAssertEqual(fitted.tx, -20, accuracy: 1e-6)
        XCTAssertEqual(fitted.ty, -20, accuracy: 1e-6)
        XCTAssertEqual(LoomPathPlacement.fit(CGRect(x: 0, y: 0, width: 10, height: 10), in: .zero), .identity)
        XCTAssertEqual(LoomPathPlacement.fit(.zero, in: CGSize(width: 40, height: 40)), .identity)
        XCTAssertEqual(LoomPathPlacement.transform(boundingBox: CGRect(x: 0, y: 0, width: 10, height: 10), in: CGSize(width: 50, height: 50), contentMode: "original"), .identity)

        XCTAssertNil(LoomPathOutlineSpec(["outline": .double(.infinity)]))
        XCTAssertEqual(LoomPathOutlineSpec(["outline": .list([.double(4), .double(-1), .double(.infinity), .double(2)]), "cap": .string("square"), "join": .string("round")]),
                       LoomPathOutlineSpec(["outline": .list([.double(4), .double(2)]), "cap": .string("square"), "join": .string("round")]))

        let offsetCircle = LoomShapeMaskGeometry(circle: true, bounds: CGRect(x: 10, y: 5, width: 40, height: 20))
        XCTAssertEqual(offsetCircle.frame, CGRect(x: 20, y: 5, width: 20, height: 20))
        XCTAssertEqual(offsetCircle.radius, 10)
        let offsetCapsule = LoomShapeMaskGeometry(circle: false, bounds: CGRect(x: 10, y: 5, width: 40, height: 20))
        XCTAssertEqual(offsetCapsule.frame, CGRect(x: 10, y: 5, width: 40, height: 20))
        XCTAssertEqual(offsetCapsule.radius, 10)
        XCTAssertEqual(LoomShapeMaskGeometry(circle: true, in: .zero).radius, 0)
    }
}
