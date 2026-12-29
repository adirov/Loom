import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class LayoutDirectionTests: LoomUITestCase {
    override func tearDown() {
        LoomView.setInterfaceRightToLeft(false)
        super.tearDown()
    }

    private func view(_ source: String, width: CGFloat = 100, height: CGFloat = 60, rtl: Bool) throws -> LoomView {
        let view = try loomView(source, width: width, height: height, encoded: true)
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        keepWindow(view, deferred: true)
        view.updateNow()
        return view
    }

    private func minX(_ view: LoomView, _ id: String) throws -> CGFloat {
        view.rect(of: try XCTUnwrap(view.element(id: id), id)).minX
    }

    private let row = """
    VStack(alignment: .leading, spacing: 0) {
        HStack(spacing: 4) {
            Rect().fill("red").frame(width: 20, height: 10).id("a")
            Rect().fill("blue").frame(width: 30, height: 10).id("b")
        }.padding(leading: 6).id("row")
        Rect().fill("green").frame(width: 10, height: 10).margin(leading: 3).id("m")
        Spacer()
    }
    """

    func testStacksPaddingAndMarginsRunFromTheTrailingEdge() throws {
        let ltr = try view(row, rtl: false)
        XCTAssertEqual(try minX(ltr, "a"), 6)
        XCTAssertEqual(try minX(ltr, "b"), 30)
        XCTAssertEqual(try minX(ltr, "m"), 3)
        let rtl = try view(row, rtl: true)
        XCTAssertEqual(try minX(rtl, "a"), 100 - 6 - 20)
        XCTAssertEqual(try minX(rtl, "b"), 100 - 6 - 54)
        XCTAssertEqual(try minX(rtl, "m"), 100 - 3 - 10)
    }

    func testLeftToRightModifierKeepsTheSubtreeOrder() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                Rect().fill("red").frame(width: 20, height: 10).id("a")
                Rect().fill("blue").frame(width: 30, height: 10).id("b")
            }.layoutDirection(.leftToRight)
            Spacer()
        }
        """
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try minX(rtl, "a"), 50)
        XCTAssertEqual(try minX(rtl, "b"), 70)
    }

    func testAlignmentAndOverlayFlip() throws {
        let source = """
        ZStack(alignment: .leading) {
            Rect().fill("red").frame(width: 20, height: 10).id("lead")
            Rect().fill("blue").frame(width: 10, height: 10).alignSelf(.trailing).id("trail")
        }.frame(width: 100, height: 60)
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try minX(ltr, "lead"), 0)
        XCTAssertEqual(try minX(ltr, "trail"), 90)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try minX(rtl, "lead"), 80)
        XCTAssertEqual(try minX(rtl, "trail"), 0)
    }

    func testTextAlignsToTheTrailingEdgeAndNaturalTextKeepsItsDirection() throws {
        let source = """
        VStack(spacing: 0) {
            Text("Hello").fillWidth().id("t")
            Text("Hello").textAlign(.natural).fillWidth().id("n")
            Text("Hello").textAlign(.center).fillWidth().id("c")
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.element(id: "t")).style.textAlign, .start)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "t")).style.textAlign, .end)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "n")).style.textAlign, .start)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "c")).style.textAlign, .center)
    }

    func testOffsetsMirrorAndFlippedImagesMirrorOnlyInRightToLeft() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill("red").frame(width: 20, height: 10).offset(x: 7).id("o")
            Rect().fill("blue").frame(width: 20, height: 10).flipsForRightToLeft().id("f")
            Rect().fill("blue").frame(width: 20, height: 10).id("plain")
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "o").first).transform.m41, 7)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "f").first).transform.m11, 1)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "o").first).transform.m41, -7)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "f").first).transform.m11, -1)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "plain").first).transform.m11, 1)
    }

    func testFlippedViewsMirrorInsideListRows() throws {
        let source = """
        List {
            HStack {
                Rect().fill("blue").frame(width: 20, height: 10).flipsForRightToLeft().id("f")
            }
        }
        """
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "f").first).transform.m11, -1)
    }

    func testNamedAnchorsMirrorInRightToLeft() throws {
        let source = """
        state kept = false
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill("red").frame(width: 40, height: 10).anchor(.leading).scale(x: 0.5).id("leading")
            Rect().fill("blue").frame(width: 40, height: 10).anchor(.topTrailing).scale(x: 0.5).id("trailing")
            Rect().fill("green").frame(width: 40, height: 10).anchor(x: 0, y: 0.5).id("point")
        }.frame(width: 100).layoutDirection(kept ? .leftToRight : .rightToLeft)
        """
        let live = try view(source, rtl: true)
        for kept in [false, true, false] {
            live.runtime.set("kept", .bool(kept))
            live.updateNow()
            for (id, expected) in [("leading", CGFloat(kept ? 0 : 1)), ("trailing", kept ? 1 : 0), ("point", 0)] {
                let layer = try XCTUnwrap(live.attachmentLayers(id: id).first)
                XCTAssertEqual(layer.anchorPoint.x, expected, "\(id), kept \(kept)")
                XCTAssertEqual(try XCTUnwrap(layer.superlayer).convert(layer.position, to: live.layer).x - layer.anchorPoint.x * layer.bounds.width, kept ? 0 : 60, "\(id), kept \(kept)")
            }
        }
    }

    func testPaddedLeafContentKeepsItsInsetOnTheLeadingSide() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                Divider().padding(trailing: 10).frame(width: 30, height: 4).id("d")
                Spacer()
            }
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "d").first).frame.minX, 0)
        let rtl = try view(source, rtl: true)
        let divider = try XCTUnwrap(rtl.element(id: "d"))
        XCTAssertEqual(divider.frame.minX, 70)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "d").first.map { $0.convert($0.bounds, to: rtl.layer) }).minX, 80)
        XCTAssertEqual(divider.style.padding, Insets(leading: 10))
        XCTAssertEqual(divider.style.logicalPadding, Insets(trailing: 10))
    }

    func testPerSideBordersKeepTheirLeadingAndTrailingSides() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 30, height: 10).border(.red, leading: 2).id("q")
            Rect().frame(width: 30, height: 10).border(.red, leading: 2).flipsForRightToLeft().id("f")
        }
        """
        func bar(_ view: LoomView, _ id: String) throws -> CGRect {
            let layer = try XCTUnwrap(view.attachmentLayers(id: id).first)
            let rect = try XCTUnwrap(view.pageRect(id: id))
            return (layer.sublayers?.first?.frame ?? layer.convert(layer.bounds, to: view.layer)).offsetBy(dx: -rect.minX, dy: -rect.minY)
        }
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try bar(ltr, "q"), CGRect(x: 0, y: 0, width: 2, height: 10))
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try bar(rtl, "q"), CGRect(x: 28, y: 0, width: 2, height: 10))
        XCTAssertEqual(try bar(rtl, "f"), CGRect(x: 0, y: 0, width: 2, height: 10))
    }

    func testTogglesMirrorTheirKnobInRightToLeft() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Toggle(value: true).id("t")
            Toggle(value: true).layoutDirection(.leftToRight).id("kept")
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "t").first).transform.m11, 1)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "t").first).transform.m11, -1)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "kept").first).transform.m11, 1)
    }

    func testNamedCornersKeepTheirLeadingAndTrailingSides() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill("blue").frame(width: 30, height: 20).cornerRadius(bottomLeading: 4).id("c")
            Rect().fill("blue").frame(width: 30, height: 20).cornerRadius(bottomLeading: 4).flipsForRightToLeft().id("f")
        }
        """
        func corners(_ view: LoomView, _ id: String) throws -> CACornerMask {
            let layer = try XCTUnwrap(view.attachmentLayers(id: id).first)
            return (layer.sublayers?.first ?? layer).maskedCorners
        }
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try corners(ltr, "c"), .layerMinXMaxYCorner)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try corners(rtl, "c"), .layerMaxXMaxYCorner)
        XCTAssertEqual(try corners(rtl, "f"), .layerMinXMaxYCorner)
    }

    func testDocumentsReadTheDirection() throws {
        let source = """
        VStack { Text(env.rtl ? "right" : "left").id("t") }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.element(id: "t")).style.text, "left")
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "t")).style.text, "right")
    }

    func testHorizontalScrollStartsAtTheTrailingEdge() throws {
        let source = """
        ScrollView(.horizontal) {
            HStack(spacing: 0) {
                Rect().fill("red").frame(width: 100, height: 10).id("first")
                Rect().fill("blue").frame(width: 200, height: 10)
            }
        }.frame(width: 100, height: 10).id("s")
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.element(id: "s")).scrollOffset.x, 0)
        let rtl = try view(source, rtl: true)
        let scroll = try XCTUnwrap(rtl.element(id: "s"))
        XCTAssertEqual(scroll.contentSize.width, 300)
        XCTAssertEqual(scroll.scrollOffset.x, 200)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "first")).frame.minX, 200)
    }

    func testHorizontalScrollOffsetsAndEdgesFollowTheLeadingEdge() throws {
        let source = """
        import scroll
        state y = -1
        state g = null
        ScrollView(.horizontal, offset: $y) {
            HStack(spacing: 0) {
                Rect().fill("red").frame(width: 100, height: 10).id("first")
                Rect().fill("blue").frame(width: 40, height: 10).id("second")
                Rect().fill("red").frame(width: 160, height: 10)
            }
        }.frame(width: 100, height: 10).geometry($g).id("s")
        on edge(name) { scroll.to("s", name, false) }
        on item(name) { scroll.to("second", name, false) }
        on by(points) { scroll.by("s", points, false) }
        """
        for rtl in [false, true] {
            let view = try view(source, rtl: rtl)
            let scroll = try XCTUnwrap(view.element(id: "s"))
            func check(_ leading: CGFloat, _ message: String, line: UInt = #line) {
                view.updateNow()
                XCTAssertEqual(scroll.scrollOffset.x, rtl ? 200 - leading : leading, "\(message), rtl \(rtl)", line: line)
                XCTAssertEqual(view.runtime.value(of: "y")?.asDouble, Double(leading), "\(message), rtl \(rtl)", line: line)
                guard case let .record(geometry)? = view.runtime.value(of: "g") else { return XCTFail("no geometry", line: line) }
                XCTAssertEqual(geometry["x"]?.asDouble, Double(leading), "\(message), rtl \(rtl)", line: line)
                XCTAssertEqual(geometry["fromTrailing"]?.asDouble, Double(200 - leading), "\(message), rtl \(rtl)", line: line)
            }
            check(0, "at rest")
            view.handle("edge", [.string("trailing")])
            check(200, "trailing edge")
            view.handle("by", [.int(-50)])
            check(150, "back by 50")
            view.handle("edge", [.string("leading")])
            check(0, "leading edge")
            view.handle("item", [.string("leading")])
            check(100, "leading item")
            view.handle("item", [.string("trailing")])
            check(40, "trailing item")
        }
    }

    func testInterfaceDirectionSwitchesLiveViewsAndBack() throws {
        let live = try view(row, rtl: false)
        XCTAssertEqual(try minX(live, "a"), 6)
        LoomView.setInterfaceRightToLeft(true)
        XCTAssertEqual(live.userInterfaceLayoutDirection, .rightToLeft)
        XCTAssertEqual(try minX(live, "a"), 74)
        XCTAssertEqual(try minX(live, "m"), 87)
        LoomView.setInterfaceRightToLeft(false)
        XCTAssertEqual(try minX(live, "a"), 6)
        XCTAssertEqual(try minX(live, "m"), 3)
        XCTAssertFalse(try XCTUnwrap(live.element(id: "a")).mirroredInParent)
    }

    func testListRowsMirrorInsideTheirRows() throws {
        let source = """
        state items = [1, 2, 3]
        ScrollView {
            List {
                for i in items key i {
                    HStack(spacing: 0) {
                        Text("\\(i)").id("label-\\(i)")
                        Spacer()
                        Rect().fill("red").frame(width: 10, height: 10).id("dot-\\(i)")
                    }.frame(height: 20)
                }
            }
        }.frame(height: 80)
        """
        let rtl = try view(source, height: 80, rtl: true)
        XCTAssertEqual(try minX(rtl, "dot-2"), 0)
        XCTAssertGreaterThan(try minX(rtl, "label-2"), 80)
    }

    func testHorizontalLazyListRealizesTheLeadingRowsAtTheRightEdge() throws {
        let source = """
        state items = []
        ScrollView(.horizontal) {
            List(.horizontal, spacing: 4) {
                for item in items key item.id {
                    Rect().fill("#336699").frame(width: 60).fillHeight().id("cell-\\(item.id)")
                }
            }
        }.frame(width: 400, height: 80).id("strip")
        """
        let view = try loomView(source, width: 400, height: 80, encoded: true)
        view.userInterfaceLayoutDirection = .rightToLeft; keepWindow(view, deferred: true)
        view.runtime.set("items", .list((0..<10_000).map { .record(["id": .int($0)]) }))
        view.updateNow(); view.rustPage?.flushPendingSync()
        XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true))
        let rows = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertLessThan(rows.children.count, 40)
        XCTAssertNotNil(rows.descendant(id: "cell-0")); XCTAssertNotNil(rows.descendant(id: "cell-5"))
        XCTAssertNil(rows.descendant(id: "cell-9000"))
        XCTAssertEqual(try minX(view, "cell-0"), 340, accuracy: 0.5)
        XCTAssertEqual(try minX(view, "cell-1"), 276, accuracy: 0.5)
    }

    func testDragAndSwipeReportLogicalDirection() throws {
        let source = """
        state moved = 0.0
        state grab = 0.0
        VStack(spacing: 0) {
            Rect().fill("red").frame(width: 100, height: 60).onDrag { moved = dx; grab = x }.id("pad")
        }
        """
        for rtl in [false, true] {
            let v = try view(source, rtl: rtl)
            let r = v.rect(of: try XCTUnwrap(v.element(id: "pad")))
            v.gestureMouseDown(CGPoint(x: r.minX + 10, y: r.midY))
            XCTAssertTrue(v.gestureMouseDragged(CGPoint(x: r.minX + 30, y: r.midY)))
            XCTAssertEqual(v.runtime.value(of: "moved")?.asDouble, rtl ? -20 : 20)
            XCTAssertEqual(v.runtime.value(of: "grab")?.asDouble, rtl ? 90 : 10)
        }
        let lists = LoomSwipeOptionLists(LoomRecord([
            "leading": .list([.record(LoomRecord(["id": .string("pin")]))]),
            "trailing": .list([.record(LoomRecord(["id": .string("archive")])), .record(LoomRecord(["id": .string("delete")]))]),
        ]))
        XCTAssertEqual(lists.options(direction: 1, rightToLeft: false, theme: .light).map(\.id), ["pin"])
        XCTAssertEqual(lists.options(direction: -1, rightToLeft: true, theme: .light).map(\.id), ["pin"])
        XCTAssertEqual(lists.options(direction: 1, rightToLeft: true, theme: .light).map(\.id), ["delete", "archive"])
    }

    func testPlainLeftToRightLayoutLeavesDirectionBitsClear() throws {
        let ltr = try view(row, rtl: false)
        var marked = 0
        func walk(_ e: Element) {
            if e.storedDirection != 0 { marked += 1 }
            e.children.forEach(walk)
        }
        walk(ltr.runtime.root)
        XCTAssertEqual(marked, 0)
        XCTAssertFalse(ltr.layoutEngine.rightToLeft)
    }
}
