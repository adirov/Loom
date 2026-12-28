import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ScrollMediaOrderTests: LoomUITestCase {
    private var media: [String: EmptyControl] = [:]

    override func tearDown() {
        media = [:]
        super.tearDown()
    }

    private static func rows(pill: String, extra: String = "") -> String {
        #"""
        state rows = [1, 2, 3]
        state top = 0
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r {
                    ZStack(alignment: .bottomTrailing) {
                        Media("photo:\(r)").frame(width: 200, height: 120).id("m\(r)")
                        \#(pill)
                    }.frame(height: 130).fillWidth().id("row\(r)")
                }
            }
        }
        \#(extra)
        """#
    }

    private static let pill = #"Rect().frame(width: 40, height: 18).background(.accent).cornerRadius(9).margin(6).id("pill\(r)")"#

    private func makeView(_ source: String, follow: Bool = true, native: Bool = false, lifts: Bool = true, inScrolls: Bool = false, size: NSSize = NSSize(width: 300, height: 400), rows: [Int]? = nil) throws -> LoomView {
        let doc = try LoomCompiler.compile(source)
        let view = LoomView(document: try Document(data: doc.encoded()), frame: NSRect(origin: .zero, size: size))
        view.aboveNativesInScrolls = inScrolls
        view.hostedViewsFollowScroll = native
        view.mediaFollowsScroll = follow
        view.liftsContentOverMedia = lifts
        view.media = { [weak self] e, _ in
            let row = EmptyControl()
            self?.media[e.style.image] = row
            return row
        }
        keepWindow(view, frame: NSRect(origin: .zero, size: size), deferred: true)
        if let rows { view.runtime.set("rows", .list(rows.map { .int($0) })) }
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func document(_ view: LoomView) throws -> LoomMediaScrollContainer.Document {
        let scroll = try XCTUnwrap(view.firstScroll())
        return try XCTUnwrap(view.mediaContainers[ObjectIdentifier(scroll)]).document
    }

    private func layer(_ view: LoomView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer)
    }

    func testContentDeclaredAfterMediaDrawsAboveItInsideAScroll() throws {
        for native in [false, true] {
            let view = try makeView(Self.rows(pill: Self.pill), native: native)
            let document = try document(view)
            let raised = try XCTUnwrap(document.raised)
            XCTAssertNil(view.raisedView, "scrolled content never uses the screen-wide raised view")
            for r in 1...3 {
                let photo = try XCTUnwrap(media["photo:\(r)"]?.view)
                XCTAssertTrue(photo.superview === document)
                let photoIndex = try XCTUnwrap(document.subviews.firstIndex(of: photo))
                let raisedIndex = try XCTUnwrap(document.subviews.firstIndex(of: raised))
                XCTAssertLessThan(photoIndex, raisedIndex)
                XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), raised.content))
                XCTAssertNotNil(view.renderer.overMedia[ObjectIdentifier(try XCTUnwrap(view.element(id: "pill\(r)")))])
            }
            XCTAssertEqual(view.renderer.scrollRaised.count, 3)
            XCTAssertTrue(view.renderer.raised.isEmpty)
        }
    }

    func testContentWrappedInAConditionalIsLiftedByItsOwnViews() throws {
        let pill = #"if r != 2 { Rect().frame(width: 40, height: 18).background(.accent).cornerRadius(9).margin(6).id("pill\(r)") }"#
        for native in [false, true] {
            let view = try makeView(Self.rows(pill: pill), native: native)
            let raised = try XCTUnwrap(try document(view).raised, "a later if still lifts what it shows")
            for r in [1, 3] {
                let element = try XCTUnwrap(view.element(id: "pill\(r)"))
                XCTAssertNotNil(view.renderer.overMedia[ObjectIdentifier(element)])
                XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), raised.content))
                XCTAssertTrue(view.rect(of: try XCTUnwrap(view.element(id: "m\(r)"))).intersects(view.rect(of: element)))
            }
            XCTAssertNil(view.element(id: "pill2"))
            XCTAssertEqual(view.renderer.scrollRaised.count, 2)
            view.runtime.set("rows", .list([.int(1)]))
            view.updateNow()
            CATransaction.flush()
            XCTAssertEqual(view.renderer.scrollRaised.count, 1)
        }
    }

    func testTheLiftedPillKeepsItsLayoutRect() throws {
        let view = try makeView(Self.rows(pill: Self.pill))
        for r in 1...3 {
            let pill = try XCTUnwrap(view.element(id: "pill\(r)"))
            let photo = try XCTUnwrap(view.element(id: "m\(r)"))
            XCTAssertEqual(view.rect(of: pill), view.frameInRoot(pill))
            XCTAssertTrue(view.rect(of: photo).intersects(view.rect(of: pill)))
        }
    }

    func testContentThatDoesNotOverlapMediaStaysInTheScrollContent() throws {
        let view = try makeView(#"""
        state rows = [1, 2, 3]
        ScrollView {
            List(spacing: 0) {
                for r in rows key r {
                    VStack(spacing: 0) {
                        Rect().frame(height: 10).fillWidth().background(.accent).id("before\(r)")
                        Media("photo:\(r)").frame(width: 200, height: 120).id("m\(r)")
                        Rect().frame(height: 20).fillWidth().background(.accent).id("after\(r)")
                    }
                }
            }
        }
        """#)
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        for r in 1...3 {
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "before\(r)"), content))
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "after\(r)"), content))
        }
        XCTAssertTrue(view.renderer.overMedia.isEmpty)
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
        XCTAssertNil(try document(view).raised, "no extra view when nothing overlaps hosted media")
    }

    func testSingleMediaRowsKeepTheLayerlessFastPath() throws {
        let view = try makeView(#"""
        state rows = [1, 2, 3, 4, 5, 6, 7, 8]
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r { Media("row:\(r)").frame(height: 50).fillWidth().id("m\(r)") }
            }
        }
        """#)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: -20)
        CATransaction.flush()
        XCTAssertFalse(view.followFast.isEmpty)
        XCTAssertTrue(view.renderer.overMedia.isEmpty)
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
        XCTAssertNil(try document(view).raised)
    }

    func testFollowedMediaSkipStaysOnWithLiftedContent() throws {
        let view = try makeView(Self.rows(pill: Self.pill), rows: Array(1...6))
        XCTAssertNil(view.raisedView)
        XCTAssertFalse(view.renderer.scrollRaised.isEmpty)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: -10)
        CATransaction.flush()
        XCTAssertNil(view.raisedView)
        XCTAssertFalse(view.renderer.scrollRaised.isEmpty)
    }

    func testExplicitAboveNativesInsideAScrollTakesTheOptInRoute() throws {
        let source = """
        ScrollView {
            VStack {
                Media("video").frame(height: 100).fillWidth()
                Rect().frame(width: 40, height: 40).background(.accent).id("chip").aboveNatives()
            }
        }
        """
        let ignored = try makeView(source)
        let content = try XCTUnwrap((ignored.firstScroll()?.renderObject as? ScrollLayer)?.content)
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(ignored, "chip"), content))
        XCTAssertTrue(ignored.renderer.scrollRaised.isEmpty)
        XCTAssertTrue(ignored.renderer.raised.isEmpty)

        let view = try makeView(source, inScrolls: true)
        let document = try document(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        let raised = try XCTUnwrap(view.scrollRaisedViews[ObjectIdentifier(scroll)])
        XCTAssertNil(view.raisedView)
        XCTAssertTrue(raised.superview === document)
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "chip"), raised.content))
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
        XCTAssertEqual(view.renderer.raised.count, 1)
    }

    func testDocumentOrderAndExplicitAboveNativesShareTheContainerInAStableOrder() throws {
        let view = try makeView("""
        ScrollView {
            VStack {
                ZStack(alignment: .bottomTrailing) {
                    Media("video").frame(height: 100).fillWidth()
                    Rect().frame(width: 30, height: 16).background(.accent).id("pill")
                }
                Rect().frame(width: 40, height: 40).background(.accent).id("chip").aboveNatives()
            }
        }
        """, inScrolls: true)
        let document = try document(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        let lifted = try XCTUnwrap(document.raised)
        let explicit = try XCTUnwrap(view.scrollRaisedViews[ObjectIdentifier(scroll)])
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill"), lifted.content))
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "chip"), explicit.content))
        let video = try XCTUnwrap(media["video"]?.view)
        let order = document.subviews
        let indices = [video, lifted, explicit].compactMap { v in order.firstIndex { $0 === v } }
        XCTAssertEqual(indices.count, 3)
        XCTAssertEqual(indices, indices.sorted())
        view.updateNow()
        CATransaction.flush()
        XCTAssertTrue(document.subviews.elementsEqual(order, by: ===))
    }

    func testLiftingNeedsTheScreenToOptIn() throws {
        for native in [false, true] {
            let view = try makeView(Self.rows(pill: Self.pill), native: native, lifts: false)
            let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
            for r in 1...3 { XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), content)) }
            XCTAssertTrue(view.renderer.overMedia.isEmpty)
            XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
            XCTAssertNil(try document(view).raised)
        }
    }

    func testOptingInLaterLiftsTheContent() throws {
        let view = try makeView(Self.rows(pill: Self.pill), lifts: false)
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
        view.liftsContentOverMedia = true
        CATransaction.flush()
        let raised = try XCTUnwrap(try document(view).raised)
        for r in 1...3 { XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), raised.content)) }
        view.liftsContentOverMedia = false
        CATransaction.flush()
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        for r in 1...3 { XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), content)) }
        XCTAssertTrue(view.renderer.overMedia.isEmpty)
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
    }

    func testLiftingNeedsMediaThatFollowsTheScroll() throws {
        let view = try makeView(Self.rows(pill: Self.pill), follow: false)
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill1"), content))
        XCTAssertTrue(view.renderer.overMedia.isEmpty)
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
    }

    func testASiblingHoldingMediaIsNeverLiftedAndContentAfterItIs() throws {
        let view = try makeView(#"""
        state rows = [1, 2, 3]
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r {
                    ZStack(alignment: .topLeading) {
                        Media("photo:\(r)").frame(width: 200, height: 120).id("m\(r)")
                        ZStack { Media("thumb:\(r)").frame(width: 30, height: 30) }.id("box\(r)")
                        Rect().frame(width: 40, height: 18).background(.accent).offset(x: 120, y: 90).id("pill\(r)")
                    }.frame(height: 130).fillWidth().id("row\(r)")
                }
            }
        }
        """#)
        let raised = try XCTUnwrap(try document(view).raised)
        for r in 1...3 {
            let pill = try XCTUnwrap(view.element(id: "pill\(r)"))
            let box = try XCTUnwrap(view.element(id: "box\(r)"))
            XCTAssertNil(view.renderer.overMedia[ObjectIdentifier(box)], "a sibling holding media is never lifted")
            XCTAssertNil(view.renderer.scrollRaised[ObjectIdentifier(box)])
            XCTAssertNotNil(view.renderer.overMedia[ObjectIdentifier(pill)], "content after every media of the level draws above them")
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), raised.content))
        }
    }

    func testContentBetweenTwoMediaIsNotLiftedOverTheLaterOne() throws {
        let view = try makeView(#"""
        state rows = [1, 2, 3]
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r {
                    ZStack(alignment: .topLeading) {
                        Media("photo:\(r)").frame(width: 200, height: 120).id("m\(r)")
                        Rect().frame(width: 40, height: 18).background(.accent).offset(x: 100, y: 60).id("mid\(r)")
                        Media("thumb:\(r)").frame(width: 60, height: 60).offset(x: 90, y: 50).id("t\(r)")
                        Rect().frame(width: 40, height: 18).background(.accent).offset(x: 100, y: 90).id("pill\(r)")
                    }.frame(height: 130).fillWidth().id("row\(r)")
                }
            }
        }
        """#)
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        let raised = try XCTUnwrap(try document(view).raised)
        for r in 1...3 {
            XCTAssertNil(view.renderer.overMedia[ObjectIdentifier(try XCTUnwrap(view.element(id: "mid\(r)")))])
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "mid\(r)"), content))
            XCTAssertNotNil(view.renderer.overMedia[ObjectIdentifier(try XCTUnwrap(view.element(id: "pill\(r)")))])
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), raised.content))
        }
    }

    func testLiftedContentDropsWhenALaterMediaOrABlockerAppears() throws {
        let view = try makeView(#"""
        state rows = [1, 2, 3]
        state late = false
        state faded = false
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for r in rows key r {
                    ZStack(alignment: .topLeading) {
                        Media("photo:\(r)").frame(width: 200, height: 120).id("m\(r)")
                        Rect().frame(width: 40, height: 18).background(.accent).offset(x: 100, y: 60).id("pill\(r)")
                        if late { Media("late:\(r)").frame(width: 20, height: 20).offset(x: 260, y: 100) }
                    }.opacity(faded ? 0.5 : 1).frame(height: 130).fillWidth().id("row\(r)")
                }
            }
        }
        """#)
        let pill = try XCTUnwrap(view.element(id: "pill2"))
        XCTAssertNotNil(view.renderer.overMedia[ObjectIdentifier(pill)])
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill2"), try XCTUnwrap(try document(view).raised).content))
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        for flag in ["late", "faded"] {
            view.runtime.set(flag, .bool(true))
            view.updateNow()
            CATransaction.flush()
            XCTAssertNil(view.renderer.scrollRaised[ObjectIdentifier(pill)], flag)
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill2"), content), flag)
            view.runtime.set(flag, .bool(false))
            view.updateNow()
            CATransaction.flush()
            XCTAssertNotNil(view.renderer.scrollRaised[ObjectIdentifier(pill)], flag)
            XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill2"), try XCTUnwrap(try document(view).raised).content), flag)
        }
    }

    func testContentUnderATransformedAncestorIsNotLifted() throws {
        for modifier in [".pressScale(0.95)", ".opacity(0.5)", ".scale(0.9)"] {
            let view = try makeView(#"""
            state rows = [1, 2, 3]
            ScrollView(anchor: .bottom) {
                List(spacing: 0) {
                    for r in rows key r {
                        ZStack(alignment: .bottomTrailing) {
                            Media("photo:\(r)").frame(width: 200, height: 120).id("m\(r)")
                            \#(Self.pill)
                        }\#(modifier).frame(height: 130).fillWidth().id("row\(r)")
                    }
                }
            }
            """#)
            let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
            for r in 1...3 { XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill\(r)"), content), modifier) }
            XCTAssertTrue(view.renderer.overMedia.isEmpty, modifier)
            XCTAssertTrue(view.renderer.scrollRaised.isEmpty, modifier)
        }
    }

    func testTheSwitchKeepsEverythingInTheContent() throws {
        let view = try loomView(Self.rows(pill: Self.pill), width: 300, height: 400, encoded: true)
        view.liftsContentOverMedia = true
        view.renderer.liftsOverMedia = false
        view.mediaFollowsScroll = true
        view.media = { _, _ in EmptyControl() }
        view.updateNow()
        let content = try XCTUnwrap((view.firstScroll()?.renderObject as? ScrollLayer)?.content)
        XCTAssertTrue(LoomLayerOrder.reaches(try layer(view, "pill1"), content))
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
    }

    func testRowsScrolledAwayDropTheirAnchorsAndComeBack() throws {
        let view = try makeView(Self.rows(pill: Self.pill), rows: Array(1...40))
        let scroll = try XCTUnwrap(view.firstScroll())
        let visible = Set(view.renderer.scrollRaised.values.compactMap { $0.element?.style.id })
        XCTAssertFalse(visible.isEmpty)
        view.scroll(scroll, toOffset: 0, animated: false)
        view.updateNow()
        CATransaction.flush()
        let top = Set(view.renderer.scrollRaised.values.compactMap { $0.element?.style.id })
        XCTAssertFalse(top.isEmpty)
        XCTAssertTrue(top.isDisjoint(with: visible), "anchors of recycled rows are dropped")
        XCTAssertTrue(view.renderer.scrollRaised.values.allSatisfy { $0.element?.rendered == true })
        let raised = try XCTUnwrap(try document(view).raised)
        XCTAssertEqual(raised.content.sublayers?.count, view.renderer.scrollRaised.count)
        view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false)
        view.updateNow()
        CATransaction.flush()
        let back = Set(view.renderer.scrollRaised.values.compactMap { $0.element?.style.id })
        XCTAssertEqual(back, visible)
        for id in back {
            let pill = try XCTUnwrap(view.element(id: id))
            XCTAssertTrue(LoomLayerOrder.reaches(try XCTUnwrap(pill.renderObject as? CALayer), raised.content))
            XCTAssertEqual(view.rect(of: pill), view.frameInRoot(pill))
        }
    }

    func testAnchorsFollowRowShifts() throws {
        let view = try makeView(Self.rows(pill: Self.pill), rows: [1, 2, 3, 4])
        let pill = try XCTUnwrap(view.element(id: "pill2"))
        let before = try XCTUnwrap(view.renderer.scrollRaised[ObjectIdentifier(pill)]).origin
        view.runtime.set("rows", .list([0, 1, 2, 3, 4].map { .int($0) }))
        view.updateNow()
        CATransaction.flush()
        let after = try XCTUnwrap(view.renderer.scrollRaised[ObjectIdentifier(pill)]).origin
        XCTAssertEqual(after.y - before.y, 130, accuracy: 0.5)
        XCTAssertEqual(view.rect(of: pill), view.frameInRoot(pill))
    }

    func testClicksOnThePillReachLoomAndTheRestReachesTheMedia() throws {
        let view = try makeView(Self.rows(pill: Self.pill))
        let pill = view.rect(of: try XCTUnwrap(view.element(id: "pill3")))
        let photoView = try XCTUnwrap(media["photo:3"]?.view)
        let photo = photoView.convert(photoView.bounds, to: view)
        func hit(_ p: CGPoint) -> NSView? { view.hitTest(view.convert(p, to: view.superview)) }
        XCTAssertTrue(hit(CGPoint(x: pill.midX, y: pill.midY)) === view)
        XCTAssertTrue(hit(CGPoint(x: photo.minX + 10, y: photo.minY + 10)) === photoView)
    }

    func testMediaAddedLaterStaysBelowTheLiftedContentAndTheOverlayStaysOnTop() throws {
        let view = try makeView(Self.rows(pill: Self.pill))
        let overlay = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 2000))
        view.mediaScrollOverlay = overlay
        let document = try document(view)
        let raised = try XCTUnwrap(document.raised)
        XCTAssertTrue(document.subviews.last === overlay)
        let extra = NSView()
        document.addSubview(extra)
        XCTAssertTrue(document.subviews.last === overlay)
        let raisedIndex = try XCTUnwrap(document.subviews.firstIndex(of: raised))
        XCTAssertEqual(raisedIndex, document.subviews.count - 2)
        let late = NSView()
        document.addMedia(late)
        XCTAssertLessThan(try XCTUnwrap(document.subviews.firstIndex(of: late)), try XCTUnwrap(document.subviews.firstIndex(of: raised)))
        view.mediaScrollOverlay = nil
        document.addSubview(NSView())
        XCTAssertTrue(document.subviews.last === raised)
    }

    func testRemovingTheLiftedContentRemovesTheView() throws {
        let view = try makeView(Self.rows(pill: Self.pill))
        XCTAssertNotNil(try document(view).raised)
        view.runtime.set("rows", .list([]))
        view.updateNow()
        CATransaction.flush()
        XCTAssertTrue(view.renderer.scrollRaised.isEmpty)
        if let scroll = view.firstScroll(), let container = view.mediaContainers[ObjectIdentifier(scroll)] {
            XCTAssertNil(container.document.raised)
        }
    }

    func testTheSnapshotIncludesLiftedContent() throws {
        let view = try makeView(Self.rows(pill: ##"Rect().frame(width: 300, height: 130).background("#ff0000").id("pill\(r)")"##))
        let png = try XCTUnwrap(view.snapshotPNG(scale: 1))
        let rep = try XCTUnwrap(NSBitmapImageRep(data: png))
        let rect = view.rect(of: try XCTUnwrap(view.element(id: "pill3")))
        let c = try XCTUnwrap(rep.colorAt(x: Int(rect.midX), y: Int(rect.midY))?.usingColorSpace(.sRGB))
        XCTAssertGreaterThan(c.redComponent, 0.9)
        XCTAssertLessThan(c.greenComponent, 0.3)
    }
}
