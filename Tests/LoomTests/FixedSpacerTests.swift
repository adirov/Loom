import XCTest
@testable import LoomCore
@testable import LoomCompiler

final class FixedSpacerTests: XCTestCase {
    private func spacers(_ source: String, in size: CGSize) throws -> [CGFloat] {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
        _ = rt.flush()
        LoomHostLayout(measurer: FixedMeasurer()).placePage(rt, in: size)
        var out: [CGFloat] = []
        rt.root.forEachDescendant { if $0.kind == .spacer { out.append($0.frame.height) } }
        return out
    }

    func testFixedSpacersKeepTheirHeightInAScreen() throws {
        let source = "ScrollView { VStack(spacing: 0) { Spacer().frame(height: 20); Text(\"a\"); Spacer().frame(height: 10); Text(\"b\"); Spacer().frame(height: 40) } }"
        XCTAssertEqual(try spacers(source, in: CGSize(width: 300, height: 600)), [20, 10, 40])
        XCTAssertEqual(try spacers(source, in: CGSize(width: 300, height: 50)), [20, 10, 40])
    }

    func testFixedSpacerStaysFixedNextToAFlexibleOne() throws {
        let source = "VStack(spacing: 0) { Spacer().frame(height: 10); Text(\"a\"); Spacer() }"
        XCTAssertEqual(try spacers(source, in: CGSize(width: 300, height: 200)), [10, 174])
    }

    func testHorizontalFixedSpacer() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("HStack(spacing: 0) { Text(\"ab\"); Spacer().frame(width: 12); Text(\"cd\"); Spacer() }"), trust: .untrusted))
        _ = rt.flush()
        LoomHostLayout(measurer: FixedMeasurer()).placePage(rt, in: CGSize(width: 200, height: 40))
        let t = rt.root.layoutChildren
        XCTAssertEqual(t[1].frame.width, 12)
        XCTAssertEqual(t[2].frame.minX, 26)
    }
}
