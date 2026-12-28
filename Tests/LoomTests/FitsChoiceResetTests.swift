import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class FitsChoiceResetTests: XCTestCase {
    final class Measurer: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            let size = element.effectiveFont.size ?? 13
            return CGSize(width: min(CGFloat(element.style.text.count) * size / 2, maxWidth), height: size + 4)
        }
        func textBrokeLines(_ element: Element) -> Bool? { false }
        func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
        func firstBaseline(_ element: Element) -> CGFloat? { nil }
    }

    func testEmptiedFitsDropsItsChoice() throws {
        let runtime = try loomRuntime("""
        state c0 = 2
        VStack {
        ViewThatFits {
        for i in range(c0) {
        VStack {
        Text("two words")
        }.frame(width: 60)
        Circle()
        }
        }.frame(width: "50%")
        }
        """)
        let engine = LoomHostLayout(measurer: Measurer())
        let size = CGSize(width: 90, height: 800)
        engine.placePage(runtime, in: size)
        func fits(_ e: Element) -> Element? {
            if e.kind == .fits { return e }
            for c in e.children { if let f = fits(c) { return f } }
            return nil
        }
        let view = try XCTUnwrap(fits(runtime.root))
        XCTAssertEqual(view.fitsChoice, 1)
        runtime.set("c0", .int(0))
        _ = runtime.flush()
        engine.placePage(runtime, in: size)
        XCTAssertEqual(view.layoutChildren.count, 0)
        XCTAssertEqual(view.fitsChoice, 0)
    }
}
