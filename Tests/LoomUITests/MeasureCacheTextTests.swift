import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

#if !LOOM_NO_SWIFT_ENGINE
final class MeasureCacheTextTests: XCTestCase {
    static let source = """
    state tick = 0
    state wide = false
    state big = false
    VStack(spacing: 4) {
        HStack {
            Text("Привет \\(tick)")
            Text("مرحبا بالعالم \\(tick % 5)").font(size: big ? 17 : 13)
            Spacer()
            Text("12:3\\(tick % 10)")
        }
        HStack {
            Text("Emoji 👩‍👩‍👧‍👦 and ‘quotes’ — e\\u{301}te\\u{301} wraps \\(wide ? "with more words here" : "")")
            Text("tail words").priority(1)
        }.padding(6)
        ViewThatFits {
            HStack { Text("first option is wide"); Text("שלום עולם") }
            VStack { Text("first"); Text("stacked") }
        }
        for i in range(3) {
            HStack {
                VStack(align: .leading) {
                    Text("row \\(i) title")
                    Text("subtitle that can wrap \\(wide ? "wider" : "")")
                }
                Spacer()
                Text("\\(i * tick % 13)")
            }
        }
        Text("centered words that wrap across several lines").frame(maxWidth: .infinity).padding(h: big ? 20 : 8)
    }
    """

    private struct Generator {
        var state: UInt64

        mutating func next(_ upperBound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(upperBound))
        }
    }

    private func texts(_ e: Element, _ out: inout [Element]) {
        if e.kind == .text { out.append(e) }
        for c in e.children where !c.style.hidden { texts(c, &out) }
    }

    private func frames(_ e: Element, _ out: inout [CGRect]) {
        out.append(e.frame)
        for c in e.children { frames(c, &out) }
    }

    private func textSystem() -> TextSystem {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        return system
    }

    func testTextSystemReportsBreaksAndServesASingleLineStack() throws {
        let document = try LoomCompiler.compile("""
        VStack { Text("short words with spaces") }
        """)
        let runtime = LoomRuntime(document: document)
        let system = textSystem()
        let engine = LayoutEngine(measurer: system)
        let text = try XCTUnwrap(runtime.root.layoutChildren.first)
        let wide = engine.size(runtime.root, CGSize(width: 500, height: 600))
        XCTAssertEqual(system.textBrokeLines(text), false)
        let before = engine.measureCount
        XCTAssertEqual(engine.size(runtime.root, CGSize(width: wide.width, height: 600)), wide)
        XCTAssertEqual(engine.measureCount, before)
        let narrow = engine.size(runtime.root, CGSize(width: 64, height: 600))
        XCTAssertGreaterThan(narrow.height, wide.height)
        XCTAssertEqual(system.textBrokeLines(text), true)
    }

    func testTextBoxesServeTheirFramesLikeAFreshLayout() throws {
        let document = try LoomCompiler.compile(MeasureCacheTextTests.source)
        let runtime = LoomRuntime(document: document)
        let engine = LayoutEngine(measurer: textSystem())
        let widths: [CGFloat] = [140, 220.5, 320, 420]
        var size = CGSize(width: 320, height: 1400)
        engine.layout(runtime.root, in: size)
        var generator = Generator(state: 0x1dea_5eed)
        for step in 0..<160 {
            switch generator.next(5) {
            case 0, 1: size.width = widths[generator.next(widths.count)]
            case 2: runtime.set("wide", .bool(!(runtime.value(of: "wide")?.isTruthy ?? false)))
            case 3: runtime.set("big", .bool(!(runtime.value(of: "big")?.isTruthy ?? false)))
            default: runtime.set("tick", .int(generator.next(1000)))
            }
            _ = runtime.flush()
            engine.layout(runtime.root, in: size)
            var state: [String: Value] = [:]
            for name in ["tick", "wide", "big"] { state[name] = runtime.value(of: name) }
            let fresh = LoomRuntime(document: document, initialState: state)
            LayoutEngine(measurer: textSystem()).layout(fresh.root, in: size)
            var a: [CGRect] = [], b: [CGRect] = []
            frames(runtime.root, &a)
            frames(fresh.root, &b)
            XCTAssertEqual(a, b, "step \(step)")
            var mine: [Element] = [], theirs: [Element] = []
            texts(runtime.root, &mine)
            texts(fresh.root, &theirs)
            XCTAssertEqual(mine.count, theirs.count)
            for (x, y) in zip(mine, theirs) where x.frame.width > 0 {
                let inner = max(0, x.frame.width - x.style.padding.horizontal)
                let box = try XCTUnwrap(x.textLayout as? TextBox, "step \(step) \(x.style.text)")
                let other = try XCTUnwrap(y.textLayout as? TextBox)
                XCTAssertTrue(box.serves(max(0, inner.rounded(.down))), "step \(step) \(x.style.text) at \(inner)")
                XCTAssertEqual(box.size, other.size, "step \(step) \(x.style.text)")
                XCTAssertEqual(box.drawnGlyphs, other.drawnGlyphs, "step \(step) \(x.style.text)")
            }
            if a != b { break }
        }
    }

    static let morph = """
    state w = 120
    VStack(align: .leading) {
        VStack(spacing: 4) {
            for i in range(0, 20) {
                Text("Item \\(i)").frame(maxWidth: .infinity)
            }
        }
        .padding(12)
        .frame(width: w, height: 600)
    }
    """

    func testAMorphingPanelShapesNoTextAfterItsFirstFrame() throws {
        let document = try LoomCompiler.compile(MeasureCacheTextTests.morph)
        let runtime = LoomRuntime(document: document)
        let system = textSystem()
        let engine = LayoutEngine(measurer: system)
        let size = CGSize(width: 400, height: 800)
        engine.layout(runtime.root, in: size)
        let layouts = system.layouts
        XCTAssertGreaterThanOrEqual(layouts, 20)
        var placed = 0
        var widths: [Double] = []
        for step in 0...40 { widths.append(120 + 6 * Double(step)) }
        let sweep: [Double] = widths + Array(widths.reversed()) + widths
        for width in sweep {
            runtime.set("w", .double(width))
            _ = runtime.flush()
            engine.layout(runtime.root, in: size)
            var mine: [Element] = []
            texts(runtime.root, &mine)
            for text in mine {
                let box = try XCTUnwrap(text.textLayout as? TextBox)
                XCTAssertTrue(box.serves(max(0, text.frame.width.rounded(.down))), "\(text.style.text) at \(text.frame.width)")
                placed += 1
            }
        }
        XCTAssertEqual(placed, 20 * 123)
        XCTAssertEqual(system.layouts, layouts)
    }
}
#endif
