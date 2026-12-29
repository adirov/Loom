import Foundation
import XCTest
@testable import LoomCore
@_spi(LoomDesktop) @testable import LoomUI

final class ShaderGlyphAtlasPlanTests: XCTestCase {
    func testSpecDeduplicatesGraphemesAndReadsFontOptions() throws {
        let spec = try XCTUnwrap(LoomGlyphAtlasSpec([
            "glyphs": .string("b👩‍💻be\u{301}👩‍💻éa"),
            "size": .double(24.5),
            "weight": .string("semibold"),
            "font": .string("caption"),
            "design": .string("rounded"),
            "features": .list([.string("tnum"), .string("liga"), .string("tnum")]),
            "digits": .bool(true),
            "outline": .bool(true),
            "wrap": .string("clamp"),
            "filter": .string("nearest"),
        ]))
        XCTAssertEqual(spec.glyphs, ["b", "👩‍💻", "e\u{301}", "a"])
        XCTAssertEqual(spec.font.size, 24.5)
        XCTAssertEqual(spec.font.weight, "semibold")
        XCTAssertEqual(spec.font.style, "caption")
        XCTAssertEqual(spec.font.designName, "rounded")
        XCTAssertEqual(spec.font.features, "tnum,liga")
        XCTAssertEqual(spec.font.digits, true)
        XCTAssertTrue(spec.outline)
    }

    func testSpecEnforcesGlyphAndSizeLimits() throws {
        let glyphs = (0...256).compactMap { UnicodeScalar(0x4E00 + $0).map(Character.init) }
        let accepted = try XCTUnwrap(LoomGlyphAtlasSpec(["glyphs": .string(String(glyphs.prefix(256))), "size": .int(200)]))
        XCTAssertEqual(accepted.glyphs.count, 256)
        XCTAssertEqual(accepted.font.size, 200)
        XCTAssertFalse(accepted.outline)
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string(String(glyphs))]))
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string(String(repeating: "a", count: 4097))]))
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string("")]))
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string("a"), "size": .double(.nan)]))
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string("a"), "size": .int(0)]))
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string("a"), "size": .int(201)]))
        XCTAssertNil(LoomGlyphAtlasSpec(["glyphs": .string("a"), "grid": .list([.int(1), .int(1)])]))
    }
}
