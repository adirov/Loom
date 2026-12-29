import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LayoutOptimizationTests: XCTestCase {
    func testEmptyGridsHaveNoTrailingOverlap() throws {
        for grid in ["Grid(columns: 2, spacing: -6)", "LazyGrid(columns: 2, rowSpacing: -6)"] {
            let rt = LoomRustSession(document: try LoomCompiler.compile("""
            state show = false
            \(grid) {
                if show { Rect().frame(height: 20) }
            }
            """))
            let engine = LoomHostLayout(measurer: FixedMeasurer())
            for visible in [false, true, false] {
                rt.set("show", .bool(visible))
                _ = rt.flush()
                engine.placePage(rt, in: CGSize(width: 200, height: CGFloat.infinity), realizedRowsOnly: true)
                XCTAssertEqual(rt.root.frame.height, visible ? 20 : 0, grid)
            }
        }
    }

    private final class Measurer: TextMeasurer {
        var onText: ((Element, CGFloat) -> Void)?
        var onImage: ((Element) -> Void)?

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            onText?(element, maxWidth)
            let width = CGFloat(element.style.text.utf8.count) * 7.25
            if width <= maxWidth { return CGSize(width: width, height: 13.5) }
            return CGSize(width: maxWidth, height: 13.5 * (width / max(1, maxWidth)).rounded(.up))
        }

        func imageSize(_ element: Element) -> CGSize {
            onImage?(element)
            return CGSize(width: 19.5, height: 16.25)
        }

        func firstBaseline(_ element: Element) -> CGFloat? {
            element.style.text.hasPrefix("!") ? nil : 9.25
        }
    }

    private struct Generator {
        var state: UInt64 = 0xe222031244eadc16

        mutating func next(_ upperBound: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 32) % UInt64(upperBound))
        }
    }

    private static let source = #"""
    state tick = 0
    state hide = false
    state wide = false
    state count = 3
    state packing = "start"
    VStack(spacing: 2.25, alignment: .leading) {
        for i in range(count) key i {
            VStack(spacing: 1.5, alignment: .trailing) {
                HStack(spacing: 2.5, alignment: .firstBaseline) {
                    Text("label \(i) \(tick)").priority(2).margin(top: 0.25, leading: 0.5)
                    VStack(spacing: 0.75) { Text("!\(tick % 7)"); Text("detail detail detail") }
                    Spacer().frame(width: 1.25)
                    Image("icon").alignSelf(.bottom)
                }
                ZStack(alignment: .bottomTrailing) {
                    Rect().frame(width: "75%", height: 6.5).margin(h: -0.5, v: 0.25)
                    Text("café \(tick % 2)").alignSelf(.topLeading).hidden(hide && i == 0)
                }.frame(minWidth: 17, maxWidth: 100, minHeight: 9)
                if i % 2 == 0 {
                    HStack(spacing: 1.25) {
                        Text("\(tick % 9)").grow(2)
                        Spacer()
                        Rect().frame(width: "25%", height: 3.25)
                    }.frame(maxWidth: .infinity)
                }
            }.padding(h: 1.25, v: 0.75)
        }
        Grid(columns: 3, spacing: 2.75) {
            Text("Grid \(tick)")
            Rect().frame(height: 7.5).hidden(hide)
            Text("two words")
            Text("tail")
        }
        Wrap(spacing: 2.5) {
            Text("alpha \(tick % 11)")
            Text("beta")
            Text("gamma!")
            Image("token").margin(1.25)
        }
        ViewThatFits {
            Text("wide \(tick)").frame(minWidth: wide ? 300 : 32)
            Text("narrow")
        }
        VStack(spacing: 2, justify: packing) {
            Text("A")
            Rect().frame(height: "20%")
        }.frame(height: 43.25)
        VStack(spacing: 1.25) {
            Text("start")
            Spacer().frame(height: 3.75)
            Spacer()
            Rect().frame(maxHeight: .infinity).grow(2)
        }.frame(height: 40.5)
        ScrollView(.horizontal) {
            HStack(spacing: 2.25) {
                Text("wide \(tick)")
                Spacer().frame(width: 3.5)
                Spacer()
                Text("end").grow()
            }
        }.frame(height: 19.75)
    }
    """#

    private func assertFrame(_ actual: CGRect, _ expected: CGRect, at path: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(actual.origin.x.bitPattern, expected.origin.x.bitPattern, "\(path) x", file: file, line: line)
        XCTAssertEqual(actual.origin.y.bitPattern, expected.origin.y.bitPattern, "\(path) y", file: file, line: line)
        XCTAssertEqual(actual.size.width.bitPattern, expected.size.width.bitPattern, "\(path) width", file: file, line: line)
        XCTAssertEqual(actual.size.height.bitPattern, expected.size.height.bitPattern, "\(path) height", file: file, line: line)
    }

    private func assertLayout(_ actual: Element, _ expected: Element, at path: String) {
        let node = "\(path)/\(actual.kind)[\(actual.node)]"
        XCTAssertEqual(actual.kind, expected.kind, node)
        XCTAssertEqual(actual.node, expected.node, node)
        XCTAssertEqual(actual.style.hidden, expected.style.hidden, node)
        guard !actual.style.hidden else { return }
        assertFrame(actual.frame, expected.frame, at: node)
        if actual.kind == .fits {
            XCTAssertEqual(actual.fitsChoice, expected.fitsChoice, node)
        }
        if actual.kind == .scroll || actual.kind == .hscroll {
            XCTAssertEqual(actual.scrollOffset.x.bitPattern, expected.scrollOffset.x.bitPattern, "\(node) scroll x")
            XCTAssertEqual(actual.scrollOffset.y.bitPattern, expected.scrollOffset.y.bitPattern, "\(node) scroll y")
            XCTAssertEqual(actual.contentSize.width.bitPattern, expected.contentSize.width.bitPattern, "\(node) content width")
            XCTAssertEqual(actual.contentSize.height.bitPattern, expected.contentSize.height.bitPattern, "\(node) content height")
        }
        let children = actual.children
        let reference = expected.children
        XCTAssertEqual(children.count, reference.count, node)
        for (index, pair) in zip(children, reference).enumerated() {
            assertLayout(pair.0, pair.1, at: "\(node)/\(index)")
        }
    }

    private func clearDirty(_ element: Element) {
        element.dirty = []
        element.touched = false
        for child in element.children { clearDirty(child) }
    }

    func testRemovingMarginsRepositionsRowsWithUnchangedOuterSize() throws {
        let cases = [
            ("inset", 2), ("h: inset", 0), ("v: inset", 2),
            ("leading: inset", 0), ("trailing: inset", 0),
            ("top: inset", 1), ("bottom: inset", 1)
        ]
        let size = CGSize(width: 240, height: 72)
        for (margin, vertical) in cases {
            let runtime = try loomRuntime("""
            state inset = 10
            VStack(spacing: 0, alignment: .leading) {
                Rect().fillWidth().frame(height: 60 - \(vertical) * inset).margin(\(margin))
                Rect().frame(width: 70, height: 12)
            }
            """)
            let engine = LoomHostLayout(measurer: Measurer())
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            let row = runtime.root.layoutChildren[0]
            let original = row.frame
            for inset in [0, 10, 0] {
                clearDirty(runtime.root)
                runtime.set("inset", .int(inset))
                XCTAssertTrue(runtime.flush().needsLayout)
                engine.placePage(runtime, in: size, realizedRowsOnly: true)
                XCTAssertEqual(row.frame, inset == 0 ? CGRect(x: 0, y: 0, width: 240, height: 60) : original, margin)
                XCTAssertEqual(runtime.root.layoutChildren[1].frame.minY, 60, margin)
            }
        }
    }

    func testReplacingPercentHeightWithEqualPointsShrinksTheStack() throws {
        let document = try LoomCompiler.compile("""
        state percentage = true
        ZStack(alignment: .topLeading) {
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: percentage ? "50%" : 50)
            }
        }
        """)
        let size = CGSize(width: 200, height: 100)
        let runtime = LoomRustSession(document: document)
        let engine = LoomHostLayout(measurer: Measurer())
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let stack = runtime.root.layoutChildren[0]
        let row = stack.layoutChildren[0]
        for percentage in [false, true, false] {
            clearDirty(runtime.root)
            runtime.set("percentage", .bool(percentage))
            _ = runtime.flush()
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertEqual(stack.frame.height, percentage ? 100 : 50)
            XCTAssertEqual(row.frame.minY, percentage ? 25 : 0)
            XCTAssertEqual(row.frame.height, 50)
        }
    }

    func testClearingTextWidthSharesSpaceEvenWhenNaturalWidthIsUnchanged() throws {
        let document = try LoomCompiler.compile("""
        state fixed = true
        VStack {
            HStack(spacing: 0) {
                Text("Left").frame(width: fixed ? 29 : nil)
                Text("Last")
            }
        }
        """)
        let size = CGSize(width: 50, height: 100)
        let runtime = LoomRustSession(document: document)
        let engine = LoomHostLayout(measurer: Measurer())
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let row = runtime.root.layoutChildren[0]
        XCTAssertEqual(row.layoutChildren.map { $0.frame.width }, [29, 21])
        clearDirty(runtime.root)
        runtime.set("fixed", .bool(false))
        _ = runtime.flush()
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(row.layoutChildren.map { $0.frame.width }, [25, 25])
        XCTAssertEqual(row.layoutChildren[1].frame.minX, 25)
    }

    func testSubpixelRowResizesUpdateOffsetsFramesAndContentLength() throws {
        for (container, horizontal, columns) in [
            ("List(spacing: 0.5)", false, 1),
            ("List(.horizontal, spacing: 0.5)", true, 1),
            ("LazyGrid(columns: 2, spacing: 0, rowSpacing: 0.5)", false, 2)
        ] {
            let source = """
            state extent = 24
            state rows = range(100)
            ScrollView(\(horizontal ? ".horizontal" : "")) {
                \(container) {
                    for row in rows key row { Rect().frame(width: extent, height: extent) }
                }
            }
            """
            let runtime = LoomRustSession(document: try LoomCompiler.compile(source), trust: .app)
            let list = try XCTUnwrap(runtime.lazyForEaches.first)
            let layout = LoomHostLayout(measurer: Measurer())
            for index in 0..<100 { runtime.realize(list, row: index) }
            let last = try XCTUnwrap(list.lazyRows?[99]?.children.first)
            for extent in [24.0, 24.25, 24.375, 23.875, 24.0] {
                runtime.set("extent", .double(extent))
                _ = runtime.flush()
                layout.placePage(runtime, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)
                let end = CGFloat(99 / columns) * (extent + 0.5)
                XCTAssertEqual(list.rowOffsets[99], end, container)
                XCTAssertEqual(horizontal ? last.frame.minX : last.frame.minY, end, container)
                XCTAssertEqual(list.totalHeight, end + extent, container)
            }
        }
    }

    func testFractionalFirstRowReplacesTheLazyListEstimate() throws {
        for extent in [44.25, 0.125] {
            let source = """
            state rows = range(100)
            ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: \(extent)) } } }
            """
            let runtime = LoomRustSession(document: try LoomCompiler.compile(source), trust: .app)
            let list = try XCTUnwrap(runtime.lazyForEaches.first)
            let layout = LoomHostLayout(measurer: Measurer())
            let size = CGSize(width: 320, height: 480)
            layout.placePage(runtime, in: size, realizedRowsOnly: true)
            for index in [0, 1, 50, 99] { runtime.realize(list, row: index) }
            _ = runtime.flush()
            layout.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertEqual(list.rowOffsets[50], 50 * extent)
            XCTAssertEqual(list.rowOffsets[99], 99 * extent)
            XCTAssertEqual(list.totalHeight, 100 * extent)
        }
    }

    func testLazyListSpacingReflowsUnrealizedRowsAndPlacesExistingChildren() throws {
        for horizontal in [false, true] {
            for section in [false, true] {
                let source = """
                state gap = 0
                state rows = range(100)
                ScrollView(\(horizontal ? ".horizontal" : "")) {
                    List(\(horizontal ? ".horizontal, " : "")spacing: gap) {
                        \(section ? "Rect().frame(width: 15, height: 15)" : "")
                        for row in rows key row {
                            Rect().frame(width: 24, height: 24)
                        }
                    }
                }
                """
                let runtime = LoomRustSession(document: try Document(data: LoomCompiler.compile(source).encoded()), trust: .app)
                let list = try XCTUnwrap(runtime.lazyForEaches.first)
                let layout = LoomHostLayout(measurer: Measurer())
                _ = try XCTUnwrap(runtime.realize(list, row: 0))
                let last = try XCTUnwrap(runtime.realize(list, row: 99))
                let child = try XCTUnwrap(last.children.first)
                for gap in [0, 6, 2, 0] {
                    runtime.set("gap", .int(gap))
                    _ = runtime.flush()
                    layout.placePage(runtime, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)
                    let start = section ? 15 + gap : 0
                    let end = CGFloat(start + 99 * (24 + gap))
                    XCTAssertEqual(list.rowOffsets[55], CGFloat(start + 55 * (24 + gap)))
                    XCTAssertEqual(list.totalHeight, end + 24)
                    XCTAssertEqual(horizontal ? child.frame.minX : child.frame.minY, end)
                    XCTAssertEqual(list.children.count, 2)
                }
            }
        }
    }

    func testSeededMixedFramesMatchFreshLayout() throws {
        let document = try Document(data: LoomCompiler.compile(Self.source).encoded())
        var generator = Generator()
        var layouts = 0
        for width: CGFloat in [71.25, 186.75, 295.5] {
            let proposal = CGSize(width: width, height: .infinity)
            let runtime = LoomRustSession(document: document)
            let engine = LoomHostLayout(measurer: Measurer())
            engine.placePage(runtime, in: proposal, realizedRowsOnly: true)
            clearDirty(runtime.root)
            for step in 0..<48 {
                let values: [(String, Value)] = [
                    ("tick", .int(generator.next(320))),
                    ("hide", .bool(generator.next(3) == 0)),
                    ("wide", .bool(generator.next(2) == 0)),
                    ("count", .int(generator.next(6))),
                    ("packing", .string(["start", "end", "spaceBetween", "center", "other"][generator.next(5)]))
                ]
                for (name, value) in values { runtime.set(name, value) }
                let update = runtime.flush()
                if update.needsLayout {
                    layouts += 1
                    engine.placePage(runtime, in: proposal, realizedRowsOnly: true)
                }
                let fresh = LoomRustSession(document: document, initialState: Dictionary(uniqueKeysWithValues: values))
                LoomHostLayout(measurer: Measurer()).placePage(fresh, in: proposal, realizedRowsOnly: true)
                assertLayout(runtime.root, fresh.root, at: "width \(width), step \(step)")
                clearDirty(runtime.root)
            }
        }
        XCTAssertGreaterThan(layouts, 100)
    }

    func testSpacerStaysEmptyWhenAGrowingChildExhaustsTheStack() throws {
        for vertical in [false, true] {
            let axis = vertical ? "Height" : "Width"
            let stack = vertical ? "VStack" : "HStack"
            let document = try LoomCompiler.compile("""
            \(stack)(spacing: 2) {
                Rect().frame(min\(axis): 70).grow()
                Spacer()
                Rect().frame(\(axis.lowercased()): 12)
            }
            """)
            let runtime = LoomRustSession(document: try Document(data: document.encoded()))
            let engine = LoomHostLayout(measurer: Measurer())
            for (extent, space) in [(180, 82), (90, 4), (86, 0), (85, 0), (60, 0), (40, 0), (90, 4), (180, 82)] {
                engine.placePage(runtime, in: CGSize(width: extent, height: extent), realizedRowsOnly: true)
                let children = runtime.root.children
                let edge = vertical ? children[0].frame.maxY : children[0].frame.maxX
                let gap = children[1].frame.size
                let next = vertical ? children[2].frame.minY : children[2].frame.minX
                XCTAssertEqual(vertical ? gap.height : gap.width, CGFloat(space), "\(stack) \(extent)")
                XCTAssertEqual(next, edge + 4 + CGFloat(space), "\(stack) \(extent)")
            }
        }
    }

    func testSingleShrinkableChildUsesTheRoundedAvailableWidth() throws {
        let document = try LoomCompiler.compile("""
        HStack(spacing: 2.5) {
            Circle().frame(width: 20, height: 20)
            Text("long label").priority(2)
            Rect().frame(width: 10, height: 20)
        }.fillWidth()
        """)
        let runtime = LoomRustSession(document: document)
        let engine = LoomHostLayout(measurer: Measurer())
        var text: Element?
        runtime.root.forEachDescendant { if $0.kind == .text { text = $0 } }
        let label = try XCTUnwrap(text)

        engine.placePage(runtime, in: CGSize(width: 71.25, height: .infinity), realizedRowsOnly: true)
        XCTAssertEqual(label.frame.width, 36)

        engine.placePage(runtime, in: CGSize(width: 140, height: CGFloat.infinity), realizedRowsOnly: true)
        XCTAssertEqual(label.frame.width, 72.5)
    }

    func testViewThatFitsRedistributesHeightWhenAnyAlternativeBecomesFlexible() throws {
        let fixed = "Rect().frame(width: 30, height: 10)"
        let variants = [
            ("\(fixed).grow(flexible ? 1 : 0)", true),
            ("\(fixed).frame(maxHeight: flexible ? .infinity : nil)", true),
            ("\(fixed)\nRect().grow(1).hidden(!flexible)", false),
            ("\(fixed)\nif flexible { Rect().grow(1) }", false),
            ("\(fixed)\nSpacer().frame(height: flexible ? nil : 5)", false),
            ("\(fixed)\nViewThatFits { Rect().grow(flexible ? 1 : 0) }", false)
        ]
        let size = CGSize(width: 200, height: 100)
        for (alternatives, selectedGrows) in variants {
            let runtime = try loomRuntime("""
            state flexible = false
            VStack(spacing: 0) {
                ViewThatFits {
                    \(alternatives)
                }
                Spacer()
            }
            """)
            let engine = LoomHostLayout(measurer: Measurer())
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            let fits = runtime.root.layoutChildren[0]
            let spacer = runtime.root.layoutChildren[1]
            for flexible in [true, false, true] {
                clearDirty(runtime.root)
                runtime.set("flexible", .bool(flexible))
                XCTAssertTrue(runtime.flush().needsLayout, alternatives)
                engine.placePage(runtime, in: size, realizedRowsOnly: true)
                let height: CGFloat = flexible ? 50 : 10
                XCTAssertEqual(fits.frame.height, height, alternatives)
                XCTAssertEqual(fits.layoutChildren[0].frame.height, selectedGrows ? height : 10, alternatives)
                XCTAssertEqual(spacer.frame.minY, height, alternatives)
                XCTAssertEqual(spacer.frame.maxY, size.height, alternatives)
            }
        }
    }

    func testFitAlternativesKeepTheirFramesWhenHidden() throws {
        let runtime = try loomRuntime("""
        state wide = false
        state hide = false
        ViewThatFits {
            Text("a").frame(minWidth: wide ? 60 : 24).padding(h: 2)
            Text("bb").frame(minWidth: 16).hidden(hide)
        }
        """)
        let fits = try XCTUnwrap(runtime.root)
        XCTAssertEqual(fits.children.count, 2)
        let first = try XCTUnwrap(fits.children.first)
        let second = try XCTUnwrap(fits.children.last)
        let engine = LoomHostLayout(measurer: Measurer())
        let proposal = CGSize(width: 40, height: 20)
        let firstFrame = CGRect(x: 0, y: 0, width: 24, height: 13.5)
        let secondFrame = CGRect(x: 0, y: 0, width: 16, height: 13.5)

        engine.placePage(runtime, in: proposal, realizedRowsOnly: true)
        XCTAssertEqual(fits.fitsChoice, 0)
        assertFrame(first.frame, firstFrame, at: "first fit alternative")
        assertFrame(second.frame, .zero, at: "second fit alternative, unchosen")

        runtime.set("wide", .bool(true))
        XCTAssertTrue(runtime.flush().needsLayout)
        engine.placePage(runtime, in: proposal, realizedRowsOnly: true)
        XCTAssertEqual(fits.fitsChoice, 1)
        assertFrame(first.frame, .zero, at: "first fit alternative, unchosen")
        assertFrame(second.frame, secondFrame, at: "second fit alternative")

        runtime.set("hide", .bool(true))
        XCTAssertTrue(runtime.flush().needsLayout)
        engine.placePage(runtime, in: proposal, realizedRowsOnly: true)
        XCTAssertEqual(fits.fitsChoice, 0)
        XCTAssertTrue(second.style.hidden)
        assertFrame(first.frame, CGRect(x: 0, y: 0, width: 40, height: 13.5), at: "first fit alternative, clamped")
        assertFrame(second.frame, secondFrame, at: "second fit alternative, hidden")
    }

    func testTextCallbacksKeepTheirOrderAcrossReentrantMeasurementAndPlacement() throws {
        let runtime = try loomRuntime("""
        VStack {
            Text("outer").frame(width: 17.5).padding(h: 1.25)
            Text("inner")
        }
        """)
        let outer = runtime.root.children[0], inner = runtime.root.children[1]
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        var texts: [String] = []
        var widths: [CGFloat] = []
        var nested: CGSize?
        var placement: CGRect?
        let proposal = CGSize(width: 100, height: CGFloat.infinity)
        measurer.onText = { element, width in
            texts.append(element.style.text)
            widths.append(width)
            if element === outer, nested == nil { nested = engine.probe(runtime, inner, proposal) }
            if let placement = placement, element === outer {
                self.assertFrame(element.frame, placement, at: "outer placement callback")
                XCTAssertTrue(element.needsLayout)
                XCTAssertTrue(element.subtreeNeedsLayout)
                element.invalidateLayout()
            }
        }
        defer { measurer.onText = nil }

        let measured = CGSize(width: 17.5, height: 40.5)
        XCTAssertEqual(engine.probe(runtime, outer, proposal), measured)
        XCTAssertEqual(nested, CGSize(width: 36.25, height: 13.5))
        XCTAssertEqual(engine.probe(runtime, outer, proposal), measured)
        XCTAssertEqual(engine.probe(runtime, inner, CGSize(width: CGFloat.infinity, height: CGFloat.infinity)), nested)
        let nonfinite = CGSize(width: CGFloat.nan, height: CGFloat.nan)
        XCTAssertEqual(engine.probe(runtime, outer, nonfinite), measured)
        XCTAssertEqual(engine.probe(runtime, outer, nonfinite), measured)
        XCTAssertEqual(engine.measureCount, 5)

        clearDirty(runtime.root)
        let frame = CGRect(x: -0.0, y: 4, width: 17.5, height: 40.5)
        outer.styleStamp &+= 1
        placement = frame
        engine.place(runtime, outer, frame)
        XCTAssertFalse(outer.needsLayout)
        XCTAssertFalse(outer.subtreeNeedsLayout)
        XCTAssertEqual(outer.frame.origin.x.bitPattern, CGFloat(-0.0).bitPattern)
        XCTAssertTrue(outer.touched)
        XCTAssertTrue(runtime.root.touched)
        XCTAssertTrue(outer.dirty.contains(.moved))
        engine.place(runtime, outer, frame)
        XCTAssertFalse(outer.needsLayout)
        XCTAssertFalse(outer.subtreeNeedsLayout)
        clearDirty(runtime.root)
        engine.place(runtime, outer, CGRect(x: 0, y: 4, width: 17.5, height: 40.5))
        XCTAssertEqual(outer.frame.origin.x.bitPattern, CGFloat(0).bitPattern)
        XCTAssertFalse(outer.touched)
        XCTAssertFalse(runtime.root.touched)
        XCTAssertFalse(outer.dirty.contains(.moved))
        XCTAssertEqual(engine.measureCount, 5)
        XCTAssertEqual(texts, ["outer", "inner", "inner", "outer", "outer", "outer"])
        XCTAssertEqual(widths, [15, 100, .infinity, 15, 15, 15])
    }

    func testTextPlacementCanReenterLayoutWithAncestorsTouched() throws {
        let document = try LoomCompiler.compile("""
        VStack { HStack { Text("outer") } }
        """)
        let runtime = LoomRustSession(document: document)
        let root = try XCTUnwrap(runtime.root, "placement re-entry root")
        let parent = try XCTUnwrap(root.children.first, "placement re-entry parent")
        let text = try XCTUnwrap(parent.children.first, "placement re-entry text")
        let nested = LoomRustSession(document: try LoomCompiler.compile("Text(\"nested\")"))
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        engine.placePage(runtime, in: CGSize(width: 100, height: 50), realizedRowsOnly: true)
        clearDirty(root)

        let frame = CGRect(x: 3, y: 4, width: 18, height: 27)
        measurer.onText = { element, _ in
            guard element === text else { return }
            engine.placePage(nested, in: CGSize(width: 60, height: 20), realizedRowsOnly: true)
            self.assertFrame(text.frame, frame, at: "placement re-entry outer text")
            for (name, ancestor) in [("parent", parent), ("root", root)] {
                XCTAssertTrue(ancestor.touched, "placement re-entry \(name) touched")
                XCTAssertFalse(ancestor.needsLayout, "placement re-entry \(name) needsLayout")
                XCTAssertFalse(ancestor.subtreeNeedsLayout, "placement re-entry \(name) subtreeNeedsLayout")
            }
        }
        defer { measurer.onText = nil }

        engine.place(runtime, text, frame)
        assertFrame(nested.root.frame, CGRect(x: 0, y: 0, width: 60, height: 20), at: "placement re-entry nested text")
    }

    func testPlacementAppliesNegativeMarginsAndClampsSize() throws {
        let engine = LoomHostLayout(measurer: Measurer())
        let frame = CGRect(x: 3, y: 4, width: 12, height: 8)
        let cases: [(name: String, margin: String, expected: CGRect)] = [
            ("negative leading margin", "leading: -5", CGRect(x: -2, y: 4, width: 17, height: 8)),
            ("negative top margin", "top: -6", CGRect(x: 3, y: -2, width: 12, height: 14)),
            ("margin larger than frame", "top: 9, leading: 13", CGRect(x: 16, y: 13, width: 0, height: 0))
        ]
        for test in cases {
            let runtime = try loomRuntime("Text(\"margin\").margin(\(test.margin))")
            engine.place(runtime, runtime.root, frame)
            XCTAssertEqual(runtime.root.frame, test.expected, test.name)
        }
    }

    func testTextPlacementKeepsInfiniteWidthAndAppliesMarginBeforePadding() throws {
        let runtime = try loomRuntime("""
        Text("wide").padding(h: 2.25, v: 1).margin(top: 1.5, leading: 3.25, bottom: 2.5, trailing: 4.75)
        """)
        let text = try XCTUnwrap(runtime.root)
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        var widths: [CGFloat] = []
        measurer.onText = { element, width in
            XCTAssertTrue(element === text)
            widths.append(width)
        }

        engine.place(runtime, text, CGRect(x: 1, y: 2, width: CGFloat.infinity, height: 12))
        assertFrame(text.frame, CGRect(x: 4.25, y: 3.5, width: CGFloat.infinity, height: 8), at: "wide text")
        engine.place(runtime, text, CGRect(x: 1, y: 2, width: 18, height: 12))
        assertFrame(text.frame, CGRect(x: 4.25, y: 3.5, width: 10, height: 8), at: "wide text resized")
        engine.place(runtime, text, CGRect(x: 1, y: 2, width: 7, height: 12))
        assertFrame(text.frame, CGRect(x: 4.25, y: 3.5, width: 0, height: 8), at: "wide text clamped")
        XCTAssertEqual(widths.map(\.bitPattern), [CGFloat.infinity, 5.5, 0].map(\.bitPattern))
        XCTAssertEqual(engine.measureCount, 0)
    }

    func testImageCallbacksAndPaddedScrollFrames() throws {
        let runtime = try loomRuntime("""
        ScrollView(.horizontal) {
            Image("icon").frame(width: 80).padding(h: 1.25, v: 0.5)
        }.padding(h: 2, v: 1.5)
        """)
        let scroll = try XCTUnwrap(runtime.root)
        let image = try XCTUnwrap(scroll.children.first)
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        var frames: [CGRect] = []
        measurer.onImage = { element in
            XCTAssertTrue(element === image)
            frames.append(element.frame)
        }
        scroll.scrollOffset = CGPoint(x: 100, y: 9)
        let size = CGSize(width: 40, height: 29)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let imageFrame = CGRect(x: 2, y: 1.5, width: 80, height: 17.25)
        XCTAssertEqual(frames.count, 2)
        if frames.count == 2 {
            assertFrame(frames[0], .zero, at: "icon measurement callback")
            assertFrame(frames[1], imageFrame, at: "icon placement callback")
        }
        assertFrame(image.frame, imageFrame, at: "icon")
        XCTAssertEqual(scroll.contentSize, CGSize(width: 84, height: 29))
        XCTAssertEqual(scroll.scrollOffset, CGPoint(x: 44, y: 0))
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(frames.count, 2)
    }
}
