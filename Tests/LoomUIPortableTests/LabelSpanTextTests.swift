import Foundation
@testable import LoomCore
@testable import LoomUI
import XCTest

final class LabelSpanTextTests: XCTestCase {
    private typealias SpanText = LoomCoreTextBackend.Label.SpanText
    private let font = LoomFont.systemFont(ofSize: 13)
    private let bold = LoomFont.systemFont(ofSize: 13, weight: .bold)

    func testUpdateRestylesOnlyTheRangeAcrossSpans() {
        var text = SpanText("Hello ", font: font, color: .black)
        XCTAssertEqual(text.append("wörld 🙂!", font: font, color: .white), NSRange(location: 6, length: 9))
        text.update(text.range(of: "o w")) { $0.font = self.bold; $0.linkValue = "link" }
        XCTAssertEqual(text.string, "Hello wörld 🙂!")
        XCTAssertEqual(text.length, 15)
        XCTAssertEqual(text.spans.map(\.text), ["Hell", "o ", "w", "örld 🙂!"])
        XCTAssertEqual(text.spans.map { $0.font == bold }, [false, true, true, false])
        XCTAssertEqual(text.spans.map { $0.linkValue as? String }, [nil, "link", "link", nil])
        XCTAssertEqual(text.spans.map(\.color), [.black, .black, .white, .white])
        XCTAssertEqual(text.label.string, text.string)
    }

    func testUpdateIgnoresMissingAndOutOfBoundsRanges() {
        var text = SpanText("abc", font: font, color: nil)
        text.update(NSRange(location: NSNotFound, length: 0)) { $0.font = self.bold }
        text.update(NSRange(location: 2, length: 10)) { $0.color = .white }
        XCTAssertEqual(text.spans.map(\.text), ["ab", "c"])
        XCTAssertEqual(text.spans.map(\.color), [nil, .white])
    }

    func testEmptySpansAreDroppedAndEverySpanCanChange() {
        var text = SpanText([.init("", font: font), .init("a", font: font), .init("b", font: nil)])
        XCTAssertEqual(text.spans.count, 2)
        text.append(SpanText("", font: font, color: nil))
        XCTAssertEqual(text.length, 2)
        text.updateAll { $0.font = self.bold }
        XCTAssertEqual(text.spans.map { $0.font == bold }, [true, true])
    }

    func testMarkdownLinksBecomeSpansWithTheirTargets() {
        let text = SpanText(markdownLinks: "Open [TOKEN](a) and [more](b)", substitute: { $0.replacingOccurrences(of: "TOKEN", with: "the list") }, linkValue: { "go:" + $0 },
                            makeSpan: { .init($0, font: $1 ? self.bold : self.font) })
        XCTAssertEqual(text.spans.map(\.text), ["Open ", "the list", " and ", "more"])
        XCTAssertEqual(text.spans.map { $0.linkValue as? String }, [nil, "go:a", nil, "go:b"])
        XCTAssertEqual(text.spans.map { $0.font == bold }, [false, true, false, true])
    }
}
