@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FieldLineTests: DesktopTextTestCase {
    private func layout(_ text: String, _ modifiers: String) throws -> (element: Element, layout: FieldLayout) {
        let source = "state text = \"\(text)\"\nVStack { TextField(\"Name\", text: $text)\(modifiers).id(\"name\").frame(width: 200) }"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 240, height: 300), state: [:])
        screen.frame(screen.size, scale: 1, time: 0)
        screen.wakeHostedPage()
        let element = try XCTUnwrap(screen.element(withId: "name"))
        return (element, FieldLayout(element, screen.type, field: nil, texts: screen.painter.texts))
    }

    func testLinesFollowTheRoundedMetricsOfTheirFont() throws {
        for size in [11, 13, 15, 17, 20, 22] {
            for lines in 1...3 {
                let (element, layout) = try layout(Array(repeating: "Hg", count: lines).joined(separator: "\\n"), ".lineLimit(3).font(size: \(size))")
                let metrics = layout.block.layout, line = LoomFieldLine(ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent))
                XCTAssertEqual(element.frame.height, LoomFieldLine.fieldHeight(lines: lines, advance: line.advance), "\(size) \(lines)")
                XCTAssertEqual(layout.block.baselines, (0..<lines).map { Double(line.baseline + CGFloat($0) * line.advance) }, "\(size) \(lines)")
                XCTAssertEqual(layout.overflow, 0)
            }
            for text in ["Hello", ""] {
                let layout = try layout(text, ".font(size: \(size))").layout, metrics = layout.block.layout
                let line = LoomFieldLine(ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent))
                XCTAssertEqual(layout.top + layout.block.baselines[0], Double((layout.area.height - line.height) / 2 + layout.area.minY + line.baseline), accuracy: 0.001, "\(size) \(text)")
            }
        }
    }

    #if os(macOS)
    func testOneLineStandsWhereAppKitPutsIt() throws {
        for (size, baseline) in [(11, 18.0), (13, 19), (15, 19.5), (16, 19.5), (17, 20), (20, 21), (22, 22)] {
            for text in ["Hello", ""] {
                let layout = try layout(text, ".font(size: \(size))").layout
                XCTAssertEqual(layout.top + layout.block.baselines[0], baseline, accuracy: 0.001, "\(size) \(text)")
            }
        }
    }

    func testAFieldGrowsByTheLinesOfAppKit() throws {
        for (size, heights) in [(13, [28.0, 44, 60]), (15, [30, 48, 66]), (17, [32, 52, 72]), (20, [35, 58, 81])] {
            for (lines, height) in heights.enumerated() {
                let (element, layout) = try layout(Array(repeating: "Hg", count: lines + 1).joined(separator: "\\n"), ".lineLimit(3).font(size: \(size))")
                XCTAssertEqual(Double(element.frame.height), height, "\(size) \(lines + 1)")
                XCTAssertEqual(layout.overflow, 0)
            }
        }
    }
    #endif

    func testTheNextLineDoesNotShowUnderTheLastOne() throws {
        func shot(_ text: String) throws -> Data {
            try PaintStage("state text = \"\(text)\"\nVStack { TextField(\"Name\", text: $text).lineLimit(2).fillWidth() }", CGSize(width: 160, height: 60)).shot()
        }
        XCTAssertEqual(try shot("One\\nTwo\\nThree"), try shot("One\\nTwo"))
    }
}
