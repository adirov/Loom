import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class ShadowPlanTests: XCTestCase {
    private func shadow(_ modifiers: String) throws -> LoomShadowPlan? {
        LoomShadowPlan(try LoomTestPage(document: LoomCompiler.compile("Rect()" + modifiers)).root.style)
    }

    func testAPlainShadowIsBlackAndFallsAThirdOfItsRadius() throws {
        XCTAssertNil(try shadow(""))
        XCTAssertNil(try shadow(".shadow(0)"))
        let plain = try XCTUnwrap(shadow(".shadow(6)"))
        XCTAssertEqual(plain.color, ColorRef(string: "#000000"))
        XCTAssertEqual(plain.radius, 6)
        XCTAssertEqual(plain.opacity, 0.18)
        XCTAssertEqual(plain.offset, CGSize(width: 0, height: 2))
        XCTAssertTrue(plain.usesPath)
    }

    func testAStyledShadowNamesItsOwnColorAndPlace() throws {
        let sparse = try XCTUnwrap(shadow(".shadow(opacity: 0.5)"))
        XCTAssertNil(sparse.color)
        XCTAssertEqual(sparse.radius, 6)
        XCTAssertEqual(sparse.opacity, 0.5)
        XCTAssertEqual(sparse.offset, CGSize(width: 0, height: 2))
        let full = try XCTUnwrap(shadow(".shadow(color: \"accent\", radius: 9, x: 1, y: -4)"))
        XCTAssertEqual(full.color, .token("accent"))
        XCTAssertEqual(full.radius, 9)
        XCTAssertEqual(full.offset, CGSize(width: 1, height: -4))
    }
}
