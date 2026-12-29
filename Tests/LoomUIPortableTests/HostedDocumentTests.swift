import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class HostedDocumentTests: XCTestCase {
    private struct Poses: LoomHitWalkHost {
        static var poses: [String: LoomTransform3D] = [:]
        static func localPose(_ e: Element) -> LoomTransform3D? { poses[e.style.id] }
        static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool { !e.style.roundHit || inHitCircle(e.frame.size, p) }
        static func pinnedRow(of rows: Element) -> (row: Element, dy: CGFloat)? { rows.pinnedHeader }
        static func pinnedShift(of child: Element, in parent: Element) -> CGFloat? { parent.headerShift(of: child) }
    }

    private final class Page {
        let session: LoomLayoutSession
        var document: LoomHostedDocument<Poses> { LoomHostedDocument(runtime: session.runtime, host: Poses()) }

        init(_ source: String, visibleRowsOnly: Bool = false) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: visibleRowsOnly)
            layout()
        }

        func layout() { _ = session.layout(in: CGSize(width: 200, height: 200)) }

        func value(_ name: String) -> Value? { session.runtime.value(of: name) }
    }

    override func tearDown() {
        Poses.poses = [:]
        super.tearDown()
    }

    func testFramesCountEveryParentAndItsScrollOffset() throws {
        let page = try Page("""
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 40, height: 60)
                    Rect().frame(width: 40, height: 300).id("row")
                }
            }.frame(width: 100, height: 100).margin(leading: 30, top: 20).id("scroll")
        }.frame(width: 200, height: 200).id("root")
        """)
        let row = try XCTUnwrap(page.document.element(id: "row"))
        let start = row.layoutFrameInRoot
        XCTAssertEqual(start.minY, 80)
        try XCTUnwrap(page.document.element(id: "scroll")).scrollOffset.y = 25
        XCTAssertEqual(row.layoutFrameInRoot, start.offsetBy(dx: 0, dy: -25))
        XCTAssertTrue(page.document.element(id: "root") === page.session.runtime.root)
        XCTAssertNil(page.document.element(id: "missing"))
        XCTAssertTrue(page.document.hit(CGPoint(x: start.midX, y: 60)) { $0.style.id == "row" }?.element === row)
        XCTAssertNil(page.document.hit(CGPoint(x: start.midX, y: 40)) { $0.style.id == "row" })
    }

    func testTheTopmostClickableElementTakesTheClick() throws {
        let page = try Page("""
        state hit = "none"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 80, height: 80).onTap { hit = "back" }
            Rect().frame(width: 40, height: 40).onTap { hit = "front" }
            Rect().frame(width: 40, height: 40).margin(top: 40).onTap { hit = "disabled" }.disabled(true)
            Rect().frame(width: 40, height: 40).margin(leading: 40, top: 40).hidden(true).onTap { hit = "hidden" }
            Rect().frame(width: 20, height: 20)
        }.frame(width: 200, height: 200)
        """)
        for (x, y, expected) in [(10, 10, "front"), (30, 60, "back"), (60, 60, "back"), (60, 10, "back")] as [(CGFloat, CGFloat, String)] {
            page.session.runtime.set("hit", .string("none"))
            XCTAssertTrue(page.document.takesClick(at: CGPoint(x: x, y: y)))
            XCTAssertTrue(page.document.click(at: CGPoint(x: x, y: y)))
            XCTAssertEqual(page.value("hit"), .string(expected))
        }
        XCTAssertFalse(page.document.takesClick(at: CGPoint(x: 120, y: 120)))
        XCTAssertFalse(page.document.click(at: CGPoint(x: 120, y: 120)))
    }

    func testAToggleFlipsItsBindingOrReportsTheNewValue() throws {
        let page = try Page("""
        state on = false
        state wanted = false
        state taps = 0
        VStack(alignment: .leading, spacing: 0) {
            Toggle(isOn: $on).frame(width: 40, height: 40).onTap { taps += 1 }
            Toggle(value: wanted).frame(width: 40, height: 40).onChange { wanted = newValue }
        }.frame(width: 200, height: 200, alignment: .topLeading)
        """)
        let toggles = page.session.runtime.root.children
        for (index, state) in [(0, "on"), (1, "wanted")] {
            let frame = toggles[index].layoutFrameInRoot
            for expected in [true, false] {
                XCTAssertTrue(page.document.click(at: CGPoint(x: frame.midX, y: frame.midY)))
                XCTAssertEqual(page.value(state), .bool(expected), state)
                page.layout()
            }
        }
        XCTAssertEqual(page.value("taps"), .int(2))
    }

    func testAClickReportsItsPointInTheElementAndTheDocument() throws {
        let page = try Page("""
        state points = []
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).margin(leading: 30, top: 50).onTap { points = [x, y, rootX, rootY] }
        }.frame(width: 200, height: 200)
        """)
        XCTAssertTrue(page.document.click(at: CGPoint(x: 35, y: 62)))
        XCTAssertEqual(page.value("points")?.asList?.map { $0.asDouble }, [5, 12, 35, 62])
    }

    func testPosesShapesAndEscapingChildrenDecideWhatIsHit() throws {
        let page = try Page("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 40).hitShape("circle").id("round")
            ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).id("inner") }.frame(width: 20, height: 20).margin(leading: 60).id("box")
        }.frame(width: 200, height: 200)
        """)
        let inner = try XCTUnwrap(page.document.element(id: "inner"))
        func hit(_ x: CGFloat, _ y: CGFloat) -> String? { page.document.hit(CGPoint(x: x, y: y)) { !$0.style.id.isEmpty }?.element.style.id }
        XCTAssertEqual(hit(20, 20), "round")
        XCTAssertNil(hit(2, 2))
        XCTAssertEqual(hit(70, 10), "inner")
        Poses.poses["inner"] = LoomTransform3D.identity.translatedBy(x: 0, y: 100, z: 0)
        Poses.notePose(inner, true)
        XCTAssertEqual(hit(70, 110), "inner")
        XCTAssertNil(hit(70, 60))
        XCTAssertEqual(hit(70, 10), "box")
    }

    func testAHeaderThatStaysAtTheTopTakesTheClickAndNotTheRowBehindIt() throws {
        let page = try Page("""
        state taps = []
        ScrollView {
            List(spacing: 0) {
                for i in range(12) key i { Rect().frame(width: 200, height: 40).sticky(i % 6 == 0).onTap { taps = taps + [i] }.id("r\\(i)") }
            }
        }.frame(width: 200, height: 200).id("list")
        """, visibleRowsOnly: true)
        func hit(_ y: CGFloat) -> String? { page.document.hit(CGPoint(x: 10, y: y)) { $0.style.onTap != nil }?.element.style.id }
        XCTAssertEqual([10, 50, 110].map(hit), ["r0", "r1", "r2"])
        let list = try XCTUnwrap(page.document.element(id: "list"))
        for (offset, expected) in [(90, ["r0", "r3", "r5"]), (210, ["r0", "r6", "r8"]), (250, ["r6", "r7", "r9"]), (0, ["r0", "r1", "r2"])] as [(CGFloat, [String])] {
            list.scrollOffset.y = offset
            page.layout()
            XCTAssertEqual([5, 50, 110].map(hit), expected, "\(offset)")
        }
        list.scrollOffset.y = 90
        page.layout()
        XCTAssertTrue(page.document.click(at: CGPoint(x: 10, y: 20)))
        XCTAssertTrue(page.document.click(at: CGPoint(x: 10, y: 45)))
        XCTAssertEqual(page.value("taps"), .list([.int(0), .int(3)]))
    }

    func testABusyElementTakesTheClickWithoutActing() throws {
        let page = try Page("""
        state loading = true
        state taps = 0
        state behind = 0
        state on = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200).onTap { behind += 1 }
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: 40).onTap { taps += 1 }
                Toggle(isOn: $on).id("toggle")
            }.busy(loading)
            Rect().frame(width: 40, height: 40).margin(leading: 160).onTap { loading = false }
        }.frame(width: 200, height: 200)
        """)
        let toggle = try XCTUnwrap(page.document.element(id: "toggle")).layoutFrameInRoot
        let points = [CGPoint(x: 20, y: 20), CGPoint(x: toggle.midX, y: toggle.midY)]
        for point in points { XCTAssertFalse(page.document.click(at: point)) }
        XCTAssertEqual(page.value("taps"), .int(0))
        XCTAssertEqual(page.value("behind"), .int(0))
        XCTAssertEqual(page.value("on"), .bool(false))

        XCTAssertTrue(page.document.click(at: CGPoint(x: 180, y: 20)))
        page.layout()
        for point in points { XCTAssertTrue(page.document.click(at: point)) }
        XCTAssertEqual(page.value("taps"), .int(1))
        XCTAssertEqual(page.value("on"), .bool(true))
    }

    func testAnElementHiddenSinceTheLastLayoutTakesNoClick() throws {
        let page = try Page("""
        state gone = false
        ZStack { Rect().fillWidth().fillHeight().onTap { gone = true } }.hidden(gone).frame(width: 200, height: 200)
        """)
        XCTAssertTrue(page.document.click(at: CGPoint(x: 20, y: 20)))
        _ = page.session.runtime.flush()
        XCTAssertFalse(page.document.click(at: CGPoint(x: 20, y: 20)))
    }

    func testAScrollPathCarriesTheViewAndEverythingInIt() throws {
        let page = try Page("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 10).margin(leading: 10, top: 10).id("child") }.frame(width: 40, height: 40)
                .offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5], opacity: [1, 0.2]).id("view")
        }.frame(width: 200, height: 200)
        """)
        let view = try XCTUnwrap(page.document.element(id: "view")), child = try XCTUnwrap(page.document.element(id: "child"))
        Poses.poses["view"] = LoomTransform3D.identity.translatedBy(x: 10, y: 100, z: 0)
        Poses.notePose(view, true)
        var document = page.document
        for (offset, place, opacity) in [(nil, CGRect(x: 20, y: 110, width: 20, height: 10), 1), (0, CGRect(x: 20, y: 110, width: 20, height: 10), 1),
                                         (200, CGRect(x: 55, y: 5, width: 10, height: 5), 0.2)] as [(CGFloat?, CGRect, CGFloat)] {
            document.pageOffset = offset
            XCTAssertEqual(document.posedFrame(of: child), place)
            XCTAssertEqual(document.posedLayer(of: child).frame, place)
            XCTAssertEqual(document.pageOffset.flatMap { LoomScrollPath(view)?.change(at: $0)?.opacity } ?? 1, opacity)
            XCTAssertEqual(document.pageOffset.flatMap { LoomScrollPath(child)?.change(at: $0)?.opacity } ?? 0.5, 0.5)
        }
    }

    func testAPathScalesBeforeTheOwnPoseOfTheViewAndMovesAfterIt() throws {
        let page = try Page("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Rect().frame(width: 10, height: 10).id("child") }.frame(width: 40, height: 40)
                .scrollPath(offset: 0, at: [0, 100], x: [0, 30], scale: [1, 0.5]).id("view")
        }.frame(width: 200, height: 200)
        """)
        let view = try XCTUnwrap(page.document.element(id: "view")), child = try XCTUnwrap(page.document.element(id: "child"))
        Poses.poses["view"] = LoomTransform3D(affine: CGAffineTransform(scaleX: -1, y: 1))
        Poses.notePose(view, true)
        var document = page.document
        document.pageOffset = 100
        XCTAssertEqual(document.posedFrame(of: child), CGRect(x: 65, y: 0, width: 5, height: 5))
    }
}
