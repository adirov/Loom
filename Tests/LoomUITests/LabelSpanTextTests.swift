import AppKit
import XCTest
@testable import LoomCore
@testable import LoomUI

final class LabelSpanTextTests: XCTestCase {
    typealias SpanText = LoomCoreTextBackend.Label.SpanText
    private let font = NSFont.systemFont(ofSize: 13)
    private let bold = NSFont.boldSystemFont(ofSize: 13)

    func testUpdateRestylesOnlyTheRangeAcrossSpans() {
        var text = SpanText("Hello ", font: font, color: .black)
        text.append("wörld 🙂!", font: font, color: .gray)
        let range = text.range(of: "o w")
        text.update(range) { $0.font = self.bold; $0.linkValue = "link" }
        XCTAssertEqual(text.string, "Hello wörld 🙂!")
        XCTAssertEqual(text.spans.map(\.text), ["Hell", "o ", "w", "örld 🙂!"])
        XCTAssertEqual(text.spans.map { $0.font == bold }, [false, true, true, false])
        XCTAssertEqual(text.spans.map { $0.color }, [.black, .black, .gray, .gray])
        XCTAssertEqual(text.length, ("Hello wörld 🙂!" as NSString).length)
        let bridged = text.label.bridged
        XCTAssertEqual(bridged.string, text.string)
        XCTAssertEqual(bridged.attribute(.link, at: range.location, effectiveRange: nil) as? String, "link")
        XCTAssertNil(bridged.attribute(.link, at: 0, effectiveRange: nil))
    }

    func testMarkdownLinksMatchTheAttributedMarkdownRoute() {
        let text = SpanText(markdownLinks: "Open [TOKEN](a) and [more](b)", body: (font, .gray), link: (bold, .blue), alignment: .natural,
                            substitute: { $0.replacingOccurrences(of: "TOKEN", with: "the list") }, linkValue: { "go:" + $0 })
        XCTAssertEqual(text.string, "Open the list and more")
        let bridged = text.label.bridged
        let first = (bridged.string as NSString).range(of: "the list")
        XCTAssertEqual(bridged.attribute(.link, at: first.location, effectiveRange: nil) as? String, "go:a")
        XCTAssertEqual(bridged.attribute(.font, at: first.location, effectiveRange: nil) as? NSFont, bold)
        XCTAssertEqual(bridged.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor, .gray)
        XCTAssertEqual((bridged.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)?.alignment, .natural)
        XCTAssertEqual(bridged.attribute(.link, at: bridged.length - 1, effectiveRange: nil) as? String, "go:b")
    }
}
