import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RowRasterTests: XCTestCase {
    private func withImage(depth: Int = 1, mask: String = "thumb", group: String = "row", _ body: (Element) -> Void) throws {
        var source = #"Image("avatar").mask("\#(mask)")"#
        for _ in 1 ..< depth { source = "VStack { \(source) }" }
        let document = try LoomCompiler.compile(#"VStack { \#(source) }.mask("\#(group)")"#)
        let runtime = LoomTestPage(document: document, trust: .app)
        try withExtendedLifetime(runtime) {
            var image = try XCTUnwrap(runtime.root)
            for _ in 0 ..< depth { image = try XCTUnwrap(image.children.first) }
            XCTAssertEqual(image.style.image, "avatar")
            body(image)
        }
    }

    func testRowMustBeWithinSixAncestors() throws {
        try withImage { XCTAssertTrue(LoomRasterSpace.inRowGroup($0)) }
        try withImage(depth: 6) { XCTAssertTrue(LoomRasterSpace.inRowGroup($0)) }
        try withImage(depth: 7) { XCTAssertFalse(LoomRasterSpace.inRowGroup($0)) }
    }

    func testBothMaskMarkersAreRequired() throws {
        try withImage(mask: "content") { XCTAssertFalse(LoomRasterSpace.inRowGroup($0)) }
        try withImage(group: "content") { XCTAssertFalse(LoomRasterSpace.inRowGroup($0)) }
        try withImage(mask: "row", group: "thumb") { XCTAssertFalse(LoomRasterSpace.inRowGroup($0)) }
    }

    func testSourceIsAskedOnlyForEligibleThumbnails() throws {
        let sRGB = try XCTUnwrap(LoomColorSpace(name: LoomColorSpace.sRGB))
        #if canImport(CoreGraphics)
        let window = try XCTUnwrap(LoomColorSpace(name: LoomColorSpace.displayP3))
        #else
        let window = try XCTUnwrap(LoomColorSpace(name: "Display P3"))
        #endif
        var names: [String] = []
        func accepts(_ name: String) -> Bool {
            names.append(name)
            return true
        }
        try withImage(group: "content") {
            XCTAssertNil(LoomRasterSpace.sourceSpace($0, window: window, sRGB: sRGB, drawsRowThumbInWindowSpace: accepts))
        }
        try withImage { image in
            XCTAssertNil(LoomRasterSpace.sourceSpace(image, window: sRGB, sRGB: sRGB, drawsRowThumbInWindowSpace: accepts))
            XCTAssertTrue(names.isEmpty)
            XCTAssertNil(LoomRasterSpace.sourceSpace(image, window: window, sRGB: sRGB) { _ in false })
            XCTAssertTrue(LoomRasterSpace.sourceSpace(image, window: window, sRGB: sRGB, drawsRowThumbInWindowSpace: accepts) === window)
            XCTAssertEqual(names, ["avatar"])
        }
    }
}
