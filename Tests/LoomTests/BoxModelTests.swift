import XCTest
@testable import LoomCore
@testable import LoomCompiler

final class BaselineMeasurer: TextMeasurer {
    var baselineReads: [String: Int] = [:]

    func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
        let size = CGFloat(element.effectiveFont.size ?? 10)
        return CGSize(width: CGFloat(element.style.text.count) * size / 2, height: size * 1.25)
    }
    func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
    func firstBaseline(_ element: Element) -> CGFloat? {
        baselineReads[element.style.id, default: 0] += 1
        return CGFloat(element.effectiveFont.size ?? 10)
    }
}

final class BoxModelTests: XCTestCase {
    private func layout(_ source: String, _ size: CGSize, measurer: TextMeasurer = FixedMeasurer()) throws -> Element {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
        _ = rt.flush()
        LoomHostLayout(measurer: measurer).placePage(rt, in: size)
        return rt.root
    }

    private func find(_ root: Element, _ id: String) -> Element { (root.style.id == id ? root : root.descendant(id: id))! }

    func testCircleUsesItsHeightInAHorizontalScrollView() throws {
        let root = try layout("""
        ScrollView(.horizontal) {
            Circle().frame(height: 24).id("dot")
            Circle().frame(width: 16, height: 28).id("next")
        }.frame(width: 30, height: 28)
        """, CGSize(width: 30, height: 28))
        XCTAssertEqual(find(root, "dot").frame.size, CGSize(width: 24, height: 24))
        XCTAssertEqual(find(root, "next").frame, CGRect(x: 24, y: 0, width: 16, height: 28))
        XCTAssertEqual(root.contentSize.width, 40)
    }

    func testTallerScrollViewThatOnceRubberBandedStaysWithinItsContent() throws {
        let runtime = try loomRuntime("""
        ScrollView {
            Rect().frame(height: 500)
        }.id("scroll")
        """)
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        engine.placePage(runtime, in: CGSize(width: 100, height: 200))
        let scroll = find(runtime.root, "scroll")
        scroll.elasticOffsets = true
        scroll.scrollOffset.y = 300
        engine.placePage(runtime, in: CGSize(width: 100, height: 300))
        XCTAssertEqual(scroll.scrollOffset.y, 200)
        scroll.scrollOffset.y = 220
        engine.placePage(runtime, in: CGSize(width: 100, height: 350))
        XCTAssertEqual(scroll.scrollOffset.y, 170)
    }

    func testNaturalScrollHeightIncludesBothContentInsets() throws {
        let root = try layout("""
        VStack(spacing: 0) {
            ScrollView {
                Rect().frame(height: 30).id("row")
            }.contentInsets(top: 4, bottom: 6).padding(v: 5).id("scroll")
            Rect().frame(height: 10).id("footer")
        }
        """, CGSize(width: 200, height: CGFloat.infinity))
        let scroll = find(root, "scroll")
        XCTAssertEqual(find(root, "row").frame.minY, 9)
        XCTAssertEqual(scroll.frame.height, 50)
        XCTAssertEqual(scroll.contentSize.height, 50)
        XCTAssertEqual(scroll.maxScrollOffset, 0)
        XCTAssertEqual(find(root, "footer").frame.minY, 50)
    }

    func testGridCellsWithAFrameKeepTheirSize() throws {
        let root = try layout("""
        Grid(columns: 2, spacing: 10) {
            Circle().frame(width: 28, height: 28).id("dot")
            Text("Short").frame(height: 20).id("short")
            Rect().frame(width: "50%", height: 40).id("half")
            Rect().frame(height: 60).margin(h: 5).id("tall")
            Text("Free").id("free")
            Rect().frame(width: 150, height: 30).id("wide")
            Rect().frame(width: "100%", height: "infinity").id("filling")
            Rect().frame(width: 20, height: 24).id("small")
        }.frame(width: 210)
        """, CGSize(width: 210, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "dot").frame, CGRect(x: 0, y: 0, width: 28, height: 28))
        XCTAssertEqual(find(root, "short").frame, CGRect(x: 110, y: 0, width: 100, height: 20))
        XCTAssertEqual(find(root, "half").frame, CGRect(x: 0, y: 38, width: 50, height: 40))
        XCTAssertEqual(find(root, "tall").frame, CGRect(x: 115, y: 38, width: 90, height: 60))
        XCTAssertEqual(find(root, "free").frame, CGRect(x: 0, y: 108, width: 100, height: 30))
        XCTAssertEqual(find(root, "wide").frame, CGRect(x: 110, y: 108, width: 100, height: 30))
        XCTAssertEqual(find(root, "filling").frame, CGRect(x: 0, y: 148, width: 100, height: 24))
        XCTAssertEqual(find(root, "small").frame, CGRect(x: 110, y: 148, width: 20, height: 24))
        XCTAssertEqual(root.frame.height, 172)
    }

    func testWrapRemeasuresFillChildWhenMarginsForceANewRow() throws {
        let root = try layout("""
        Wrap(spacing: 4) {
            Rect().frame(width: 120, height: 20)
            Rect().frame(height: 30).frame(minWidth: 70).fillWidth().margin(h: 8).id("field")
        }.frame(width: 200)
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "field").frame, CGRect(x: 8, y: 24, width: 184, height: 30))
    }

    func testWrapFillChildTakesTheRestOfItsRow() throws {
        let root = try layout("""
        Wrap(spacing: 4) {
            Rect().frame(width: 60, height: 20).id("a")
            Rect().frame(width: 60, height: 20).id("b")
            Rect().frame(height: 30).frame(minWidth: 50).fillWidth().id("field")
        }.frame(width: 200)
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "field").frame, CGRect(x: 128, y: 0, width: 72, height: 30))
        let wrapped = try layout("""
        Wrap(spacing: 4) {
            Rect().frame(width: 60, height: 20).id("a")
            Rect().frame(width: 60, height: 20).id("b")
            Rect().frame(height: 30).frame(minWidth: 80).fillWidth().id("field")
        }.frame(width: 200)
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(wrapped, "field").frame, CGRect(x: 0, y: 24, width: 200, height: 30))
        let plain = try layout("""
        Wrap(spacing: 4) {
            Rect().frame(width: 60, height: 20).id("a")
            Rect().frame(height: 30).fillWidth().id("field")
        }.frame(width: 200)
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(plain, "field").frame, CGRect(x: 0, y: 24, width: 200, height: 30))
    }

    func testWrapKeepsItsRowWithAFractionalSpacing() throws {
        let root = try layout("""
        VStack(spacing: 0, alignment: .leading) {
            Wrap(spacing: 4.4) {
                Rect().frame(width: 40, height: 20)
                Rect().frame(width: 40, height: 20).id("last")
            }
            Rect().frame(width: 10, height: 10).id("next")
        }.fillWidth()
        """, CGSize(width: 300, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "last").frame.minX, 44.4, accuracy: 0.001)
        XCTAssertEqual(find(root, "last").frame.minY, 0)
        XCTAssertEqual(find(root, "next").frame.minY, 20)
    }

    func testLeadingChildTracksMirroredParentResize() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        VStack(alignment: .leading) {
            Rect().frame(width: 100, height: 20).id("tile")
        }
        """), trust: .untrusted))
        _ = rt.flush()
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        engine.rightToLeft = true
        for width: CGFloat in [100, 240, 100] {
            engine.placePage(rt, in: CGSize(width: width, height: 20))
            XCTAssertEqual(find(rt.root, "tile").frame.maxX, width)
        }
    }

    func testMarginIsOutsideTheFrame() throws {
        let root = try layout("""
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 50, height: 20).margin(top: 6, leading: 10, bottom: 4).id("a")
            Rect().frame(width: 50, height: 20).id("b")
        }
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "a").frame, CGRect(x: 10, y: 6, width: 50, height: 20))
        XCTAssertEqual(find(root, "b").frame.minY, 30)
        XCTAssertEqual(root.frame.height, 50)
    }

    func testMarginFormsAndFillWidth() throws {
        let root = try layout("""
        VStack(spacing: 0) {
            Rect().frame(height: 10).fillWidth().margin(h: 12, v: 3).id("a")
            Rect().frame(height: 10).fillWidth().margin(5).id("b")
        }
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "a").frame, CGRect(x: 12, y: 3, width: 176, height: 10))
        XCTAssertEqual(find(root, "b").frame, CGRect(x: 5, y: 21, width: 190, height: 10))
    }

    func testMarginInHStackAndZStack() throws {
        let root = try layout("""
        VStack(spacing: 0) {
            HStack(spacing: 0) { Rect().frame(width: 20, height: 20).margin(trailing: 8).id("a"); Rect().frame(width: 20, height: 20).id("b") }
            ZStack(alignment: .topLeading) { Rect().frame(width: 100, height: 40); Rect().frame(width: 10, height: 10).margin(top: 5, leading: 7).id("z") }
        }
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "b").frame.minX - find(root, "a").frame.maxX, 8)
        let z = find(root, "z")
        XCTAssertEqual(z.frame.origin, CGPoint(x: 7, y: 5))
    }

    func testLaterPaddingAndMarginSidesSurviveAChangeOfTheEarlierValue() throws {
        let chains = [
            ".padding(compact ? 6 : 12).padding(top: 0)",
            ".padding(h: compact ? 6 : 12).padding(leading: 2)",
            ".padding(top: compact ? 6 : 12).padding(3)",
            ".padding(compact ? 6 : 12).padding(bottom: compact ? 1 : 2)",
            ".margin(compact ? 6 : 12).margin(bottom: 1)",
            ".margin(leading: compact ? 6 : 12).margin(h: 4)"
        ]
        for chain in chains {
            let document = try LoomCompiler.compile("state compact = false\nVStack { Text(\"Title\")\(chain).id(\"title\") }")
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
            for compact in [true, false] {
                runtime.set("compact", .bool(compact))
                _ = runtime.flush()
                let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: ["compact": .bool(compact)], trust: .untrusted))
                let updated = find(runtime.root, "title").style, expected = find(fresh.root, "title").style
                XCTAssertEqual(updated.padding, expected.padding, "\(chain) compact \(compact)")
                XCTAssertEqual(updated.margin, expected.margin, "\(chain) compact \(compact)")
            }
        }
    }

    func testModifiersOfAGroupFollowTheState() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        state open = false
        state log = []
        component Details() { Group { Text("One"); Text("Two") } }
        VStack {
            Group { Text("Direct").id("text") }.hidden(!open).color(open ? "#FF0000" : "#0000FF").id("direct").onChange(of: open) { log.append(newValue) }
            Details().hidden(!open).id("component")
            for row in [1, 2] key row { Group { Text("Row") }.hidden(open == (row == 1)).id("row-\\(row)") }
        }
        """), trust: .untrusted))
        _ = rt.flush()
        for open in [false, true, false] {
            rt.set("open", .bool(open))
            _ = rt.flush()
            XCTAssertEqual(find(rt.root, "direct").style.hidden, !open)
            XCTAssertEqual(find(rt.root, "component").style.hidden, !open)
            XCTAssertEqual(find(rt.root, "row-1").style.hidden, open)
            XCTAssertEqual(find(rt.root, "row-2").style.hidden, !open)
            XCTAssertEqual(find(rt.root, "text").effectiveForeground, ColorRef(.string(open ? "#FF0000" : "#0000FF")))
        }
        XCTAssertEqual(rt.value(of: "log"), .list([.bool(true), .bool(false)]))
    }

    func testHiddenGroupsAndConditionsLeaveNoGap() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        state open = false
        component Label(open) { if open { Text("Open") } else { Text("Closed") } }
        component Rows() { for row in [1, 2] key row { Text("Row") } }
        VStack(spacing: 4) {
            Group { Text("One"); Text("Two") }.hidden(!open)
            Label(open: open).hidden(!open)
            Rows().hidden(!open)
            Text("Last").id("last")
        }
        """), trust: .untrusted))
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        for open in [false, true, false] {
            rt.set("open", .bool(open))
            _ = rt.flush()
            engine.placePage(rt, in: CGSize(width: 200, height: CGFloat.infinity))
            XCTAssertEqual(find(rt.root, "last").frame.minY, open ? 100 : 0)
        }
    }

    func testPercentSizes() throws {
        let root = try layout("""
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 50%, height: 10).id("a")
            HStack(spacing: 0) { Rect().frame(width: 25%, height: 10).id("b"); Text("abc").id("t") }.fillWidth()
        }
        """, CGSize(width: 300, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "a").frame.width, 150)
        XCTAssertEqual(find(root, "b").frame.width, 75)
    }

    func testPercentInNestedContainersIsTakenOnce() throws {
        let root = try layout("""
        VStack(spacing: 0, alignment: .leading) {
            VStack(spacing: 0, alignment: .leading) {
                VStack(spacing: 0, alignment: .leading) { Rect().frame(width: "50%", height: 10).id("column") }
            }
            ZStack(alignment: .topLeading) { Rect().frame(width: "25%", height: 10).id("layer") }
            Wrap(spacing: 10) {
                Rect().frame(width: "40%", height: 10).id("first")
                Rect().frame(width: "40%", height: 10).id("second")
            }
            ZStack(alignment: .topLeading) {
                HStack(spacing: 0, alignment: .top) { Rect().frame(width: 10, height: "50%").id("row") }
            }.frame(height: 80)
        }
        """, CGSize(width: 400, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "column").frame.width, 200)
        XCTAssertEqual(find(root, "layer").frame.width, 100)
        XCTAssertEqual(find(root, "first").frame.width, 160)
        XCTAssertEqual(find(root, "second").frame.origin, CGPoint(x: 170, y: 0))
        XCTAssertEqual(find(root, "row").frame.height, 40)
    }

    func testPercentFromAnExpression() throws {
        let root = try layout("""
        state p = 40
        VStack(alignment: .leading) { Rect().frame(width: "\\(p)%", height: 10).id("a") }
        """, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "a").frame.width, 80)
    }

    func testPercentBeforeNonBreakingSpace() throws {
        let doc = try LoomCompiler.compile("state width = 50%\u{a0}\nText(str(17%\u{a0}5))")
        XCTAssertEqual(doc.state[0].initial, .string("50%"))
        XCTAssertEqual(try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .untrusted)).root.style.text, "2")
    }

    func testPercentIsNotModulo() throws {
        let doc = try LoomCompiler.compile("state a = 7\nstate b = 50%\nText(\"\\(a % 4) \\(a %4)\").frame(width: 10%)")
        XCTAssertEqual(doc.state[1].initial, .string("50%"))
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .untrusted))
        _ = rt.flush()
        XCTAssertEqual(rt.root.style.text, "3 3")
        XCTAssertEqual(rt.root.style.widthPercent ?? 0, 0.1, accuracy: 0.0001)
    }

    func testPercentLiteralsIgnoreCommentsBeforeTheDelimiter() throws {
        let root = try layout("""
        state proportion = 50% // Half the parent width.
        ZStack {
            Rect().frame(width: proportion, height: 20).id("half")
            Rect().frame(width: 25% /* One quarter. */ /* Of the parent. */, height: 20).id("quarter")
            Text(str(17% /* The right operand follows
             this block comment. */ 5)).id("remainder")
        }.frame(width: 200, height: 80)
        """, CGSize(width: 200, height: 80))
        XCTAssertEqual(find(root, "half").frame.width, 100)
        XCTAssertEqual(find(root, "quarter").frame.width, 50)
        XCTAssertEqual(find(root, "remainder").style.text, "2")
    }

    func testAlignSelfOverridesTheStack() throws {
        let root = try layout("""
        VStack(alignment: .leading) {
            VStack(spacing: 0, alignment: .leading) {
                Text("hello world").id("msg")
                Text("12:00").alignSelf(.trailing).id("time")
            }.id("bubble")
        }
        """, CGSize(width: 300, height: CGFloat.infinity))
        let bubble = find(root, "bubble")
        XCTAssertEqual(bubble.frame.width, 77)
        XCTAssertEqual(find(root, "time").frame.maxX, 77)
        XCTAssertEqual(find(root, "msg").frame.minX, 0)
    }

    func testFirstBaselineAlignment() throws {
        let root = try layout("""
        HStack(spacing: 4, alignment: .firstBaseline) {
            Text("12").font(size: 24).id("big")
            Text("/ mo").font(size: 12).id("small")
            Rect().frame(width: 8, height: 8).id("box")
        }.id("row")
        """, CGSize(width: 300, height: 100), measurer: BaselineMeasurer())
        let big = find(root, "big"), small = find(root, "small"), box = find(root, "box")
        XCTAssertEqual(big.frame.minY + 24, small.frame.minY + 12)
        XCTAssertEqual(box.frame.maxY, big.frame.minY + 24)
        XCTAssertEqual(find(root, "row").layoutChildren.map { $0.frame.minY }.min(), 0)
    }

    func testBaselineIgnoresAChildWithItsOwnAlignment() throws {
        let root = try layout("""
        HStack(alignment: .firstBaseline) {
            HStack(alignment: .firstBaseline) {
                Rect().frame(width: 40, height: 40).alignSelf(.top)
                Text("Ann").font(size: 14).id("name")
            }.id("row")
            Text("12:00").font(size: 10).id("time")
        }
        """, CGSize(width: 320, height: 100), measurer: BaselineMeasurer())
        XCTAssertEqual(find(root, "row").frame.minY, 0)
        XCTAssertEqual(find(root, "name").frame.minY, 0)
        XCTAssertEqual(find(root, "time").frame.minY, 4)
    }

    func testNestedBaselineUsesTheWidthAllocatedToAGrowingRow() throws {
        let runtime = try loomRuntime("""
        state width = 200
        HStack(spacing: 0, alignment: .firstBaseline) {
            HStack(spacing: 0, alignment: .firstBaseline) {
                HStack(spacing: 0, alignment: .firstBaseline) {
                    Text("A").font(size: 12).id("inner")
                    Rect().frame(width: "50%").aspect(1).id("marker")
                }.frame(width: 40).grow(1).id("growing")
            }.frame(width: width).id("middle")
            Text("B").font(size: 12).id("outer")
        }
        """)
        let engine = LoomHostLayout(measurer: BaselineMeasurer())
        for width in [200, 80, 120, 40, 250, 200] {
            runtime.set("width", .int(width))
            _ = runtime.flush()
            let root = try XCTUnwrap(runtime.root)
            engine.placePage(runtime, in: CGSize(width: 320, height: 160))
            let row = find(root, "growing")
            let top = find(root, "middle").frame.minY + row.frame.minY
            XCTAssertEqual(row.frame.width, CGFloat(width))
            XCTAssertEqual(find(root, "marker").frame.height, CGFloat(width) / 2)
            XCTAssertEqual(top + find(root, "inner").frame.minY, find(root, "outer").frame.minY)
            settle(root)
        }
    }

    func testDoublingNestedFlexibleRowsKeepsBaselineWorkBounded() throws {
        func measurements(depth: Int) throws -> Int {
            var row = "Text(\"A\").font(size: 12)"
            for _ in 0..<depth {
                row = """
                HStack(spacing: 0, alignment: .firstBaseline) {
                    \(row)
                    Rect().frame(width: "50%").aspect(1)
                }.frame(width: 40).grow(1)
                """
            }
            let source = """
            HStack(spacing: 0, alignment: .firstBaseline) {
                \(row)
                Text("B").font(size: 12)
            }
            """
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
            _ = runtime.flush()
            let engine = LoomHostLayout(measurer: BaselineMeasurer())
            for width in [320, 180, 320] {
                engine.placePage(runtime, in: CGSize(width: width, height: 160))
            }
            return engine.measureCount
        }
        let shallow = try measurements(depth: 6)
        XCTAssertLessThanOrEqual(try measurements(depth: 12), 4 * shallow)
    }

    func testNestedBaselineMeasuresBothLabelsEquallyOften() throws {
        for unitSize in [12, 26] {
            let measurer = BaselineMeasurer()
            let root = try layout("""
            HStack(spacing: 4, alignment: .firstBaseline) {
                HStack(spacing: 2, alignment: .firstBaseline) {
                    Text("USD").font(size: \(unitSize)).id("unit")
                    Text("42").font(size: 24).id("price")
                }.padding(top: 3).id("amount")
                Text("per seat").font(size: 14).id("period")
            }
            """, CGSize(width: 320, height: 100), measurer: measurer)
            let amount = find(root, "amount")
            let baseline = find(root, "period").frame.minY + 14
            XCTAssertEqual(amount.frame.minY + find(root, "unit").frame.minY + CGFloat(unitSize), baseline)
            XCTAssertEqual(amount.frame.minY + find(root, "price").frame.minY + 24, baseline)
            XCTAssertGreaterThan(measurer.baselineReads["price", default: 0], 0)
            XCTAssertEqual(measurer.baselineReads["unit"], measurer.baselineReads["price"])
        }
    }

    func testNestedBaselineKeepsTheHeightFallbackForMissingBaselines() throws {
        let root = try layout("""
        HStack(alignment: .firstBaseline) {
            HStack(alignment: .firstBaseline) {
                Rect().frame(width: 8, height: 8)
                Text("42").font(size: 24)
            }.id("amount")
            HStack(alignment: .firstBaseline) {
                Text("USD").font(size: 12)
                Rect().frame(width: 8, height: 32).id("marker")
            }.id("status")
            Text("per seat").font(size: 14).id("period")
        }
        """, CGSize(width: 320, height: 100), measurer: BaselineMeasurer())
        let baseline = find(root, "period").frame.minY + 14
        XCTAssertEqual(find(root, "amount").frame.maxY, baseline)
        XCTAssertEqual(find(root, "status").frame.minY + find(root, "marker").frame.maxY, baseline)
    }

    func testBaselineThroughAVStack() throws {
        let root = try layout("""
        HStack(spacing: 0, alignment: .firstBaseline) {
            VStack(spacing: 0) { Text("A").font(size: 20).id("a"); Text("sub").font(size: 10) }.padding(top: 4)
            Text("b").font(size: 10).id("b")
        }
        """, CGSize(width: 300, height: 100), measurer: BaselineMeasurer())
        XCTAssertEqual(find(root, "a").frame.minY + 20, find(root, "b").frame.minY + 10)
    }

    func testBaselineThroughNestedStacksFollowsTheFirstChildsAlignSelf() throws {
        for container in ["HStack", "ZStack"] {
            let root = try layout("""
            HStack(spacing: 0, alignment: .firstBaseline) {
                \(container)(spacing: 0) {
                    Text("A").font(size: 20).alignSelf(.top).id("a")
                    Rect().frame(width: 10, height: 60)
                }.id("inner")
                Text("b").font(size: 10).id("b")
            }
            """, CGSize(width: 300, height: 100), measurer: BaselineMeasurer())
            XCTAssertEqual(find(root, "a").frame.minY, 0, container)
            XCTAssertEqual(find(root, "inner").frame.minY + 20, find(root, "b").frame.minY + 10, container)
        }
    }

    func testBaselineThroughAVStackFollowsItsJustification() throws {
        for justify in ["center", "end", "start"] {
            let root = try layout("""
            HStack(spacing: 0, alignment: .firstBaseline) {
                VStack(spacing: 0) { Text("A").font(size: 20).id("a") }.justify(.\(justify)).frame(height: 60).id("column")
                Text("b").font(size: 10).id("b")
            }
            """, CGSize(width: 300, height: 100), measurer: BaselineMeasurer())
            XCTAssertEqual(find(root, "column").frame.minY + find(root, "a").frame.minY + 20, find(root, "b").frame.minY + 10, justify)
        }
    }

    func testViewsThatSpanABaselineRowDoNotMoveItsText() throws {
        let row = """
        Text("12").font(size: 20).id("number")
        Divider().id("divider")
        Text("members").font(size: 10).id("label")
        Rect().frame(width: 3).fillHeight().id("bar")
        Rect().frame(width: 3).id("line")
        """
        let nested = """
        HStack(alignment: .firstBaseline) {
            HStack(alignment: .firstBaseline) { Rect().frame(width: 3).fillHeight(); \(row) }.id("row")
            Text("online").font(size: 20).id("outer")
        }
        """
        for rows in ["HStack(alignment: .firstBaseline) { \(row) }.id(\"row\")", nested] {
            let root = try layout("VStack(alignment: .leading) { \(rows) }", CGSize(width: 400, height: 100), measurer: BaselineMeasurer())
            XCTAssertEqual(find(root, "row").frame.height, 25, rows)
            XCTAssertEqual(find(root, "number").frame.minY, 0, rows)
            XCTAssertEqual(find(root, "label").frame.minY, 10, rows)
            for id in ["divider", "bar", "line"] {
                XCTAssertEqual(find(root, id).frame.minY, 0, "\(id) \(rows)")
                XCTAssertEqual(find(root, id).frame.height, 25, "\(id) \(rows)")
            }
        }
        let root = try layout("VStack { \(nested) }", CGSize(width: 400, height: 100), measurer: BaselineMeasurer())
        XCTAssertEqual(find(root, "row").frame.minY, 0)
        XCTAssertEqual(find(root, "outer").frame.minY, 0)
    }

    func testLineHeightInheritsLikeFont() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("VStack { Text(\"a\").id(\"a\"); Text(\"b\").lineHeight(points: 20).id(\"b\") }.font(size: 14).lineHeight(1.3)"), trust: .untrusted))
        _ = rt.flush()
        var a: Element?, b: Element?
        rt.root.forEachDescendant { if $0.style.id == "a" { a = $0 } else if $0.style.id == "b" { b = $0 } }
        XCTAssertEqual(a?.effectiveFont.lineHeightMultiple ?? 0, 1.3, accuracy: 0.001)
        XCTAssertEqual(a?.effectiveFont.lineHeight(pointSize: 14) ?? 0, 18.2, accuracy: 0.01)
        XCTAssertEqual(b?.effectiveFont.lineHeightPoints, 20)
        XCTAssertNil(b?.effectiveFont.lineHeightMultiple)
        XCTAssertEqual(MemoryLayout<FontSpec>.size, 53)
    }

    func testChangingAnInheritedLineHeightLaysOutTheTextAgain() throws {
        final class LineMeasurer: TextMeasurer {
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
                CGSize(width: 40, height: element.effectiveFont.lineHeight(pointSize: 10) ?? 12)
            }
            func imageSize(_ element: Element) -> CGSize { .zero }
        }
        for modifier in ["lineHeight(loose ? 2 : 1)", "lineHeight(points: loose ? 20 : 10)"] {
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
            state loose = false
            VStack(spacing: 0) { HStack { Text("Note").id("note") } }.\(modifier)
            """), trust: .untrusted))
            let engine = LoomHostLayout(measurer: LineMeasurer())
            for (loose, height) in [(false, 10), (true, 20), (false, 10)] as [(Bool, CGFloat)] {
                runtime.set("loose", .bool(loose))
                _ = runtime.flush()
                engine.placePage(runtime, in: CGSize(width: 200, height: 200))
                XCTAssertEqual(find(runtime.root, "note").frame.height, height, "\(modifier) loose \(loose)")
            }
        }
    }

    func testAspectHeightFollowsTheLimitedWidth() throws {
        let root = try layout("""
        VStack(spacing: 0) {
            Rect().frame(width: "100%", maxWidth: 200).aspect(2).id("capped")
            Rect().frame(width: 40, minWidth: 100).aspect(2).id("raised")
        }
        """, CGSize(width: 400, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "capped").frame.size, CGSize(width: 200, height: 100))
        XCTAssertEqual(find(root, "raised").frame.size, CGSize(width: 100, height: 50))
    }

    func testAspectWidthFollowsTheLimitedHeight() throws {
        let root = try layout("""
        HStack(spacing: 0) {
            Rect().frame(height: "100%", maxHeight: 50).aspect(2).id("capped")
            Rect().frame(height: 40, minHeight: 60).aspect(2).id("raised")
        }
        """, CGSize(width: 400, height: 200))
        XCTAssertEqual(find(root, "capped").frame.size, CGSize(width: 100, height: 50))
        XCTAssertEqual(find(root, "raised").frame.size, CGSize(width: 120, height: 60))
    }

    func testMinimumWidthWrapsTheContentAtThatWidth() throws {
        let label = "Text(\"aaaaaaaaaaaaaaaa\").frame(minWidth: 140).id(\"label\")"
        for parent in ["VStack(spacing: 0, alignment: .leading)", "ZStack", "ScrollView", "Wrap"] {
            let root = try layout("\(parent) { \(label) }", CGSize(width: 70, height: 100))
            XCTAssertEqual(find(root, "label").frame.size, CGSize(width: 140, height: 16), parent)
        }
        let value = "Text(\"bbbbbbbbbbbbbbbbbbbb\")"
        for siblings in ["Rect().frame(width: 100, height: 10)", value, "\(value); \(value)"] {
            let root = try layout("HStack(spacing: 0, alignment: .top) { \(label); \(siblings) }", CGSize(width: 200, height: CGFloat.infinity))
            XCTAssertEqual(find(root, "label").frame.size, CGSize(width: 140, height: 16), siblings)
        }
    }

    func testTextPlacedBelowItsMinimumWidthKeepsAllItsLines() throws {
        let label = "Text(\"aaaaaaaaaaaaaaaa\").frame(minWidth: 140).id(\"label\")"
        for source in ["List { \(label) }", "Grid(columns: 1) { \(label) }", "ViewThatFits { \(label) }",
                       "VStack(alignment: .stretch) { \(label) }", "VStack { \(label).fillWidth() }", "ZStack { \(label).fillWidth() }"] {
            let root = try layout(source, CGSize(width: 70, height: CGFloat.infinity))
            XCTAssertEqual(find(root, "label").frame.size, CGSize(width: 70, height: 32), source)
        }
    }

    func testAspectOfAShapeDoesNotDependOnTheOfferedHeight() throws {
        let root = try layout("""
        VStack(spacing: 0) {
            ZStack(alignment: .top) {
                Rect().fillWidth().aspect(2).id("cover")
                Rect().aspect(4).id("banner")
            }.frame(height: 300)
            HStack(spacing: 0) {
                Rect().grow().aspect(2).id("preview")
                Rect().frame(height: 150).grow()
            }
            VStack(spacing: 0) { Rect().grow().aspect(2).id("rest") }.frame(height: 40)
            ZStack { Rect().fillWidth().fillHeight().aspect(2).id("filled") }.frame(height: 30)
            LazyGrid(columns: 4, spacing: 0, cellHeight: 50) { Rect().aspect(1).id("cell") }
        }
        """, CGSize(width: 400, height: CGFloat.infinity))
        XCTAssertEqual(find(root, "cover").frame, CGRect(x: 0, y: 0, width: 400, height: 200))
        XCTAssertEqual(find(root, "banner").frame, CGRect(x: 0, y: 0, width: 400, height: 100))
        XCTAssertEqual(find(root, "preview").frame, CGRect(x: 0, y: 25, width: 200, height: 100))
        XCTAssertEqual(find(root, "rest").frame.size, CGSize(width: 400, height: 40))
        XCTAssertEqual(find(root, "filled").frame.size, CGSize(width: 400, height: 30))
        XCTAssertEqual(find(root, "cell").frame.size, CGSize(width: 100, height: 50))
    }

    func testBoxPropertiesCompile() throws {
        let doc = try LoomCompiler.compile("""
        VStack {
            Rect().cornerRadius(topLeading: 6, topTrailing: 6)
            Rect().cornerRadius(18).cornerRadius(bottomTrailing: 4)
            Text("q").border(.blue, leading: 4)
            Text("r").border(bottom: 1)
            Rect().border(.separator, 1, dash: [4, 2])
        }
        """)
        let props = doc.nodes.flatMap { $0.props.map(\.key) }
        XCTAssertEqual(props.filter { $0 == .corners }.count, 2)
        XCTAssertEqual(props.filter { $0 == .borderSides }.count, 2)
        XCTAssertTrue(props.contains(.dash))
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().cornerRadius(top: 4)"))
    }

    func testOldDocumentsLayOutTheSame() throws {
        let source = "VStack(spacing: 6) { HStack { Text(\"a\"); Spacer(); Text(\"bb\") }.padding(8); Rect().frame(height: 10) }"
        let root = try layout(source, CGSize(width: 200, height: CGFloat.infinity))
        XCTAssertEqual(root.frame.height, 48)
        XCTAssertNil(root.style.layoutBox)
    }


    func testAspectRatioWithFillHeightComputesWidthFromHeight() throws {
        let root = try layout("""
        HStack(spacing: 0) {
            Rect().fillHeight().aspect(2).id("wide")
        }.frame(width: 200, height: 60)
        """, CGSize(width: 200, height: 60))
        XCTAssertEqual(find(root, "wide").frame, CGRect(x: 40, y: 0, width: 120, height: 60))
    }

    func testEagerGridHonorsRowSpacingCellHeightAndMinCellWidth() throws {
        let spaced = try layout("""
        Grid(columns: 2, spacing: 10, rowSpacing: 24, cellHeight: 30) {
            Rect().id("a")
            Rect().id("b")
            Rect().id("c")
        }.id("grid")
        """, CGSize(width: 110, height: CGFloat.infinity))
        XCTAssertEqual(find(spaced, "a").frame, CGRect(x: 0, y: 0, width: 50, height: 30))
        XCTAssertEqual(find(spaced, "b").frame, CGRect(x: 60, y: 0, width: 50, height: 30))
        XCTAssertEqual(find(spaced, "c").frame, CGRect(x: 0, y: 54, width: 50, height: 30))
        XCTAssertEqual(find(spaced, "grid").frame.height, 84)

        let adaptive = try layout("""
        Grid(minCellWidth: 80, spacing: 10) {
            Rect().frame(height: 20).id("first")
            Rect().frame(height: 20).id("second")
            Rect().frame(height: 20).id("third")
        }
        """, CGSize(width: 260, height: CGFloat.infinity))
        XCTAssertEqual(find(adaptive, "first").frame.minY, 0)
        XCTAssertEqual(find(adaptive, "second").frame.minY, 0)
        XCTAssertEqual(find(adaptive, "third").frame.minY, 0)
        XCTAssertEqual(find(adaptive, "third").frame.width, 80, accuracy: 0.01)
    }
}
