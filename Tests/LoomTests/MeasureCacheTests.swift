import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class MeasureCacheTests: XCTestCase {
    final class WordMeasurer: TextMeasurer {
        var calls = 0
        var onText: ((Element, CGFloat) -> Void)?

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            calls += 1
            onText?(element, maxWidth)
            let size = element.effectiveFont.size ?? 13
            let advance = size / 2
            var lines: CGFloat = 1, line: CGFloat = 0, widest: CGFloat = 0
            for word in element.style.text.split(separator: " ") {
                let w = CGFloat(word.count) * advance
                if line == 0 {
                    line = w
                } else if line + advance + w <= maxWidth {
                    line += advance + w
                } else {
                    widest = max(widest, line)
                    lines += 1
                    line = w
                }
            }
            widest = max(widest, line)
            return CGSize(width: min(widest, maxWidth).rounded(.up), height: lines * (size + 4))
        }

        func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
    }

    private struct Generator {
        var state: UInt64

        mutating func next(_ upperBound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(upperBound))
        }
    }

    static let source = """
    state tick = 0
    state wide = false
    state big = false
    state count = 3
    state label = "alpha"
    VStack(spacing: 4) {
        HStack {
            Text("\\(label) \\(tick)")
            Text("beta gamma delta").font(size: big ? 18 : 13)
            Spacer()
            Text("x")
        }
        HStack {
            Text("a long sentence that will need to wrap in narrow widths \\(tick % 7)")
            Text("tail words here").priority(1)
        }.padding(6)
        ViewThatFits {
            HStack { Text("first option is wide"); Text("really wide indeed") }
            VStack { Text("first option"); Text("stacked") }
        }
        HStack {
            ZStack {
                Circle().frame(width: 20, height: 20)
                Text("\\(tick % 100)").padding(h: 2)
            }
            VStack(align: .leading) {
                Text("name \\(label)").font(size: big ? 15 : 13)
                Text("status line that can wrap \\(wide ? "with more words" : "")")
            }
            Spacer()
        }
        for i in range(count) {
            HStack {
                VStack(align: .leading) {
                    Text("row \\(i) title")
                    Text("subtitle \\(wide ? "wider text" : "s")")
                }
                Spacer()
                Text("\\(i * tick % 13)")
            }
        }
        Text("fixed width").frame(width: wide ? 80 : 60)
        HStack {
            Text("one two three")
            Text("four five six seven")
        }.frame(maxWidth: wide ? 300 : 150)
        Text("centered words that wrap").frame(maxWidth: .infinity).padding(h: big ? 20 : 8)
        VStack(spacing: 2) {
            Text("tinted \\(label)").foreground(tick % 2 == 0 ? .red : .blue)
            HStack { Text(tick % 3 == 0 ? "a bb ccc dddd eeeee" : "a b") }.frame(maxWidth: .infinity)
            VStack {
                Text("nested \\(tick % 4 == 0 ? "row with several words" : "row")").opacity(wide ? 0.5 : 1)
                Text("steady words here")
            }.background(big ? .red : .blue)
        }.padding(3)
    }
    """

    private func frames(_ e: Element, _ out: inout [CGRect]) {
        out.append(e.frame)
        for c in e.children { frames(c, &out) }
    }

    private func freshFrames(_ document: Document, _ state: [String: Value], _ size: CGSize) -> [CGRect] {
        guard let fresh = LoomHeadlessPage.open(document: document, initialState: state, trust: .untrusted) else { XCTFail("Could not open reference page"); return [] }
        LoomHostLayout(measurer: WordMeasurer()).placePage(fresh, in: size)
        var out: [CGRect] = []
        frames(fresh.root, &out)
        return out
    }

    func testElementStaysWithinItsMallocClass() {
        #if canImport(ObjectiveC)
        XCTAssertLessThanOrEqual(class_getInstanceSize(Element.self), 592)
        #endif
    }

    func testAMorphBetweenTwoSizesMeasuresNothingAfterTheFirstRoundTrip() throws {
        let document = try LoomCompiler.compile("""
        state open = false
        VStack(align: .leading) {
            VStack(spacing: 4) {
                for i in range(0, 12) {
                    Text("Item \\(i) with a few words").frame(maxWidth: .infinity)
                }
            }
            .padding(12)
            .frame(width: open ? 360 : 120, height: open ? 600 : 200)
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let measurer = WordMeasurer()
        let engine = LoomHostLayout(measurer: measurer)
        let size = CGSize(width: 400, height: 800)
        engine.placePage(runtime, in: size)
        var warm = 0
        for step in 0..<8 {
            runtime.set("open", .bool(step % 2 == 0))
            _ = runtime.flush()
            if step == 1 { warm = engine.measureCount }
            engine.placePage(runtime, in: size)
            var a: [CGRect] = []
            frames(runtime.root, &a)
            XCTAssertEqual(a, freshFrames(document, ["open": .bool(step % 2 == 0)], size), "step \(step)")
        }
        XCTAssertEqual(engine.measureCount - warm, 2 * 7, "per toggle only the marked panel and its parent are measured; its twelve texts are not")
    }

    func testAlternatingWidthsAreMostlyAnsweredFromTheCache() throws {
        let document = try LoomCompiler.compile(MeasureCacheTests.source)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let engine = LoomHostLayout(measurer: WordMeasurer())
        let widths: [CGFloat] = [400, 180]
        engine.placePage(runtime, in: CGSize(width: widths[0], height: 900))
        let cold = engine.measureCount
        engine.placePage(runtime, in: CGSize(width: widths[1], height: 900))
        let warm = engine.measureCount
        for round in 0..<6 {
            let size = CGSize(width: widths[round % widths.count], height: 900)
            engine.placePage(runtime, in: size)
            var a: [CGRect] = []
            frames(runtime.root, &a)
            XCTAssertEqual(a, freshFrames(document, [:], size), "width \(size.width)")
        }
        XCTAssertLessThan((engine.measureCount - warm) * 10, cold * 6, "six alternations cost less than a tenth of a cold layout each")
    }

    func testTheMostRecentAnswerStaysInline() throws {
        let runtime = try loomRuntime("""
        VStack { Text("one two three four five six") }
        """)
        let engine = LoomHostLayout(measurer: WordMeasurer())
        let stack: Element = runtime.root
        let p1 = CGSize(width: 60, height: CGFloat.infinity)
        let p2 = CGSize(width: 90, height: CGFloat.infinity)
        let p3 = CGSize(width: 120, height: CGFloat.infinity)
        let p4 = CGSize(width: 150, height: CGFloat.infinity)
        let a1 = engine.probe(runtime, stack, p1), a2 = engine.probe(runtime, stack, p2), a3 = engine.probe(runtime, stack, p3)
        XCTAssertNotEqual(a1, a3)
        let measured = engine.measureCount
        XCTAssertEqual(engine.probe(runtime, stack, p1), a1)
        XCTAssertEqual(stack.measuredFor, p1)
        XCTAssertEqual(stack.measured, a1)
        XCTAssertEqual(engine.probe(runtime, stack, p3), a3)
        XCTAssertEqual(stack.measuredFor, p3)
        XCTAssertEqual(engine.probe(runtime, stack, p2), a2)
        XCTAssertEqual(stack.measured, a2)
        XCTAssertEqual(engine.measureCount, measured)
        _ = engine.probe(runtime, stack, p4)
        XCTAssertEqual(stack.measuredFor, p4)
        let afterFourth = engine.measureCount
        XCTAssertEqual(engine.probe(runtime, stack, p2), a2)
        XCTAssertEqual(engine.probe(runtime, stack, p3), a3)
        XCTAssertEqual(engine.measureCount, afterFourth, "the two most recent older answers survive")
        XCTAssertEqual(engine.probe(runtime, stack, p1), a1)
        XCTAssertGreaterThan(engine.measureCount, afterFourth, "the least recent answer was evicted")
    }

    func testInvalidationForgetsEveryEntry() throws {
        let document = try LoomCompiler.compile("""
        state big = false
        state words = "one two three four"
        VStack { Text(words).font(size: big ? 20 : 13) }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let engine = LoomHostLayout(measurer: WordMeasurer())
        let narrow = CGSize(width: 50, height: 900), wide = CGSize(width: 300, height: 900)
        engine.placePage(runtime, in: narrow)
        engine.placePage(runtime, in: wide)
        let warm = engine.measureCount
        engine.placePage(runtime, in: narrow)
        engine.placePage(runtime, in: wide)
        XCTAssertEqual(engine.measureCount, warm)
        let changes: [(String, Value)] = [("big", .bool(true)), ("words", .string("five six")), ("big", .bool(false))]
        for (name, value) in changes {
            runtime.set(name, value)
            _ = runtime.flush()
            var state: [String: Value] = [:]
            for slot in ["big", "words"] { state[slot] = runtime.value(of: slot) }
            for (i, size) in [narrow, wide, narrow].enumerated() {
                let before = engine.measureCount
                engine.placePage(runtime, in: size)
                if i < 2 {
                    XCTAssertGreaterThan(engine.measureCount, before, "\(name) at \(size.width) after the change")
                } else {
                    XCTAssertEqual(engine.measureCount, before, "\(name) at \(size.width) cached again")
                }
                var a: [CGRect] = []
                frames(runtime.root, &a)
                XCTAssertEqual(a, freshFrames(document, state, size), "\(name) at \(size.width)")
            }
        }
        runtime.root.invalidateSubtreeLayout()
        XCTAssertNil(runtime.root.measuredFor)
        XCTAssertTrue(runtime.root.subtreeNeedsLayout)
        let before = engine.measureCount
        engine.placePage(runtime, in: wide)
        XCTAssertGreaterThan(engine.measureCount, before)
        runtime.invalidateAllLayout()
        runtime.root.forEachInSubtree { XCTAssertNil($0.measuredFor) }
    }

    func testRandomWidthsAndChangesLayOutLikeAFreshRuntime() throws {
        let document = try LoomCompiler.compile(MeasureCacheTests.source)
        let seeds = Int(ProcessInfo.processInfo.environment["MEASURE_FUZZ_SEEDS"] ?? "") ?? 12
        for seed in 0..<seeds {
            try fuzz(document, seed: UInt64(seed))
        }
    }

    private func fuzz(_ document: Document, seed: UInt64) throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let engine = LoomHostLayout(measurer: WordMeasurer())
        let widths: [CGFloat] = [120, 175.5, 260, 400]
        var size = CGSize(width: 260, height: 1200)
        engine.placePage(runtime, in: size)
        var generator = Generator(state: 0x5eed_cafe_f00d_1234 &+ seed &* 0x9e37_79b9_7f4a_7c15)
        let names = ["tick", "wide", "big", "count", "label"]
        var hits = 0
        for step in 0..<600 {
            switch generator.next(7) {
            case 0, 1: size.width = widths[generator.next(widths.count)]
            case 2: runtime.set("wide", .bool(!(runtime.value(of: "wide")?.isTruthy ?? false)))
            case 3: runtime.set("big", .bool(!(runtime.value(of: "big")?.isTruthy ?? false)))
            case 4: runtime.set("count", .int(generator.next(5)))
            case 5: runtime.set("label", .string(["alpha", "be", "gamma delta epsilon"][generator.next(3)]))
            default: runtime.set("tick", .int(generator.next(1000)))
            }
            _ = runtime.flush()
            let before = engine.measureCount
            engine.placePage(runtime, in: size)
            if engine.measureCount == before { hits += 1 }
            settle(runtime.root)
            var state: [String: Value] = [:]
            for name in names { state[name] = runtime.value(of: name) }
            var a: [CGRect] = []
            frames(runtime.root, &a)
            let b = freshFrames(document, state, size)
            XCTAssertEqual(a, b, "seed \(seed) step \(step)")
            if a != b { break }
        }
        XCTAssertGreaterThan(hits, 0)
    }

    func testAPaintChangeBesideABoundaryStillForgetsTheAncestorsOtherWidths() throws {
        let document = try LoomCompiler.compile("""
        state step = 0
        VStack {
            VStack {
                Text("paint").foreground(step > 0 ? .red : .blue)
                HStack { Text(step > 0 ? "a bb ccc dddd eeeee ffffff" : "a") }.frame(maxWidth: .infinity)
                Text("below")
            }.padding(4)
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let engine = LoomHostLayout(measurer: WordMeasurer())
        let narrow = CGSize(width: 60, height: 800), wide = CGSize(width: 400, height: 800)
        engine.placePage(runtime, in: narrow)
        engine.placePage(runtime, in: wide)
        engine.placePage(runtime, in: narrow)
        engine.placePage(runtime, in: wide)
        runtime.set("step", .int(1))
        _ = runtime.flush()
        for size in [wide, narrow, wide] {
            engine.placePage(runtime, in: size)
            var a: [CGRect] = []
            frames(runtime.root, &a)
            XCTAssertEqual(a, freshFrames(document, ["step": .int(1)], size), "at \(size.width)")
        }
    }

    func testATextIsMeasuredOncePerChangeAtItsWidth() throws {
        let runtime = try loomRuntime("""
        state count = 0
        Text("\\(count)")
        """)
        let measurer = WordMeasurer()
        let engine = LoomHostLayout(measurer: measurer)
        let size = CGSize(width: 400, height: 800)
        engine.placePage(runtime, in: size)
        for n in 1...20 {
            runtime.set("count", .int(n))
            _ = runtime.flush()
            let before = measurer.calls
            engine.placePage(runtime, in: size)
            XCTAssertEqual(measurer.calls - before, 1, "update \(n)")
            XCTAssertEqual(runtime.root.textMeasureWidth, 400)
        }
    }

    func testPlacementMeasuresATextAgainAfterAnyChangeOrAtAnotherWidth() throws {
        let runtime = try loomRuntime("""
        state color = false
        VStack { Text("some words to wrap").foreground(color ? .red : .blue).frame(maxWidth: .infinity) }
        """)
        let measurer = WordMeasurer()
        let engine = LoomHostLayout(measurer: measurer)
        let text = runtime.root.children[0]
        var placed: [CGFloat] = []
        measurer.onText = { e, w in if e === text { placed.append(w) } }
        engine.placePage(runtime, in: CGSize(width: 300, height: 800))
        XCTAssertEqual(placed, [300], "measured once, placed at the measured width")
        placed = []
        engine.placePage(runtime, in: CGSize(width: 40, height: 800))
        XCTAssertEqual(placed, [40])
        placed = []
        engine.placePage(runtime, in: CGSize(width: 300, height: 800))
        XCTAssertEqual(placed, [300], "a cache hit at 300 still asks the measurer for its layout at 300")
        runtime.set("color", .bool(true))
        _ = runtime.flush()
        XCTAssertTrue(text.textMeasureWidth.isNaN, "a mark forgets the measured width")
        text.frame.size.height += 1
        placed = []
        engine.place(runtime, text, CGRect(origin: text.frame.origin, size: CGSize(width: text.frame.width, height: text.frame.height - 1)))
        XCTAssertEqual(placed.count, 1)
    }

    func testAMeasurerThatInvalidatesDuringTheCallLeavesNoWidthBehind() throws {
        let runtime = try loomRuntime("""
        VStack { Text("one two") }
        """)
        let measurer = WordMeasurer()
        let engine = LoomHostLayout(measurer: measurer)
        let text = runtime.root.children[0]
        var invalidate = true
        measurer.onText = { e, _ in
            if invalidate, e === text {
                invalidate = false
                e.invalidateLayout()
            }
        }
        _ = engine.probe(runtime, text, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertTrue(text.textMeasureWidth.isNaN)
        var nested = true
        measurer.onText = { e, _ in
            if nested, e === text {
                nested = false
                _ = engine.probe(runtime, text, CGSize(width: 10, height: CGFloat.infinity))
            }
        }
        text.invalidateLayout()
        _ = engine.probe(runtime, text, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertTrue(text.textMeasureWidth.isNaN)
    }
}
