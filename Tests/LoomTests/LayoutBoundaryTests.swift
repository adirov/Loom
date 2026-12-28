import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LayoutBoundaryTests: XCTestCase {
    final class M: TextMeasurer {
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            let n = CGFloat(element.style.text.utf8.count) * 7
            return n <= maxWidth ? CGSize(width: n, height: 17) : CGSize(width: maxWidth, height: 17 * (n / max(1, maxWidth)).rounded(.up))
        }
        func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
        func firstBaseline(_ element: Element) -> CGFloat? { element.style.text.contains("!") ? 5 : 13 }
    }

    func testZStackRoundsHorizontalCenterAndSnapsVerticalInsetFromBottom() throws {
        let document = try LoomCompiler.compile("""
        ZStack {
            Rect().frame(width: 81, height: 19).id("label")
            Rect().frame(width: 81, height: 51).id("overflow")
            Rect().frame(width: 81, height: 19).alignSelf(.topLeading).id("leading")
        }.pixelCenter("roundX").frame(width: 300, height: 50)
        """)
        let size = CGSize(width: 300, height: 50)
        let session = LoomLayoutSession(document: document, measurer: M())
        let cases: [(CGFloat, CGFloat, CGFloat)] = [(1, 16, 0), (2, 15.5, -0.5), (1, 16, 0)]
        for (scale, labelY, overflowY) in cases {
            session.engine.scale = scale
            let root = session.layout(in: size)

            XCTAssertEqual(root.layoutDescendant(id: "label")?.frame.origin, CGPoint(x: 110, y: labelY))
            XCTAssertEqual(root.layoutDescendant(id: "overflow")?.frame.origin, CGPoint(x: 110, y: overflowY))
            XCTAssertEqual(root.layoutDescendant(id: "leading")?.frame.origin, .zero)
        }
        let arranged = session.engine.arrangeCount
        _ = session.layout(in: size)
        XCTAssertEqual(session.engine.arrangeCount, arranged)
    }

    func testAlignsOverflowCentresAChildTallerThanItsStack() throws {
        func frames(_ modifier: String) throws -> [String: CGRect] {
            let document = try LoomCompiler.compile("""
            VStack(spacing: 0) {
                ZStack {
                    Text("long text that wraps over a few lines here").frame(maxWidth: 120).id("text")
                }.frame(width: 200, height: 36)\(modifier).id("z")
                ZStack(alignment: .bottom) {
                    Rect().frame(width: 40, height: 64).id("bottom")
                }.frame(width: 200, height: 36)\(modifier)
                HStack(spacing: 0) {
                    Rect().frame(width: 40, height: 50).id("cross")
                }.frame(width: 200, height: 30)\(modifier)
                VStack(spacing: 0) {
                    Rect().frame(width: 40, height: 30).id("first")
                    Rect().frame(width: 40, height: 30)
                }.frame(width: 200, height: 40)\(modifier)
            }.frame(width: 200)
            """)
            let runtime = LoomRuntime(document: document)
            let bytes = document.encoded()
            XCTAssertEqual(try Document(data: bytes).encoded(), bytes)
            LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 200, height: 400), realizedRowsOnly: true)
            var result: [String: CGRect] = [:]
            for id in ["text", "z", "bottom", "cross", "first"] { result[id] = try XCTUnwrap(runtime.root.layoutDescendant(id: id)).frame }
            return result
        }
        let pinned = try frames("")
        XCTAssertEqual(pinned["text"]?.height, 51)
        XCTAssertEqual(pinned["text"]?.minY, 0)
        XCTAssertEqual(pinned["bottom"]?.minY, 0)
        XCTAssertEqual(pinned["cross"]?.minY, 0)
        XCTAssertEqual(pinned["first"]?.minY, 0)

        let aligned = try frames(".alignsOverflow()")
        XCTAssertEqual(aligned["z"], pinned["z"])
        XCTAssertEqual(aligned["text"]?.minY, -8)
        XCTAssertEqual(aligned["text"]?.height, 51)
        XCTAssertEqual(aligned["bottom"]?.minY, -28)
        XCTAssertEqual(aligned["cross"]?.minY, -10)
        XCTAssertEqual(aligned["first"]?.minY, -10)
    }

    func testFlexibleChildrenStopAtTheirMaximumLength() throws {
        let document = try LoomCompiler.compile("""
        VStack(spacing: 0, alignment: .leading) {
            HStack(spacing: 8) {
                Rect().frame(height: 10, maxWidth: 100).grow().id("capped")
                Rect().frame(height: 10).grow().id("rest")
            }.frame(width: 400)
            HStack {
                Rect().frame(height: 10, maxWidth: 100).grow().id("alone")
            }.frame(width: 400)
            HStack(spacing: 0) {
                Spacer().frame(maxWidth: 30)
                Rect().frame(height: 10).grow().id("after")
            }.frame(width: 400)
            VStack(spacing: 0) {
                Rect().frame(width: 10, maxHeight: 50).grow().id("top")
                Rect().frame(width: 10).grow().id("bottom")
            }.frame(height: 200)
        }
        """)
        let runtime = LoomRuntime(document: document)
        LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 400, height: 230), realizedRowsOnly: true)
        func frame(_ id: String) throws -> CGRect {
            try XCTUnwrap(runtime.root.layoutDescendant(id: id)).frame
        }
        XCTAssertEqual(try frame("capped").width, 100)
        XCTAssertEqual(try frame("rest").minX, 108)
        XCTAssertEqual(try frame("rest").width, 292)
        XCTAssertEqual(try frame("alone").minX, 150)
        XCTAssertEqual(try frame("alone").width, 100)
        XCTAssertEqual(try frame("after").minX, 30)
        XCTAssertEqual(try frame("after").width, 370)
        XCTAssertEqual(try frame("top").height, 50)
        XCTAssertEqual(try frame("bottom").height, 150)
    }

    func testInfiniteFrameLengthsFillLikeInfiniteMaximums() throws {
        for (width, height) in [("width", "height"), ("maxWidth", "maxHeight")] {
            let runtime = try loomRuntime("""
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    Rect().frame(width: 40, height: 10)
                    Rect().frame(\(width): "infinity", height: 10).id("row")
                }
                Wrap(spacing: 0) {
                    Rect().frame(width: 40, height: 10)
                    Rect().frame(\(width): "infinity", height: 10, minWidth: 80).id("wrapped")
                }
                ZStack {
                    ViewThatFits { Rect().frame(\(height): "infinity").id("fitted") }
                }.frame(height: 50)
                ScrollView {
                    Rect().frame(height: 10)
                    Rect().frame(\(height): "infinity").id("scrolled")
                }.frame(height: 50)
                ScrollView(anchor: .bottom) {
                    Rect().frame(height: 10)
                    Rect().frame(\(height): "infinity").id("anchored")
                }.frame(height: 50)
                Rect().frame(\(height): "infinity").id("column")
            }
            """)
            LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 200, height: 300), realizedRowsOnly: true)
            func frame(_ id: String) throws -> CGRect {
                try XCTUnwrap(runtime.root.layoutDescendant(id: id)).frame
            }
            XCTAssertEqual(try frame("row"), CGRect(x: 40, y: 0, width: 160, height: 10), width)
            XCTAssertEqual(try frame("wrapped"), CGRect(x: 40, y: 0, width: 160, height: 10), width)
            XCTAssertEqual(try frame("fitted"), CGRect(x: 0, y: 0, width: 200, height: 50), height)
            XCTAssertEqual(try frame("scrolled"), CGRect(x: 0, y: 10, width: 200, height: 40), height)
            XCTAssertEqual(try frame("anchored"), CGRect(x: 0, y: 10, width: 200, height: 40), height)
            XCTAssertEqual(try frame("column"), CGRect(x: 0, y: 170, width: 200, height: 130), height)
        }
    }

    func testDividerKeepsItsCrossAxisFrame() throws {
        let runtime = try loomRuntime("""
        VStack(spacing: 0) {
            Divider().id("full")
            Divider().frame(width: 40).id("fixed")
            Divider().frame(maxWidth: 60).id("capped")
            Divider().frame(width: "50%").id("half")
            HStack(spacing: 0) {
                Divider().id("tall")
                Divider().frame(height: 16).id("short")
            }.frame(height: 44)
        }.frame(width: 300)
        """)
        LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 300, height: 200), realizedRowsOnly: true)
        func size(_ id: String) throws -> CGSize { try XCTUnwrap(runtime.root.layoutDescendant(id: id)).frame.size }
        XCTAssertEqual(try size("full").width, 300)
        XCTAssertEqual(try size("fixed").width, 40)
        XCTAssertEqual(try size("capped").width, 60)
        XCTAssertEqual(try size("half").width, 150)
        XCTAssertEqual(try size("tall").height, 44)
        XCTAssertEqual(try size("short").height, 16)
    }

    func testDividerStandsUprightInEveryKindOfRow() throws {
        let runtime = try loomRuntime("""
        VStack(spacing: 0, alignment: .leading) {
            Button {
                Text("a")
                Divider().id("button")
                Text("b")
            }.onTap { }.frame(height: 30)
            ScrollView(.horizontal) {
                Text("a")
                Divider().id("strip")
                Text("b")
            }.frame(height: 40)
            ScrollView(.horizontal) {
                List(.horizontal, spacing: 0) {
                    for i in range(1) key i {
                        Divider().id("list")
                    }
                }
            }.frame(height: 50)
        }.frame(width: 300)
        """)
        runtime.realize(try XCTUnwrap(runtime.lazyForEaches.first), row: 0)
        LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 300, height: 200), realizedRowsOnly: true)
        func size(_ id: String) throws -> CGSize { try XCTUnwrap(runtime.root.layoutDescendant(id: id)).frame.size }
        XCTAssertEqual(try size("button"), CGSize(width: 1, height: 30))
        XCTAssertEqual(try size("strip"), CGSize(width: 1, height: 40))
        XCTAssertEqual(try size("list"), CGSize(width: 1, height: 50))
    }

    func testFlexibleChildrenTakeTheirMinimumLengthBeforeTheSharesAreSplit() throws {
        let runtime = try loomRuntime("""
        VStack(spacing: 0, alignment: .leading) {
            HStack(spacing: 0) {
                Rect().frame(height: 10).grow().id("free")
                Rect().frame(height: 10, minWidth: 300).grow().id("floored")
            }.frame(width: 400)
            HStack(spacing: 0) {
                Rect().frame(height: 10, minWidth: 90).grow().id("first")
                Rect().frame(height: 10).grow().id("middle")
                Rect().frame(height: 10, minWidth: 150).grow().id("last")
            }.frame(width: 300)
            VStack(spacing: 0) {
                Rect().frame(width: 10).grow().id("top")
                Rect().frame(width: 10, minHeight: 150).grow().id("bottom")
            }.frame(height: 200)
            HStack(spacing: 0) {
                Rect().frame(height: 10).grow().id("rest")
                HStack(spacing: 0) {
                    Rect().frame(width: 350, height: 10)
                }.frame(minWidth: 300).grow().id("wide")
            }.frame(width: 400)
            HStack(spacing: 0) {
                Rect().frame(height: 10, maxWidth: 100).grow().id("shrunk")
                Rect().frame(height: 10, minWidth: 350).grow().id("kept")
            }.frame(width: 400)
        }
        """)
        LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 400, height: 240), realizedRowsOnly: true)
        func frame(_ id: String) throws -> CGRect {
            try XCTUnwrap(runtime.root.layoutDescendant(id: id)).frame
        }
        XCTAssertEqual(try frame("free").width, 100)
        XCTAssertEqual(try frame("floored").minX, 100)
        XCTAssertEqual(try frame("floored").width, 300)
        XCTAssertEqual(try frame("first").width, 90)
        XCTAssertEqual(try frame("middle").width, 60)
        XCTAssertEqual(try frame("last").minX, 150)
        XCTAssertEqual(try frame("last").width, 150)
        XCTAssertEqual(try frame("top").height, 50)
        XCTAssertEqual(try frame("bottom").height, 150)
        XCTAssertEqual(try frame("rest").width, 50)
        XCTAssertEqual(try frame("wide").width, 350)
        XCTAssertEqual(try frame("shrunk").width, 50)
        XCTAssertEqual(try frame("kept").width, 350)
    }

    func testChangingAMinimumLengthSplitsTheSharesAgain() throws {
        let runtime = try loomRuntime("""
        state least = 150
        VStack(spacing: 0) {
            Rect().frame(width: 10).grow().id("top")
            Rect().frame(width: 10, minHeight: least).grow().id("bottom")
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        func heights() throws -> [CGFloat] {
            _ = runtime.flush()
            engine.placePage(runtime, in: CGSize(width: 400, height: 200), realizedRowsOnly: true)
            return try ["top", "bottom"].map { try XCTUnwrap(runtime.root.layoutDescendant(id: $0)).frame.height }
        }
        XCTAssertEqual(try heights(), [50, 150])
        runtime.set("least", .int(20))
        XCTAssertEqual(try heights(), [100, 100])
        runtime.set("least", .int(120))
        XCTAssertEqual(try heights(), [80, 120])
    }

    func testPixelSharesSplitFreeSpaceAtDevicePixels() throws {
        let document = try LoomCompiler.compile("""
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Rect().frame(height: 10).grow(0.5).id("lead")
                Rect().frame(width: 6, height: 10).id("blob")
                Rect().frame(height: 10).grow(0.5)
            }.pixelCenter("shares").frame(width: 345)
            HStack(spacing: 0) {
                Rect().frame(height: 10).grow(0.5).id("plainLead")
                Rect().frame(width: 6, height: 10).id("plainBlob")
                Rect().frame(height: 10).grow(0.5)
            }.frame(width: 345)
            HStack(spacing: 0) {
                Rect().frame(height: 10).grow(0.3478).id("thirdLead")
                Rect().frame(width: 6, height: 10)
                Rect().frame(height: 10).grow(0.6522)
            }.pixelCenter("shares").frame(width: 345)
        }.frame(width: 345)
        """)
        let cases: [(CGFloat, CGFloat, CGFloat)] = [(1, 169, 117), (2, 169.5, 117.5), (3, 169 + 1.0 / 3, 117 + 2.0 / 3)]
        for (scale, blobX, thirdWidth) in cases {
            let runtime = LoomRuntime(document: document)
            let layout = LoomHostLayout(measurer: M())
            layout.scale = scale
            layout.placePage(runtime, in: CGSize(width: 345, height: 30), realizedRowsOnly: true)
            let blob = try XCTUnwrap(runtime.root.layoutDescendant(id: "blob")).frame
            XCTAssertEqual(blob.minX, blobX, accuracy: 0.001, "scale \(scale)")
            XCTAssertEqual(try XCTUnwrap(runtime.root.layoutDescendant(id: "lead")).frame.width, blobX, accuracy: 0.001)
            XCTAssertEqual(try XCTUnwrap(runtime.root.layoutDescendant(id: "plainBlob")).frame.minX, 169, "without the mode shares stay whole points")
            XCTAssertEqual(try XCTUnwrap(runtime.root.layoutDescendant(id: "thirdLead")).frame.width, thirdWidth, accuracy: 0.001)
            XCTAssertEqual(blob.width, 6)
        }
    }

    static let source = """
    state tick = 0
    state wide = false
    state hide = false
    state count = 6
    VStack(spacing: 4) {
        HStack(spacing: 4, alignment: .firstBaseline) {
            VStack(spacing: 1) {
                Text(tick % 4 == 1 ? "ab!" : "abc")
                Text(tick % 3 == 1 ? "x!" : "xy")
            }
            Text("label")
        }
        for i in range(count) {
            VStack(spacing: 1, alignment: .leading) {
                Text(i == tick % 6 && wide ? "row \\(i) wide wide wide wide wide wide wide wide wide wide wide" : "row \\(i)")
                if i % 2 == 0 { Text("\\(tick % 7)").hidden(hide && i == 2) }
                HStack(spacing: 2) {
                    Text("a\\(tick % 10)")
                    Spacer()
                    Rectangle().frame(width: tick % 5 * 10, height: 3)
                }
            }.padding(h: 4, v: 2)
        }
        ScrollView {
            VStack {
                for i in range(3) { Text("s\\(i) \\(tick % (i + 2))") }
            }
        }.frame(height: 50)
        Text("tail \\(tick % 11)")
    }
    """

    @discardableResult
    private func matches(_ rt: LoomRuntime, _ state: [String: Value], _ size: CGSize, _ message: String = "", line: UInt = #line) -> Bool {
        let fresh = LoomRuntime(document: rt.document, initialState: state)
        LoomHostLayout(measurer: M()).placePage(fresh, in: size, realizedRowsOnly: true)
        var a: [CGRect] = [], b: [CGRect] = []
        frames(rt.root, &a)
        frames(fresh.root, &b)
        XCTAssertEqual(a, b, message, line: line)
        return a == b
    }

    func clear(_ e: Element) {
        e.touched = false
        e.dirty = []
        for c in e.children { clear(c) }
    }

    func testChangingScrollAnchorRepositionsShortContentInTheSameFlush() throws {
        let document = try LoomCompiler.compile("""
        state bottom = false
        ScrollView(anchor: bottom ? .bottom : .top) {
            Rect().frame(width: 50, height: 30)
        }
        """)
        let runtime = LoomRuntime(document: document)
        let engine = LoomHostLayout(measurer: M())
        let scroll = try XCTUnwrap(runtime.root)
        let child = try XCTUnwrap(scroll.layoutChildren.first)
        let size = CGSize(width: 200, height: 100)
        scroll.contentInsetTop = 4
        scroll.contentInsetBottom = 6
        _ = runtime.flush()
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(child.frame.minY, 4)
        for bottom in [true, false, true, false] {
            clear(scroll)
            runtime.set("bottom", .bool(bottom))
            XCTAssertTrue(runtime.flush().needsLayout)
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertEqual(scroll.anchorsBottom, bottom)
            XCTAssertEqual(child.frame.minY, bottom ? 64 : 4)
            XCTAssertEqual(scroll.contentLead, bottom ? 60 : 0)
            XCTAssertEqual(scroll.contentSize.height, bottom ? 100 : 40)
            XCTAssertEqual(scroll.scrollOffset.y, 0)
        }
    }

    func testChangingTransformAnchorStillOnlyRepaints() throws {
        let runtime = try loomRuntime("""
        state bottom = false
        Rect().anchor(bottom ? .bottom : .top).scale(0.8)
        """)
        _ = runtime.flush()
        LoomHostLayout(measurer: M()).placePage(runtime, in: CGSize(width: 200, height: 100), realizedRowsOnly: true)
        clear(runtime.root)
        runtime.set("bottom", .bool(true))
        XCTAssertFalse(runtime.flush().needsLayout)
        XCTAssertTrue(runtime.root.dirty.contains(.paint))
    }

    func testAnInheritedColorChangeRepaintsAGlassWave() throws {
        let runtime = try loomRuntime("""
        state warm = false
        VStack { GlassWave(level: 0.5) }.color(warm ? .red : .blue)
        """, trust: .app)
        _ = runtime.flush()
        let wave = try XCTUnwrap(runtime.root.children.first)
        runtime.clearDirty(wave)
        runtime.set("warm", .bool(true))
        _ = runtime.flush()
        XCTAssertTrue(wave.dirty.contains(.paint))
    }

    func testSelfAlignmentChangesMoveEqualSizeChildrenOnTheNextLayout() throws {
        let runtime = try loomRuntime("""
        state edge = "leading"
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 20, height: 10).alignSelf(edge)
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 100)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let child = try XCTUnwrap(runtime.root.layoutChildren.first)
        XCTAssertEqual(child.frame.minX, 0)
        for (edge, x, width) in [("trailing", 180, 20), ("stretch", 0, 200), ("center", 90, 20), ("leading", 0, 20)] {
            runtime.set("edge", .string(edge))
            XCTAssertTrue(runtime.flush().needsLayout)
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertEqual(child.frame.minX, CGFloat(x), edge)
            XCTAssertEqual(child.frame.width, CGFloat(width), edge)
        }
    }

    func testGrowChangesRedistributeSpaceWithoutAnIntrinsicSizeChange() throws {
        let runtime = try loomRuntime("""
        state weight = 1
        VStack(spacing: 0) {
            Rect().frame(width: 20, height: 10).grow(weight)
            Rect().frame(width: 20, height: 10).grow(1)
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 100)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(runtime.root.layoutChildren.map(\.frame.height), [50, 50])
        for (weight, height) in [(3, 75), (0, 10), (1, 50)] {
            runtime.set("weight", .int(weight))
            XCTAssertTrue(runtime.flush().needsLayout)
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertEqual(runtime.root.layoutChildren.map(\.frame.height), [CGFloat(height), CGFloat(100 - height)])
            XCTAssertEqual(runtime.root.layoutChildren.last?.frame.minY, CGFloat(height))
        }
    }

    func testFillLimitsChangeHowTheStackDividesItsBounds() throws {
        let runtime = try loomRuntime("""
        state fill = false
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 20, height: 10, maxWidth: fill ? .infinity : 20, maxHeight: fill ? .infinity : 10)
            Spacer()
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 100)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let child = try XCTUnwrap(runtime.root.layoutChildren.first)
        XCTAssertEqual(child.frame.size, CGSize(width: 20, height: 10))
        for fill in [true, false] {
            runtime.set("fill", .bool(fill))
            XCTAssertTrue(runtime.flush().needsLayout)
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            XCTAssertEqual(child.frame.size, fill ? CGSize(width: 200, height: 50) : CGSize(width: 20, height: 10))
            XCTAssertEqual(runtime.root.layoutChildren.last?.frame.minY, fill ? 50 : 10)
        }
    }

    func testInfiniteLengthsChangeHowTheStackDividesItsBounds() throws {
        let text = "Text(\"x\").frame(width: fill ? .infinity : 20, height: fill ? .infinity : 17, maxHeight: most).id(\"child\")"
        for view in [text, "ViewThatFits { \(text) }"] {
            let runtime = try loomRuntime("""
            state fill = false
            state most = nil
            VStack(spacing: 0, alignment: .leading) {
                \(view)
                Rect().grow()
            }
            """)
            let engine = LoomHostLayout(measurer: M())
            let size = CGSize(width: 200, height: 100)
            engine.placePage(runtime, in: size, realizedRowsOnly: true)
            let child = try XCTUnwrap(runtime.root.layoutDescendant(id: "child"))
            XCTAssertEqual(child.frame.size, CGSize(width: 20, height: 17), view)
            let steps: [(Bool, Value, CGSize)] = [
                (true, .null, CGSize(width: 200, height: 50)),
                (true, .int(30), CGSize(width: 200, height: 30)),
                (false, .null, CGSize(width: 20, height: 17)),
                (true, .null, CGSize(width: 200, height: 50))
            ]
            for (fill, most, expected) in steps {
                runtime.set("fill", .bool(fill))
                runtime.set("most", most)
                XCTAssertTrue(runtime.flush().needsLayout)
                engine.placePage(runtime, in: size, realizedRowsOnly: true)
                XCTAssertEqual(child.frame.size, expected, "\(view) \(fill) \(most)")
            }
        }
    }

    func testNaturalTextAlignmentMovesWithinItsStack() throws {
        let runtime = try loomRuntime("""
        state edge = "top"
        VStack {
            HStack {
                Text("row").alignSelf(edge)
            }.frame(height: 50)
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 100)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let text = try XCTUnwrap(runtime.root.layoutChildren.first?.layoutChildren.first)
        XCTAssertEqual(text.frame.minY, 0)
        runtime.set("edge", .string("bottom"))
        XCTAssertTrue(runtime.flush().needsLayout)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(text.frame.minY, 33)
    }

    func testFixedSpacerBecomesFlexibleWhenItsHeightIsCleared() throws {
        let runtime = try loomRuntime("""
        state requested = 0
        VStack(spacing: 0) {
            Spacer().frame(height: requested)
            Spacer()
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 100)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(runtime.root.layoutChildren.map(\.frame.height), [0, 100])
        runtime.set("requested", .null)
        XCTAssertTrue(runtime.flush().needsLayout)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(runtime.root.layoutChildren.map(\.frame.height), [50, 50])
    }

    func testPriorityMovesAvailableWidthBetweenNaturalTextChildren() throws {
        let runtime = try loomRuntime("""
        state rank = 1
        VStack {
            HStack(spacing: 0) {
                Text("first").priority(rank)
                Text("other")
            }
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        let size = CGSize(width: 50, height: 100)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        let row = try XCTUnwrap(runtime.root.layoutChildren.first)
        XCTAssertEqual(row.layoutChildren.map(\.frame.width), [35, 15])
        runtime.set("rank", .int(-1))
        XCTAssertTrue(runtime.flush().needsLayout)
        engine.placePage(runtime, in: size, realizedRowsOnly: true)
        XCTAssertEqual(row.layoutChildren.map(\.frame.width), [15, 35])
    }

    func testEqualPrioritiesFillTheirIdealWidthsBeforeALowerOne() throws {
        let runtime = try loomRuntime("""
        state names = 0
        state detail = 0
        VStack {
            HStack(spacing: 0) {
                Text("twenty letters first").priority(names)
                Text("twenty letters other").priority(names)
                Text("twenty letters below").priority(detail)
            }
        }
        """)
        let engine = LoomHostLayout(measurer: M())
        engine.placePage(runtime, in: CGSize(width: 330, height: 100), realizedRowsOnly: true)
        let row = try XCTUnwrap(runtime.root.layoutChildren.first)
        XCTAssertEqual(row.layoutChildren.map(\.frame.width), [110, 110, 110])
        let cases: [(CGFloat, [CGFloat])] = [(420, [140, 140, 140]), (330, [140, 140, 50]), (200, [100, 100, 0])]
        for (names, detail) in [(0, -1), (1, 0)] {
            runtime.set("names", .int(names))
            runtime.set("detail", .int(detail))
            XCTAssertTrue(runtime.flush().needsLayout)
            for (width, expected) in cases {
                engine.placePage(runtime, in: CGSize(width: width, height: 100), realizedRowsOnly: true)
                XCTAssertEqual(row.layoutChildren.map(\.frame.width), expected, "\(names) over \(detail) in \(width)")
            }
        }
    }

    func testBoundariesLayOutLikeAFreshRuntime() throws {
        let rt = try loomRuntime(LayoutBoundaryTests.source)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 220, height: 900)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        var rng = SystemRandomNumberGenerator()
        var recorded = 0
        for step in 0..<300 {
            switch Int.random(in: 0..<8, using: &rng) {
            case 0: rt.set("wide", .bool(!(rt.value(of: "wide")?.isTruthy ?? false)))
            case 1: rt.set("hide", .bool(!(rt.value(of: "hide")?.isTruthy ?? false)))
            case 2: rt.set("count", .int(Int.random(in: 3..<8, using: &rng)))
            default: rt.set("tick", .int(Int.random(in: 0..<1000, using: &rng)))
            }
            if step % 5 == 0 { rt.set("tick", .int(step)) }
            let r = rt.flush()
            recorded += rt.root.boundaryCount
            if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            XCTAssertEqual(rt.root.boundaryCount, 0)
            clear(rt.root)
            var state: [String: Value] = [:]
            for name in ["tick", "wide", "hide", "count"] { state[name] = rt.value(of: name) }
            if !matches(rt, state, size, "step \(step)") { break }
        }
        XCTAssertGreaterThan(recorded, 0)
    }

    func testUnchangedRowSizeDoesNotRemeasureSiblings() throws {
        let rt = try loomRuntime("""
        state tick = 0
        ScrollView {
            VStack(spacing: 2) {
                for i in range(200) {
                    HStack(spacing: 8) {
                        Text("Row \\(i)")
                        Spacer()
                        if i < 3 { Text("\\(tick % 10) s") }
                    }.padding(h: 12, v: 4)
                }
            }
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 320, height: 600)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        let vstack = rt.root.children[0]
        let before = vstack.frame
        rt.set("tick", .int(1))
        let r = rt.flush()
        XCTAssertTrue(r.needsLayout)
        XCTAssertEqual(rt.root.boundaryCount, 3)
        XCTAssertNotNil(vstack.measuredFor)
        XCTAssertNotNil(rt.root.measuredFor)
        XCTAssertFalse(vstack.subtreeNeedsLayout)
        let m0 = le.measureCount
        le.placePage(rt, in: size, realizedRowsOnly: true)
        XCTAssertLessThanOrEqual(le.measureCount - m0, 3 * 7)
        XCTAssertEqual(vstack.frame, before)
        XCTAssertTrue(rt.root.touched)
        matches(rt, ["tick": .int(1)], size)
    }

    func testBaselineReachableFirstChildIsNotABoundary() throws {
        let rt = try loomRuntime("""
        state t = "abc"
        HStack(spacing: 4, alignment: .firstBaseline) {
            VStack(spacing: 1) {
                Text(t)
                Text("second")
            }
            Text("label")
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 320, height: 200)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        rt.set("t", .string("ab!"))
        _ = rt.flush()
        XCTAssertEqual(rt.root.boundaryCount, 0)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        matches(rt, ["t": .string("ab!")], size)
    }

    func testTextSizeIgnoresTheProposedHeightOnlyWhenItCannotDependOnIt() throws {
        let rt = try loomRuntime("""
        VStack {
            Text("free text")
            Text("tall text").frame(maxHeight: .infinity)
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let free = rt.root.children[0], tall = rt.root.children[1]
        let a = le.probe(rt, free, CGSize(width: 200, height: CGFloat.infinity))
        let m0 = le.measureCount
        XCTAssertEqual(le.probe(rt, free, CGSize(width: 200, height: 17)), a)
        XCTAssertEqual(le.probe(rt, free, CGSize(width: 200, height: 400)), a)
        XCTAssertEqual(le.measureCount, m0)
        _ = le.probe(rt, tall, CGSize(width: 200, height: CGFloat.infinity))
        let m1 = le.measureCount
        XCTAssertEqual(le.probe(rt, tall, CGSize(width: 200, height: 400)).height, 400)
        XCTAssertEqual(le.measureCount, m1 + 1)
    }

    func testFixedDimensionIgnoresThatDimensionOfTheProposal() throws {
        let rt = try loomRuntime("""
        VStack {
            Rectangle().frame(height: 3)
            ZStack(alignment: .leading) {
                Rectangle().frame(width: 40, height: 3)
                Text("label")
            }.frame(height: 20)
            Rectangle().frame(height: 3).margin(4)
            Rectangle()
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let bar = rt.root.children[0], z = rt.root.children[1], boxed = rt.root.children[2], free = rt.root.children[3]
        let a = le.probe(rt, bar, CGSize(width: 200, height: CGFloat.infinity))
        let za = le.probe(rt, z, CGSize(width: 200, height: CGFloat.infinity))
        let m0 = le.measureCount
        XCTAssertEqual(le.probe(rt, bar, CGSize(width: 200, height: 3)), a)
        XCTAssertEqual(le.probe(rt, z, CGSize(width: 200, height: 20)), za)
        XCTAssertEqual(le.measureCount, m0)
        XCTAssertEqual(le.probe(rt, bar, CGSize(width: 150, height: 3)).width, 150)
        XCTAssertEqual(le.measureCount, m0 + 1)
        _ = le.probe(rt, boxed, CGSize(width: 200, height: CGFloat.infinity))
        _ = le.probe(rt, free, CGSize(width: 200, height: CGFloat.infinity))
        let m1 = le.measureCount
        _ = le.probe(rt, boxed, CGSize(width: 200, height: 40))
        XCTAssertEqual(le.probe(rt, free, CGSize(width: 200, height: 40)).height, 40)
        XCTAssertEqual(le.measureCount, m1 + 2)
        le.placePage(rt, in: CGSize(width: 200, height: 300), realizedRowsOnly: true)
        matches(rt, [:], CGSize(width: 200, height: 300))
    }

    func touchLikeRendererDetach(_ removed: [Element]) {
        for e in removed {
            e.touched = true
            e.forEachDescendant { $0.touched = true }
        }
    }

    func testRowMovedToAnotherParentInOneFlushLaysOutItsNewAncestors() throws {
        let rt = try loomRuntime("""
        state left = [1, 2, 3]
        state right = [4, 5]
        state tick = 0
        VStack(spacing: 4) {
            VStack(spacing: 2) {
                Text("left")
                for x in left key x { HStack(spacing: 4) { Text("L\\(x)"); Text(tick % 3 == x % 3 ? "\\(tick + x) wide wide" : "\\(tick + x)") } }
            }
            VStack(spacing: 2) {
                Text("right")
                for x in right key x { HStack(spacing: 4) { Text("R\\(x)"); Text(tick % 2 == 0 ? "\\(tick * x)" : "\\(tick * x) and more") } }
            }
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 260, height: 600)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        let moves: [([Value], [Value])] = [([1, 3], [4, 2, 5]), ([2, 1, 3], [4, 5]), ([3], [1, 4, 2, 5]), ([1, 2, 3], [4, 5]), ([], [3, 2, 1, 4, 5]), ([1, 2, 3], [4, 5])].map { ($0.0.map { .int($0) }, $0.1.map { .int($0) }) }
        for (step, move) in moves.enumerated() {
            rt.set("tick", .int(step * 5 + 1))
            rt.set("left", .list(move.0))
            rt.set("right", .list(move.1))
            rt.set("tick", .int(step * 5 + 2))
            let r = rt.flush()
            touchLikeRendererDetach(r.removed)
            for e in r.changed {
                var p: Element? = e
                while let x = p {
                    XCTAssertTrue(x.touched, "step \(step)")
                    p = x.parent
                }
            }
            if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            clear(rt.root)
            touchLikeRendererDetach(r.removed)
            rt.set("tick", .int(step * 5 + 3))
            let r2 = rt.flush()
            if r2.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            matches(rt, ["left": .list(move.0), "right": .list(move.1), "tick": .int(step * 5 + 3)], size, "step \(step)")
            clear(rt.root)
        }
    }

    func testLazyRowUnrealizedAndRealizedAgainInOneFlushLaysOut() throws {
        let rt = try loomRuntime("""
        state tick = 0
        ScrollView {
            List {
                for i in range(50) {
                    VStack(spacing: 2) {
                        Text("Row \\(i)")
                        Text(tick % 2 == 0 ? "\\(tick + i)" : "\\(tick + i) is longer than the row is wide by a lot of words")
                    }
                }
            }
        }
        """)
        let fe = try XCTUnwrap(rt.lazyForEaches.first)
        for i in 0..<10 { rt.realize(fe, row: i) }
        _ = rt.flush()
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 400)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        clear(rt.root)
        for step in 1...6 {
            rt.set("tick", .int(step))
            let r0 = rt.flush()
            if r0.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            rt.unrealize(fe, row: step)
            rt.set("tick", .int(step * 3))
            rt.realize(fe, row: step)
            let r = rt.flush()
            touchLikeRendererDetach(r.removed + r0.removed)
            if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            let group = try XCTUnwrap(fe.lazyRows?[step] ?? nil)
            XCTAssertTrue(group.parent === fe)
            let row = group.kind.isTransparent ? try XCTUnwrap(group.layoutChildren.first) : group
            for c in row.layoutChildren + [row] { XCTAssertNotNil(c.measuredFor, "step \(step)") ; XCTAssertFalse(c.subtreeNeedsLayout || c.needsLayout, "step \(step)") }
            var p: Element? = row
            while let x = p, !x.kind.isTransparent {
                XCTAssertNotNil(x.measuredFor, "step \(step)")
                p = x.parent
            }
            let text = row.layoutChildren[1]
            XCTAssertEqual(text.frame.height, M().measureText(text, maxWidth: size.width).height, "step \(step)")
            XCTAssertEqual(row.frame.height, row.layoutChildren[0].frame.height + 2 + text.frame.height, "step \(step)")
            clear(rt.root)
        }
    }

    static let hstackTexts = """
    state tick = 0
    state narrow = false
    VStack(spacing: 2) {
        for i in range(8) {
            HStack(spacing: 6) {
                Text("n\\(i)")
                if i % 3 == 0 { Text(tick % 4 == i % 4 ? "\\(tick % 100)!" : "\\(tick % 10)") }
                Spacer()
                Text(narrow && i == 2 ? "a long label that has to shrink and wrap \\(tick % 3)" : "\\(tick % 10) s")
                HStack(spacing: 2) {
                    Text("\\((tick + i) % 7)")
                    Text("x")
                }
            }.padding(h: 4, v: 2)
        }
        HStack(spacing: 4, alignment: .firstBaseline) {
            Text(tick % 2 == 0 ? "b!" : "bb")
            Text("\\(tick % 10)")
        }
        VStack {
            HStack {
                Text("\\(tick % 10)")
                Text("tail")
            }
        }
    }
    """

    func testTextInAnHStackLaysOutLikeAFreshRuntime() throws {
        let rt = try loomRuntime(LayoutBoundaryTests.hstackTexts)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 180, height: 900)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        var rng = SystemRandomNumberGenerator()
        var recorded = 0
        for step in 0..<400 {
            if Int.random(in: 0..<6, using: &rng) == 0 {
                rt.set("narrow", .bool(!(rt.value(of: "narrow")?.isTruthy ?? false)))
            } else {
                rt.set("tick", .int(Int.random(in: 0..<1000, using: &rng)))
            }
            let r = rt.flush()
            recorded += rt.root.boundaryCount
            if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            clear(rt.root)
            var state: [String: Value] = [:]
            for name in ["tick", "narrow"] { state[name] = rt.value(of: name) }
            if !matches(rt, state, size, "step \(step)") { break }
        }
        XCTAssertGreaterThan(recorded, 0)
    }

    func testSameSizeTextInAnHStackDoesNotRemeasureItsRow() throws {
        let rt = try loomRuntime("""
        state tick = 0
        VStack(spacing: 2) {
            for i in range(100) {
                HStack(spacing: 8) {
                    Text("Row \\(i)")
                    Spacer()
                    Text("\\(tick % 10) s")
                }.padding(h: 12, v: 4)
            }
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 320, height: 3000)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        let row = rt.root.layoutChildren[0]
        let text = row.layoutChildren[2]
        let rowFrame = row.frame, textFrame = text.frame
        rt.set("tick", .int(1))
        let r = rt.flush()
        XCTAssertEqual(rt.root.boundaryCount, 100)
        XCTAssertNotNil(row.measuredFor)
        XCTAssertTrue(row.touched)
        let m0 = le.measureCount
        if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
        XCTAssertEqual(le.measureCount - m0, 100)
        XCTAssertEqual(row.frame, rowFrame)
        XCTAssertEqual(text.frame, textFrame)
        XCTAssertEqual(text.style.text, "1 s")
        XCTAssertFalse(text.needsLayout || text.subtreeNeedsLayout || row.subtreeNeedsLayout)
    }

    func testTextThatChangedSizeRelaysOnlyItsRow() throws {
        let rt = try loomRuntime("""
        state t = "1"
        VStack(spacing: 2) {
            HStack(spacing: 8) {
                Text("Row")
                Spacer()
                Text(t)
            }
            Text("below")
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 200, height: 400)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        let row = rt.root.layoutChildren[0]
        let text = row.layoutChildren[2]
        let below = rt.root.layoutChildren[1]
        let belowFrame = below.frame
        rt.set("t", .string("1234"))
        _ = rt.flush()
        XCTAssertEqual(rt.root.boundaryCount, 1)
        XCTAssertTrue(rt.root.pendingBoundaries[0] === text)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        XCTAssertEqual(text.frame.width, 28)
        XCTAssertEqual(text.frame.maxX, 200)
        XCTAssertEqual(below.frame, belowFrame)
        for k in 0..<3 {
            rt.set("t", .string(k % 2 == 0 ? "12" : "1234"))
            _ = rt.flush()
            XCTAssertTrue(rt.root.pendingBoundaries.first === text)
            le.placePage(rt, in: size, realizedRowsOnly: true)
            XCTAssertEqual(text.frame.maxX, 200)
            XCTAssertEqual(below.frame, belowFrame)
        }
        rt.set("t", .string("4321"))
        _ = rt.flush()
        XCTAssertTrue(rt.root.pendingBoundaries.first === text)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        XCTAssertEqual(text.frame.width, 28)
    }

    static let zstackBadges = """
    state tick = 0
    state narrow = false
    state wide = false
    VStack(spacing: 2) {
        for i in range(10) {
            HStack(spacing: 6) {
                ZStack(alignment: .topTrailing) {
                    Circle().frame(width: 30, height: 30)
                    Text(wide && i == 3 ? "\\(tick % 100) badge wide" : "\\((tick + i) % 10)").padding(h: 2)
                }
                Text(narrow && i % 2 == 0 ? "a long contact name that will need to shrink and wrap \\(i)" : "Contact \\(i)")
                Spacer()
                ZStack {
                    Rectangle().fill(.red)
                    Text("\\((tick * 3 + i) % 10)")
                }
                if i % 4 == 0 {
                    ZStack {
                        ZStack {
                            Text("\\(tick % 7)")
                            Circle().frame(width: 8, height: 8)
                        }
                        Text(tick % 5 == 0 ? "xx" : "x")
                    }.padding(h: 3)
                }
            }.padding(h: 4, v: 2)
        }
        HStack {
            ZStack { Text(narrow ? "\\(tick % 10) and a lot more words to wrap" : "\\(tick % 10)") }
            Text("tail")
        }
    }
    """

    func testTextInAZStackInAnHStackLaysOutLikeAFreshRuntime() throws {
        let rt = try loomRuntime(LayoutBoundaryTests.zstackBadges)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 180, height: 900)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        var rng = SystemRandomNumberGenerator()
        var recorded = 0
        for step in 0..<400 {
            switch Int.random(in: 0..<8, using: &rng) {
            case 0: rt.set("narrow", .bool(!(rt.value(of: "narrow")?.isTruthy ?? false)))
            case 1: rt.set("wide", .bool(!(rt.value(of: "wide")?.isTruthy ?? false)))
            default: rt.set("tick", .int(Int.random(in: 0..<1000, using: &rng)))
            }
            let r = rt.flush()
            recorded += rt.root.pendingBoundaries.filter { $0.kind == .text && $0.layoutParentKind == .zstack }.count
            if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
            clear(rt.root)
            var state: [String: Value] = [:]
            for name in ["tick", "narrow", "wide"] { state[name] = rt.value(of: name) }
            if !matches(rt, state, size, "step \(step)") { break }
        }
        XCTAssertGreaterThan(recorded, 0)
    }

    func testSameSizeTextInAZStackDoesNotRemeasureItsRow() throws {
        let rt = try loomRuntime("""
        state tick = 0
        VStack(spacing: 2) {
            for i in range(100) {
                HStack(spacing: 8) {
                    ZStack(alignment: .topTrailing) {
                        Circle().frame(width: 36, height: 36)
                        Text("\\((tick + i) % 10)").padding(h: 4)
                    }
                    Text("Contact \\(i)")
                    Spacer()
                }.padding(h: 12, v: 4)
            }
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let size = CGSize(width: 320, height: 6000)
        le.placePage(rt, in: size, realizedRowsOnly: true)
        let row = rt.root.layoutChildren[0]
        let badge = row.layoutChildren[0]
        let text = badge.layoutChildren[1]
        let rowFrame = row.frame, badgeFrame = badge.frame, textFrame = text.frame
        XCTAssertEqual(badge.measuredFor?.width, CGFloat.infinity)
        rt.set("tick", .int(1))
        let r = rt.flush()
        XCTAssertEqual(rt.root.boundaryCount, 100)
        XCTAssertTrue(rt.root.pendingBoundaries.allSatisfy { $0.kind == .text })
        XCTAssertNotNil(row.measuredFor)
        XCTAssertNotNil(badge.measuredFor)
        XCTAssertTrue(row.touched && badge.touched)
        let m0 = le.measureCount
        if r.needsLayout { le.placePage(rt, in: size, realizedRowsOnly: true) }
        XCTAssertEqual(le.measureCount - m0, 100)
        XCTAssertEqual(row.frame, rowFrame)
        XCTAssertEqual(badge.frame, badgeFrame)
        XCTAssertEqual(text.frame, textFrame)
        XCTAssertEqual(text.style.text, "1")
        XCTAssertFalse(text.needsLayout || text.subtreeNeedsLayout || badge.subtreeNeedsLayout || row.subtreeNeedsLayout)
    }

    func testIntrinsicZStackAnswersWiderProposalsFromItsNaturalSize() throws {
        let rt = try loomRuntime("""
        VStack {
            ZStack {
                Circle().frame(width: 20, height: 20)
                Text("abcdef").padding(h: 2)
            }
            ZStack {
                Rectangle().fill(.red)
                Text("abc")
            }
            ZStack {
                Text("abcdef")
            }.frame(maxWidth: 200)
        }
        """)
        let le = LoomHostLayout(measurer: M())
        let kids = rt.root.layoutChildren
        let natural = le.probe(rt, kids[0], CGSize(width: CGFloat.infinity, height: .infinity))
        XCTAssertEqual(natural, CGSize(width: 46, height: 20))
        let m0 = le.measureCount
        XCTAssertEqual(le.probe(rt, kids[0], CGSize(width: 46, height: 30)), natural)
        XCTAssertEqual(le.probe(rt, kids[0], CGSize(width: 300, height: 5)), natural)
        XCTAssertEqual(le.measureCount, m0)
        XCTAssertEqual(kids[0].measuredFor?.width, CGFloat.infinity)
        XCTAssertEqual(le.probe(rt, kids[0], CGSize(width: 30, height: CGFloat.infinity)).width, CGFloat(30))
        XCTAssertEqual(kids[0].measuredFor?.width, CGFloat(30))
        _ = le.probe(rt, kids[1], CGSize(width: CGFloat.infinity, height: .infinity))
        let m1 = le.measureCount
        XCTAssertEqual(le.probe(rt, kids[1], CGSize(width: 100, height: 40)), CGSize(width: 100, height: 40))
        XCTAssertGreaterThan(le.measureCount, m1)
        _ = le.probe(rt, kids[2], CGSize(width: CGFloat.infinity, height: .infinity))
        XCTAssertFalse(SavedMeasures.intrinsic(kids[2], depth: 0))
    }

    func testRemovedLazyListLeavesTheRegistryAndIsFreed() throws {
        let rt = try loomRuntime("""
        state show = true
        VStack {
            if show {
                List {
                    for i in range(20) { Text("row \\(i)") }
                }
            }
        }
        """)
        weak var list: Element?
        weak var parked: Element?
        do {
            let fe = try XCTUnwrap(rt.lazyForEaches.first)
            list = fe
            rt.realize(fe, row: 0)
            parked = rt.realize(fe, row: 1)
            rt.unrealize(fe, row: 1)
        }
        _ = rt.flush()
        XCTAssertNotNil(parked)
        rt.set("show", .bool(false))
        _ = rt.flush()
        XCTAssertTrue(rt.lazyForEaches.isEmpty)
        XCTAssertNil(list)
        XCTAssertNil(parked)
        rt.set("show", .bool(true))
        _ = rt.flush()
        XCTAssertEqual(rt.lazyForEaches.count, 1)
    }

    private final class ImageMeasurer: TextMeasurer {
        var asked: [String] = []
        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 7, height: 17) }
        func imageSize(_ element: Element) -> CGSize {
            asked.append(element.style.image)
            return CGSize(width: 500, height: 400)
        }
    }

    private func imageFrames(_ body: String, asked: [String], file: StaticString = #filePath, line: UInt = #line) throws -> [String: CGRect] {
        let measurer = ImageMeasurer()
        let runtime = LoomRuntime(document: try LoomCompiler.compile("VStack(spacing: 0, alignment: .leading) { \(body) }"))
        LoomHostLayout(measurer: measurer).placePage(runtime, in: CGSize(width: 900, height: 900), realizedRowsOnly: true)
        XCTAssertEqual(Set(measurer.asked), Set(asked), file: file, line: line)
        var frames: [String: CGRect] = [:]
        for id in ["box", "image", "label"] { frames[id] = runtime.root.layoutDescendant(id: id)?.frame }
        return frames
    }

    func testAnImageThatFillsAFixedBoxIsNotAskedForItsSize() throws {
        let filled = try imageFrames("""
        ZStack(alignment: .bottomTrailing) {
            Image("a").fillWidth().fillHeight().id("image")
            Text("x").id("label")
        }.padding(10).frame(width: 120, height: 80).id("box")
        """, asked: [])
        XCTAssertEqual(filled["box"]?.size, CGSize(width: 120, height: 80))
        XCTAssertEqual(filled["image"], CGRect(x: 10, y: 10, width: 100, height: 60))
        XCTAssertEqual(filled["label"], CGRect(x: 103, y: 53, width: 7, height: 17))
    }

    func testAnImageThatFillsABoxSizedByAPercentOrAnAspectIsNotAskedForItsSize() throws {
        let fill = "Image(\"a\").fillWidth().fillHeight().id(\"image\")"
        let boxes: [(String, CGSize)] = [
            (".frame(width: \"50%\", height: 80)", CGSize(width: 450, height: 80)),
            (".frame(width: 120, height: \"50%\")", CGSize(width: 120, height: 450)),
            (".frame(width: \"50%\").aspect(1.5)", CGSize(width: 450, height: 300)),
            (".frame(width: 120).aspect(1.5)", CGSize(width: 120, height: 80)),
            (".frame(width: 120, height: 80).margin(5)", CGSize(width: 120, height: 80))
        ]
        for (box, size) in boxes {
            for content in [fill, "ZStack { Rect(); \(fill) }.fillWidth().fillHeight()", "ZStack { ZStack { \(fill) }.fillWidth().fillHeight() }.fillWidth().fillHeight()"] {
                let frames = try imageFrames("ZStack { ZStack { \(content) }\(box).id(\"box\") }.fillWidth().fillHeight()", asked: [])
                XCTAssertEqual(frames["box"]?.size, size, box)
                XCTAssertEqual(frames["image"], CGRect(origin: .zero, size: size), box)
            }
        }
    }

    func testAnImageIsStillAskedWhereItsSizeCounts() throws {
        let natural = try imageFrames("ZStack { Image(\"a\").id(\"image\") }.frame(width: 120, height: 80).id(\"box\")", asked: ["a"])
        XCTAssertEqual(natural["image"]?.size, CGSize(width: 500, height: 400))
        let oneAxis = try imageFrames("ZStack { Image(\"a\").fillWidth().id(\"image\") }.frame(width: 120, height: 80).id(\"box\")", asked: ["a"])
        XCTAssertEqual(oneAxis["image"]?.size, CGSize(width: 120, height: 400))
        let openBox = try imageFrames("ZStack { Image(\"a\").fillWidth().fillHeight().id(\"image\") }.frame(width: 120).id(\"box\")", asked: ["a"])
        XCTAssertEqual(openBox["box"]?.size, CGSize(width: 120, height: 400))
        let margin = try imageFrames("ZStack { Image(\"a\").fillWidth().fillHeight().margin(5).id(\"image\") }.frame(width: 120, height: 80).id(\"box\")", asked: ["a"])
        XCTAssertEqual(margin["image"], CGRect(x: 5, y: 5, width: 110, height: 70))
        let fill = "Image(\"a\").fillWidth().fillHeight().id(\"image\")"
        let cases: [(String, CGSize)] = [
            ("ZStack { ZStack { \(fill) } }.frame(width: 120, height: 80)", CGSize(width: 500, height: 400)),
            ("ZStack { HStack { \(fill) }.fillWidth().fillHeight() }.frame(width: 120, height: 80)", CGSize(width: 500, height: 80)),
            ("ScrollView { ZStack { \(fill) }.frame(width: 120, height: \"50%\") }", CGSize(width: 120, height: 400)),
            ("ScrollView { ZStack { \(fill) }.frame(width: 120, height: .infinity).aspect(1) }", CGSize(width: 120, height: 400)),
            ("ScrollView(.horizontal) { ZStack { \(fill) }.frame(width: \"50%\", height: 80) }", CGSize(width: 500, height: 80)),
            ("ScrollView(.horizontal) { ZStack { \(fill) }.frame(width: \"50%\", height: 80).frame(maxWidth: 150) }", CGSize(width: 150, height: 80)),
            ("ZStack { \(fill) }.frame(maxWidth: 120).aspect(1)", CGSize(width: 120, height: 400)),
            ("ScrollView { ZStack { \(fill) }.frame(width: 120, height: \"50%\").frame(maxHeight: 450) }", CGSize(width: 120, height: 450)),
            ("ZStack { \(fill) }.frame(width: 120).aspect(0)", CGSize(width: 120, height: 400))
        ]
        for (body, size) in cases {
            XCTAssertEqual(try imageFrames(body, asked: ["a"])["image"]?.size, size, body)
        }
    }

    func testAnImageIsAskedOnceItsBoxStopsBeingFixed() throws {
        let measurer = ImageMeasurer()
        let runtime = LoomRuntime(document: try LoomCompiler.compile("""
        state fixed = true
        VStack(spacing: 0, alignment: .leading) {
            ZStack { Image("a").frame(maxWidth: fixed ? "infinity" : 300, maxHeight: fixed ? "infinity" : 200).id("image") }.frame(width: 120, height: 80).id("box")
        }
        """))
        let engine = LoomHostLayout(measurer: measurer)
        engine.placePage(runtime, in: CGSize(width: 900, height: 900), realizedRowsOnly: true)
        XCTAssertEqual(runtime.root.layoutDescendant(id: "image")?.frame, CGRect(x: 0, y: 0, width: 120, height: 80))
        XCTAssertTrue(measurer.asked.isEmpty)
        runtime.set("fixed", .bool(false))
        _ = runtime.flush()
        engine.placePage(runtime, in: CGSize(width: 900, height: 900), realizedRowsOnly: true)
        XCTAssertEqual(runtime.root.layoutDescendant(id: "image")?.frame.size, CGSize(width: 300, height: 200))
        XCTAssertFalse(measurer.asked.isEmpty)
    }

    func testAPhotoWhoseBoxLosesItsSizeTakesTheSizeOfItsImage() throws {
        for box in [".frame(width: fixed ? 120 : null, height: 80)", ".frame(width: 120).aspect(fixed ? 1.5 : null)", ".frame(width: 120, height: fixed ? \"50%\" : null)"] {
            func frames(_ states: [Bool]) throws -> [CGRect?] {
                let measurer = ImageMeasurer()
                let runtime = LoomRuntime(document: try LoomCompiler.compile("""
                state fixed = \(states[0])
                VStack(spacing: 0, alignment: .leading) {
                    ZStack { ZStack { Image("a").fillWidth().fillHeight().id("image") }.fillWidth().fillHeight() }\(box).id("box")
                }
                """))
                let engine = LoomHostLayout(measurer: measurer)
                engine.placePage(runtime, in: CGSize(width: 900, height: 900), realizedRowsOnly: true)
                XCTAssertEqual(measurer.asked.isEmpty, states[0], box)
                for state in states.dropFirst() {
                    runtime.set("fixed", .bool(state))
                    _ = runtime.flush()
                    engine.placePage(runtime, in: CGSize(width: 900, height: 900), realizedRowsOnly: true)
                }
                return ["box", "image"].map { runtime.root.layoutDescendant(id: $0)?.frame }
            }
            XCTAssertEqual(try frames([true, false]), try frames([false]), box)
            XCTAssertEqual(try frames([true, false, true]), try frames([true]), box)
            XCTAssertNotEqual(try frames([true]), try frames([false]), box)
        }
    }
}
