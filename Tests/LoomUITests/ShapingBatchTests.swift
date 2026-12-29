import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShapingBatchTests: XCTestCase {
    private func make(_ source: String) throws -> LoomView {
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 260, height: 900), rendersInitially: false)
        view.textSystem.sharedBoxes = nil
        view.updateNow()
        return view
    }

    private func rows(_ count: Int) -> String {
        """
        state round = 0
        VStack(spacing: 4, alignment: .leading) {
            for i in range(\(count)) key i {
                HStack(spacing: 6) {
                    Text("Row \\(i) of round \\(round) has a preview that is cut after its second line because the row is narrow").font(size: 13).lineLimit(2).id("text0-\\(i)")
                    Spacer()
                    Text("\\(i)").font(size: 12).id("text1-\\(i)")
                }.frame(height: 40).fillWidth()
                Text("Row \\(i) of round \\(round) fills the column and wraps as often as it has to").font(size: 13).fillWidth().id("text2-\\(i)")
            }
        }
        """
    }

    private func texts(_ view: LoomView, rows: Int, columns: Int = 3) throws -> [String: CGRect] {
        var found: [String: CGRect] = [:]
        for row in 0..<rows {
            for column in 0..<columns {
                let id = "text\(column)-\(row)"
                let element = try XCTUnwrap(view.element(id: id), id)
                let box = try XCTUnwrap(view.textBox(element), id)
                found["\(id) \(box.string as String) \(box.lines.count) \(box.truncated) \(box.size)"] = try XCTUnwrap(view.rustPage?.frame(of: id))
            }
        }
        return found
    }

    func testAnUpdatedBatchMatchesAFreshView() throws {
        for count in [2, 14, 30] {
            let updated = try make(rows(count))
            for round in 1...3 {
                updated.runtime.set("round", .int(round))
                updated.updateNow()
                let fresh = try make(rows(count).replacingOccurrences(of: "state round = 0", with: "state round = \(round)"))
                XCTAssertEqual(try texts(updated, rows: count), try texts(fresh, rows: count), "\(count) rows, round \(round)")
            }
        }
    }

    func testEqualTextsInAColumnAndInARowMatchAFreshView() throws {
        let source = """
        state round = 0
        VStack(spacing: 4, alignment: .leading) {
            for i in range(20) key i {
                Text("Row \\(i) of round \\(round) has the same words").font(size: 13).fillWidth().id("text0-\\(i)")
                HStack { Text("Row \\(i) of round \\(round) has the same words").font(size: 13).id("text1-\\(i)"); Spacer() }.frame(width: 120)
                HStack { Text("Row \\(i) of round \\(round) has the same words").font(size: 13).id("text2-\\(i)") }
            }
        }
        """
        let updated = try make(source)
        for round in 1...2 {
            updated.runtime.set("round", .int(round))
            updated.updateNow()
            let fresh = try make(source.replacingOccurrences(of: "state round = 0", with: "state round = \(round)"))
            XCTAssertEqual(try texts(updated, rows: 20), try texts(fresh, rows: 20))
        }
    }

    func testTextThatFillsAKnownWidthIsShapedOnce() throws {
        let source = """
        state round = 0
        VStack(spacing: 4) {
            for i in range(20) key i { Text("Row \\(i) of round \\(round) fills the column and wraps as often as it has to").font(size: 13).fillWidth() }
        }
        """
        let view = try make(source)
        let layouts = view.textSystem.layouts
        view.runtime.set("round", .int(1))
        view.updateNow()
        XCTAssertEqual(view.textSystem.layouts - layouts, 20)
    }

    func testSkippingTheNaturalWidthKeepsLineLimitsAndHardBreaks() throws {
        var theme = LoomTheme.light
        theme.nativeFonts["body"] = LoomTextMeasure.font(.int(13))
        func system() -> TextSystem {
            let system = TextSystem(theme: theme)
            system.sharedBoxes = nil
            return system
        }
        let texts = ["Hi\nthere", "Hi\r\nthere", "a\nbb\nc", "One long first line that has to wrap\nand a second one", "Plain words that are cut after the limit of lines", "רשומה ארוכה\nשורה שנייה"]
        let fonts = [FontSpec(size: 13), FontSpec(style: "body")]
        for font in fonts {
            for text in texts {
                for limit in 0...2 {
                    for truncation in [UInt8(0), 1, 2, TextKey.clip] {
                        let key = TextKey(text: text, font: font, lineLimit: limit, align: .start, strike: false, underline: false, truncation: truncation)
                        for width in [CGFloat(40), 110, 300] {
                            let name = "\(text) \(limit) \(truncation) \(width) \(font.style ?? "")"
                            let cold = try XCTUnwrap(system().layout(key, width: width, generation: nil), name)
                            for exact in [Set([0]), []] {
                                let prepared = system()
                                prepared.prepare([(key, [width])], exact: exact)
                                let box = try XCTUnwrap(prepared.cachedBox(key, width: width), name)
                                XCTAssertEqual(box.size, cold.size, name)
                                XCTAssertEqual(box.origins, cold.origins, name)
                                XCTAssertEqual(box.truncated, cold.truncated, name)
                                XCTAssertEqual(box.drawnGlyphs, cold.drawnGlyphs, name)
                                XCTAssertEqual(box.drawnPositions, cold.drawnPositions, name)
                            }
                        }
                    }
                }
            }
        }
    }

    func testAnUpdatedBatchKeepsTheEllipsisAtAHardBreak() throws {
        let source = """
        state round = 0
        VStack(spacing: 4, alignment: .leading) {
            for i in range(20) key i {
                Text("Row \\(i) of \\(round)\\nsecond line").font(size: 13).lineLimit(1).fillWidth().id("text0-\\(i)")
                HStack { Text("Row \\(i) of \\(round)\\nsecond line").font(size: 13).lineLimit(1).id("text1-\\(i)"); Spacer() }.fillWidth()
            }
        }
        """
        let view = try make(source)
        view.runtime.set("round", .int(1))
        view.updateNow()
        let fresh = try make(source.replacingOccurrences(of: "state round = 0", with: "state round = 1"))
        XCTAssertEqual(try texts(view, rows: 20, columns: 2), try texts(fresh, rows: 20, columns: 2))
        var count = 0
        for row in 0..<20 {
            for column in 0..<2 {
                let element = try XCTUnwrap(view.element(id: "text\(column)-\(row)"))
                let box = try XCTUnwrap(view.textBox(element))
                let line = try XCTUnwrap(box.lines.last)
                count += 1
                XCTAssertTrue(box.truncated)
                let text = (box.string as String).components(separatedBy: "\n")[0] + "\u{2026}"
                let expected = LoomCoreTextBackend.Label(text, font: view.textSystem.cachedFont(FontSpec(size: 13))).line
                XCTAssertEqual(LoomTypesetter.lineWidth(line), LoomTypesetter.lineWidth(expected), accuracy: 0.5)
            }
        }
        XCTAssertEqual(count, 40)
    }
}
