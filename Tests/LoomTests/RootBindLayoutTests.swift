import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class RootBindLayoutTests: XCTestCase {
    private final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 30, height: 16) }
        func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
    }

    private func frames(_ body: String, of window: CGSize = CGSize(width: 300, height: 400)) throws -> [CGRect] {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("state n = 0\ncomponent Card() {\n\(body)\n}\nCard()"), trust: .untrusted))
        let engine = LoomHostLayout(measurer: Measurer())
        var frames = [CGRect(origin: .zero, size: engine.measurePage(runtime, CGSize(width: window.width, height: .infinity)))]
        engine.placePage(runtime, in: window)
        func walk(_ element: Element) {
            if !element.kind.isTransparent { frames.append(element.frame) }
            element.children.forEach(walk)
        }
        walk(runtime.root)
        return frames
    }

    func testALetAboveTheRootViewKeepsItsPlace() throws {
        let column = "Rect().frame(width: 50, height: SIDE).background(\"#ff0000\")\nSpacer()"
        let plain = try frames("VStack(spacing: 0, alignment: .leading) {\n\(column.replacingOccurrences(of: "SIDE", with: "20 + n"))\n}")
        XCTAssertEqual(plain.dropFirst(), [CGRect(x: 0, y: 0, width: 300, height: 400), CGRect(x: 0, y: 0, width: 50, height: 20), CGRect(x: 0, y: 20, width: 0, height: 380)])
        let inner = column.replacingOccurrences(of: "SIDE", with: "a")
        XCTAssertEqual(try frames("let a = 20 + n\nVStack(spacing: 0, alignment: .leading) {\n\(inner)\n}"), plain)
        XCTAssertEqual(try frames("VStack(spacing: 0, alignment: .leading) {\nlet a = 20 + n\n\(inner)\n}"), plain)
    }

    func testEveryRootIsLaidOutAsWithoutTheLet() throws {
        let roots = [
            "HStack(spacing: 4) { Rect().frame(width: 50, height: 20)\nText(\"a\") }",
            "ZStack(alignment: .topLeading) { Rect().frame(width: 50, height: 20) }.frame(width: 80, height: 60).padding(6)",
            "ZStack { Rect().frame(width: 50, height: 20) }.frame(maxWidth: .infinity)",
            "ScrollView { Rect().frame(width: 50, height: 900) }",
            "Text(\"a\").padding(4)",
            "Rect().frame(width: 50, height: 20)",
            "if n == 0 { Rect().frame(width: 50, height: 20) } else { Text(\"a\") }",
        ]
        for root in roots {
            for window in [CGSize(width: 300, height: 400), CGSize(width: 40, height: 30)] {
                let plain = try frames(root, of: window)
                XCTAssertEqual(try frames("let a = n + 1\n" + root, of: window), plain, root)
                XCTAssertEqual(try frames("let a = n + 1\nlet b = a + n\n" + root, of: window), plain, root)
            }
        }
    }

    func testSeveralViewsBelowTheLetStayCentered() throws {
        let frames = try frames("let a = 20 + n\nRect().frame(width: 50, height: a)\nRect().frame(width: 10, height: 10)")
        XCTAssertEqual(Array(frames.dropFirst()), [CGRect(x: 125, y: 190, width: 50, height: 20), CGRect(x: 145, y: 195, width: 10, height: 10)])
    }
}
