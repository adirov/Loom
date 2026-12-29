import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextBoxHeightTests: XCTestCase {
    private func textHeight(_ source: String, width: CGFloat = 240) throws -> CGFloat {
        let view = try rendered("VStack(alignment: .leading, spacing: 0) { \(source).id(\"title\") }.frame(width: \(Int(width)), height: 400)", width: width, height: 400)
        return try XCTUnwrap(view.rustPage?.frame(of: "title")).height
    }

    private func legacyHeight(size: CGFloat, lines: Int) -> CGFloat {
        let font = NSFont.systemFont(ofSize: size)
        let lineHeight = floor(CTFontGetAscent(font) + CTFontGetDescent(font))
        return CGFloat(lines) * (lineHeight + floor(lineHeight * 0.12))
    }

    func testTextBoxIncludesTrailingLineSpacingLikeTextViewLayout() throws {
        for size in [11, 13, 14, 15, 17, 18, 22] as [CGFloat] {
            XCTAssertEqual(try textHeight("Text(\"Send Message\").font(size: \(size))"), legacyHeight(size: size, lines: 1), "\(size) pt, one line")
            XCTAssertEqual(try textHeight("Text(\"First\\nSecond\\nThird\").font(size: \(size))"), legacyHeight(size: size, lines: 3), "\(size) pt, three lines")
            XCTAssertEqual(try textHeight("Text(\"First\\nSecond\\nThird\").font(size: \(size)).lineLimit(2)"), legacyHeight(size: size, lines: 2), "\(size) pt, limited to two lines")
        }
    }

    func testCssLineHeightKeepsNoTrailingSpacing() throws {
        XCTAssertEqual(try textHeight("Text(\"A\\nB\").font(size: 13).lineHeight(points: 20)"), 40)
    }

    func testPaddingAfterFixedFrameWarns() throws {
        var warnings: [CompileError] = []
        _ = try LoomCompiler.compile("Text(\"a\").frame(height: 20).padding(bottom: 4)", warnings: { warnings.append($0) })
        XCTAssertEqual(warnings.count, 1)
        XCTAssertTrue(warnings[0].message.contains("margin"))
        warnings = []
        _ = try LoomCompiler.compile("Text(\"a\").padding(bottom: 4).frame(height: 20)\nText(\"b\").frame(width: 20).padding(top: 4)\nText(\"c\").frame(maxWidth: 20).padding(4)", warnings: { warnings.append($0) })
        XCTAssertTrue(warnings.isEmpty, "\(warnings)")
    }
}
