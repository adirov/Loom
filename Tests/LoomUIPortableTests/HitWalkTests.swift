import LoomCompiler
@testable import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class HitWalkTests: XCTestCase {
    private final class Host: LoomHitWalkHost {
        static var poses: [String: LoomTransform3D] = [:]
        static var window: Range<Int>?
        static func localPose(_ e: Element) -> LoomTransform3D? { poses[e.style.id] }
        static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool { !e.style.roundHit || inHitCircle(e.frame.size, p) }
        static func lazyHitWindow(_ e: Element, _ p: CGPoint) -> Range<Int>? { window }

        let session: LoomLayoutSession
        var glide: CGFloat = 0
        var backToFront = false
        var plugin: (Element) -> LoomTransform3D? = { _ in nil }
        var content: (Element) -> CGAffineTransform? = { _ in nil }
        private let width: CGFloat

        init(_ source: String, width: CGFloat = 200) throws {
            self.width = width
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedTextMeasurer(), trust: .app, visibleRowsOnly: true)
            layout()
        }

        func layout() {
            _ = session.runtime.flush()
            session.engine.placePage(session.runtime, in: CGSize(width: width, height: 200), realizedRowsOnly: true)
        }

        func visibleOffsetY(_ e: Element) -> CGFloat { e.scrollOffset.y + glide }
        func pluginPose(_ e: Element) -> LoomTransform3D? { plugin(e) }
        func pluginContentPose(_ e: Element) -> CGAffineTransform? { content(e) }
        func hitChildren(_ e: Element) -> [Element] { backToFront ? e.children.reversed() : Self.shownChildren(e) }

        func element(_ id: String) throws -> Element { try XCTUnwrap(session.runtime.root.style.id == id ? session.runtime.root : session.runtime.root.descendant(id: id), id) }

        func hit(_ x: CGFloat, _ y: CGFloat, posing: Bool = false, _ match: (Element) -> Bool = { !$0.style.id.isEmpty }) -> String? {
            let p = CGPoint(x: x, y: y)
            let transforms = Self.poses
            if !posing { Self.poses = [:] }
            defer { Self.poses = transforms }
            let found = walkPosingHit(session.runtime.root, p, posing) { e, _ in match(e) }
            return found.map { "\($0.0.style.id) \(Int($0.1.x)),\(Int($0.1.y))" }
        }

        func all(_ x: CGFloat, _ y: CGFloat, posing: Bool = false) -> [String] {
            var ids: [String] = []
            XCTAssertNil(hit(x, y, posing: posing) { ids.append($0.style.id); return false })
            return ids
        }
    }

    override func tearDown() {
        Host.poses = [:]
        Host.window = nil
        super.tearDown()
    }

    private func stack() throws -> Host {
        let host = try Host("""
        state shown = true
        HStack(alignment: .top, spacing: 0) {
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 100, height: 100).id("back")
                if shown { ZStack(alignment: .bottomTrailing) { Rect().frame(width: 20, height: 20).id("inner") }.frame(width: 60, height: 60).id("box") }
            }.frame(width: 100, height: 100).id("cell")
            Circle().frame(width: 40, height: 40).hitShape("circle").id("round")
        }.id("root")
        """, width: 140)
        XCTAssertEqual(try host.element("root").frame.size, CGSize(width: 140, height: 200))
        XCTAssertEqual(try ["cell", "back", "box"].map { try host.element($0).frame.origin }, [.zero, .zero, .zero])
        XCTAssertEqual(try host.element("inner").frame, CGRect(x: 40, y: 40, width: 20, height: 20))
        XCTAssertEqual(try host.element("round").frame, CGRect(x: 100, y: 0, width: 40, height: 40))
        return host
    }

    func testTheFrontmostElementUnderThePointIsFound() throws {
        for posing in [false, true] {
            let host = try stack()
            XCTAssertEqual(host.hit(43, 44, posing: posing), "inner 3,4")
            XCTAssertEqual(host.all(43, 44, posing: posing), ["inner", "box", "back", "cell", "root"])
            XCTAssertEqual(host.hit(30, 50, posing: posing), "box 30,50")
            XCTAssertEqual(host.hit(90, 90, posing: posing), "back 90,90")
            XCTAssertEqual(host.hit(130, 180, posing: posing), "root 130,180")
            XCTAssertNil(host.hit(141, 10, posing: posing))
            XCTAssertEqual(host.hit(43, 44, posing: posing) { $0.style.id == "back" }, "back 43,44")
            host.backToFront = true
            XCTAssertEqual(host.hit(43, 44, posing: posing), "back 43,44")
        }
    }

    func testHiddenElementsAndTheCornersOfRoundOnesAreMissed() throws {
        for posing in [false, true] {
            let host = try stack()
            XCTAssertEqual(host.hit(120, 20, posing: posing), "round 20,20")
            XCTAssertEqual(host.hit(101, 1, posing: posing), "root 101,1")
            try host.element("box").storedStyle.hidden = true
            XCTAssertEqual(host.hit(43, 44, posing: posing), "back 43,44")
            host.session.runtime.set("shown", .bool(false))
            host.layout()
            XCTAssertEqual(host.all(43, 44, posing: posing), ["back", "cell", "root"])
        }
    }

    func testScrolledContentIsHitWhereItIsShown() throws {
        let host = try Host("""
        ScrollView { VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 200, height: 150).id("first")
            ScrollView(.horizontal) { HStack(spacing: 0) {
                Rect().frame(width: 150, height: 50).id("left")
                Rect().frame(width: 150, height: 50).id("right")
            } }.frame(width: 200, height: 50).id("strip")
            Rect().frame(width: 200, height: 400).id("last")
        } }.fillWidth().fillHeight().id("list")
        """)
        for posing in [false, true] {
            try host.element("list").scrollOffset.y = 100
            try host.element("strip").scrollOffset.x = 60
            host.glide = 0
            XCTAssertEqual(host.hit(10, 20, posing: posing), "first 10,120")
            XCTAssertEqual(host.hit(10, 60, posing: posing), "left 70,10")
            XCTAssertEqual(host.hit(100, 60, posing: posing), "right 10,10")
            XCTAssertEqual(host.hit(10, 120, posing: posing), "last 10,20")
            host.glide = 30
            XCTAssertEqual(host.hit(10, 20, posing: posing) { $0.style.id == "strip" || $0.style.id == "list" }, "strip 10,0")
            XCTAssertEqual(host.hit(10, 20, posing: posing) { $0.style.id == "list" }, "list 10,20")
        }
    }

    func testOnlyRowsNearThePointAndThePinnedOneAreTried() throws {
        for posing in [false, true] {
            let host = try Host("ScrollView { List(spacing: 0) { for i in range(0, 12) key i { Rect().frame(width: 200, height: 20).id(\"r\\(i)\") } } }.id(\"list\")")
            let rows = try XCTUnwrap(host.session.runtime.lazyForEaches.first)
            for index in 0..<12 where index != 5 { host.session.runtime.realize(rows, row: index) }
            host.layout()
            XCTAssertEqual(host.hit(10, 65, posing: posing), "r3 10,5")
            Host.window = 4..<8
            XCTAssertEqual(host.hit(10, 65, posing: posing), "list 10,65")
            XCTAssertEqual(host.hit(10, 125, posing: posing), "r6 10,5")
            XCTAssertEqual(host.hit(10, 105, posing: posing), "list 10,105")
            let behind = try host.element("r4"), place = behind.frame
            behind.frame = try host.element("r6").frame
            XCTAssertEqual(host.all(10, 125, posing: posing), ["r6", "r4", "", "list"])
            behind.frame = place

            let pinned = try XCTUnwrap(rows.lazyRows?[1])
            rows.pinnedRow = (pinned, 100)
            XCTAssertEqual(host.hit(10, 125, posing: posing), "r1 10,5")
            XCTAssertEqual(host.all(10, 125, posing: posing).prefix(2), ["r1", "r6"])
            Host.window = 0..<4
            XCTAssertEqual(host.all(10, 25, posing: posing), ["", "list"])
            Host.window = nil
            XCTAssertEqual(host.hit(10, 125, posing: posing), "r1 10,5")
            XCTAssertEqual(host.hit(10, 25, posing: posing), "list 10,25")
            rows.pinnedRow = nil
            XCTAssertEqual(host.hit(10, 25, posing: posing), "r1 10,5")
        }
    }

    func testOnlyTheHeaderOfAPinnedRowIsHitWhereItIsPinned() throws {
        for posing in [false, true] {
            let host = try Host("""
            ScrollView { List(spacing: 0) { for i in range(0, 6) key i {
                if i == 0 { Rect().frame(width: 200, height: 20).sticky().id("head") }
                Rect().frame(width: 200, height: 20).id("r\\(i)")
            } } }.id("list")
            """)
            let rows = try XCTUnwrap(host.session.runtime.lazyForEaches.first)
            for index in 0..<6 { host.session.runtime.realize(rows, row: index) }
            host.layout()
            rows.pinnedRow = (try XCTUnwrap(rows.lazyRows?[0]), 60)
            XCTAssertEqual(host.all(10, 65, posing: posing).filter { !$0.isEmpty }, ["head", "r2", "list"])
            XCTAssertEqual(host.hit(10, 25, posing: posing), "r0 10,5")
            XCTAssertEqual(host.hit(10, 85, posing: posing), "r3 10,5")
            XCTAssertEqual(host.hit(10, 5, posing: posing), "list 10,5")
            XCTAssertEqual(rows.pinnedViews.map(\.style.id), ["head"])
        }
    }

    private func pose(_ id: String, _ pose: LoomTransform3D, in host: Host) throws {
        Host.poses[id] = pose
        Host.notePose(try host.element(id), true)
    }

    func testAMovedElementIsHitWhereItIsDrawn() throws {
        let host = try stack()
        try pose("inner", LoomTransform3D.identity.translatedBy(x: -25, y: -5, z: 0), in: host)
        XCTAssertEqual(host.hit(18, 39, posing: true), "inner 3,4")
        XCTAssertEqual(host.hit(43, 44, posing: true), "box 43,44")
        XCTAssertEqual(host.hit(43, 44), "inner 3,4")
        try pose("inner", LoomTransform3D.identity.scaledBy(x: 0, y: 1, z: 1), in: host)
        XCTAssertEqual(host.hit(50, 50, posing: true), "box 50,50")
    }

    func testAPluginMovesAnElementAndItsContent() throws {
        let host = try stack(), shift = LoomTransform3D.identity.translatedBy(x: 30, y: 0, z: 0)
        for moves in [{ $0.style.id == "box" }, \.kind.isTransparent] as [(Element) -> Bool] {
            host.plugin = { moves($0) ? shift : nil }
            XCTAssertEqual(host.hit(73, 44, posing: true), "inner 3,4")
            XCTAssertEqual(host.hit(63, 44, posing: true), "box 33,44")
            XCTAssertEqual(host.hit(20, 44, posing: true), "back 20,44")
        }
        host.content = { $0.style.id == "box" ? CGAffineTransform(translationX: 10, y: -5) : nil }
        XCTAssertEqual(host.hit(63, 50, posing: true), "inner 3,5")
        XCTAssertEqual(host.hit(63, 44, posing: true), "box 33,44")
    }

    func testOnlyAttachedPagesAndTheChosenAlternativeAreHit() throws {
        let pages = try Host("""
        state page = 0
        Pager(selection: $page) { for i in range(4) key i { Rect().id("page-\\(i)") } }.frame(width: 100, height: 40)
        """)
        let fits = try Host("ViewThatFits { Rect().frame(width: 900, height: 40).id(\"wide\"); Rect().frame(width: 50, height: 40).id(\"narrow\") }")
        let pager = try XCTUnwrap(pages.element("page-2").layoutParent), wide = try fits.element("wide"), narrow = try fits.element("narrow")
        wide.frame = narrow.frame
        let p = CGPoint(x: narrow.frame.midX, y: narrow.frame.midY)
        for posing in [false, true] {
            pager.scrollOffset.x = 0
            XCTAssertEqual(pages.hit(10, 5, posing: posing), "page-0 10,5")
            pager.scrollOffset.x = 200
            XCTAssertNil(pages.hit(10, 5, posing: posing))
            XCTAssertNotNil(fits.hit(p.x, p.y, posing: posing) { $0 === narrow })
            XCTAssertNil(fits.hit(p.x, p.y, posing: posing) { $0 === wide })
        }
    }

    func testAnElementThatLeftItsParentIsStillHit() throws {
        let host = try stack()
        try pose("inner", LoomTransform3D.identity.translatedBy(x: 0, y: 100, z: 0), in: host)
        XCTAssertEqual(host.hit(43, 144, posing: true), "inner 3,4")
        XCTAssertEqual(host.all(43, 144, posing: true), ["inner", "root"])
        XCTAssertEqual(host.hit(43, 144), "root 43,144")
        try pose("box", LoomTransform3D.identity.translatedBy(x: 50, y: 0, z: 0), in: host)
        XCTAssertEqual(host.hit(93, 144, posing: true), "inner 3,4")
        XCTAssertEqual(host.hit(43, 144, posing: true), "root 43,144")
    }

    func testPosesAreReadOnlyWhereTheTreeSaysSo() throws {
        let host = try stack()
        Host.poses["inner"] = LoomTransform3D.identity.translatedBy(x: -25, y: -5, z: 0)
        XCTAssertEqual(host.hit(43, 44, posing: true), "inner 3,4")
        Host.notePose(try host.element("inner"), true)
        XCTAssertEqual(host.hit(43, 44, posing: true), "box 43,44")
        try host.element("cell").hitFlags &= ~Host.hitMovedChild
        XCTAssertEqual(host.hit(43, 44, posing: true), "box 43,44")
        try host.element("box").hitFlags &= ~Host.hitMovedChild
        XCTAssertEqual(host.hit(43, 44, posing: true), "inner 3,4")
    }
}
