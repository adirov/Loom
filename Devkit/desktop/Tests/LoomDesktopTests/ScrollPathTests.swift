@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class ScrollPathTests: XCTestCase {
    private static let size = CGSize(width: 200, height: 300)

    private func screen(_ views: String, rightToLeft: Bool = false) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
        state y = 0
        state turned = false
        on turn() { withAnimation(1) { turned = !turned } }
        ZStack(alignment: .topLeading) {
            ScrollView(offset: $y) { Rect().frame(height: 2000).fillWidth().onTap { emit("page") } }.fillWidth().fillHeight().id("scroll")
            \(views)
        }.fillWidth().fillHeight()
        """), title: "", size: Self.size, state: [:], rightToLeft: rightToLeft)
        screen.clock.uptime = { 0 }
        screen.frame(Self.size, scale: 1, time: 0)
        return screen
    }

    private func scroll(_ screen: Screen, to offset: CGFloat) throws {
        screen.wakeForReading()
        try XCTUnwrap(screen.element(withId: "scroll")).settleScroll(at: offset)
        screen.frame(Self.size, scale: 1, time: screen.clock.now + 0.001)
    }

    private func place(_ id: String, in screen: Screen) throws -> CGRect {
        var reply = screen.hostedPage?.observe([.string("drawnFrame"), .string(id)])
        return try XCTUnwrap(reply?.rect())
    }

    private func click(_ screen: Screen, _ x: CGFloat, _ y: CGFloat) -> [String] {
        var heard: [String] = []
        screen.hear { name, _ in heard.append(name) }
        screen.click(CGPoint(x: x, y: y))
        return heard
    }

    func testAViewWithAFixedOffsetStandsWhereThePathPutsItAtEveryScroll() throws {
        let page = try screen("""
        Rect().frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]).onTap { emit("view") }.id("view")
        """)
        for (offset, place) in [(0, CGRect(x: 10, y: 100, width: 40, height: 20)), (100, CGRect(x: 30, y: 50, width: 30, height: 15)), (200, CGRect(x: 50, y: 0, width: 20, height: 10)),
                                (900, CGRect(x: 50, y: 0, width: 20, height: 10)), (0, CGRect(x: 10, y: 100, width: 40, height: 20))] as [(CGFloat, CGRect)] {
            try scroll(page, to: offset)
            XCTAssertEqual(try self.place("view", in: page), place, "\(offset)")
            XCTAssertEqual(click(page, place.maxX - 1, place.maxY - 1), ["view"], "\(offset)")
            XCTAssertEqual(click(page, place.maxX + 1, place.maxY + 1), ["page"], "\(offset)")
        }
    }

    func testAViewThatAPathShrinksToNothingTakesNoClick() throws {
        let page = try screen("Rect().frame(width: 40, height: 40).scrollPath(offset: 0, at: [0, 100], scale: [1, 0]).onTap { emit(\"view\") }")
        for (offset, heard) in [(0, "view"), (50, "view"), (100, "page")] as [(CGFloat, String)] {
            try scroll(page, to: offset)
            XCTAssertEqual(click(page, 1, 1), [heard], "\(offset)")
        }
    }

    private func shot(_ screen: Screen) throws -> TestPNG.Picture {
        return try XCTUnwrap(TestPNG.decode(try pictureData(screen, ["--size", "200x300", "--scale", "2"])))
    }

    private func assertDrawn(_ view: String, with path: String, at offset: CGFloat, as placed: String, rightToLeft: Bool = false, within slack: Int = 0, line: UInt = #line) throws {
        let pictures = try [view + path, placed, view].map { views in
            let page = try screen(views, rightToLeft: rightToLeft)
            try scroll(page, to: offset)
            return try shot(page)
        }
        let shown = pictures[0], expected = pictures[1], before = pictures[2]
        XCTAssertEqual(difference(shown, expected, beyond: slack), 0, line: line)
        XCTAssertGreaterThan(difference(shown, before), 100, "the view does not move", line: line)
    }

    private func difference(_ a: TestPNG.Picture, _ b: TestPNG.Picture, beyond slack: Int = 0) -> Int {
        var count = 0
        for y in 0 ..< a.height {
            for x in 0 ..< a.width {
                let a = a.rgb(x, y), b = b.rgb(x, y)
                if [Int(a.r) - Int(b.r), Int(a.g) - Int(b.g), Int(a.b) - Int(b.b)].contains(where: { abs($0) > slack }) { count += 1 }
            }
        }
        return count
    }

    func testThePictureIsTheOneOfAViewPlacedThereByHand() throws {
        let card = """
        HStack(spacing: 4) { Circle().fill("#0060c0").frame(width: 20, height: 20); Text("Name").font(size: 14).color("#ffffff") }
            .padding(6).background("#c00000").cornerRadius(9).clip()
        """
        let path = ".scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [200, 40], scale: [1, 0.5], opacity: [1, 0.5])"
        try assertDrawn("\(card).offset(x: 10, y: 200)", with: path, at: 100, as: "\(card).anchor(.topLeading).scale(0.75).opacity(0.75).offset(x: 30, y: 120)")
        try assertDrawn("\(card).anchor(.topLeading).scale(2).offset(x: 10, y: 200)", with: path.replacingOccurrences(of: "[1, 0.5], op", with: "[2, 1], op"), at: 200,
                        as: "\(card).opacity(0.5).offset(x: 50, y: 40)")
        try assertDrawn("\(card).offset(y: 900)", with: ".scrollPath(offset: 0, at: [0, 200], y: [900, 40])", at: 200, as: "\(card).offset(y: 40)")
    }

    func testATurnedViewIsScaledBeforeItsTurnAndMovedAfterIt() throws {
        let turned = "ZStack(alignment: .topLeading) { Rect().fill(\"#c00000\").frame(width: 60, height: 60)", turn = "}.frame(width: 60, height: 60).rotation3D(50, axis: \"y\", perspective: 200)"
        try assertDrawn("\(turned) \(turn).offset(x: 20, y: 200)", with: ".scrollPath(offset: 0, at: [0, 200], x: [20, 60], y: [200, 40], scale: [1, 0.5])", at: 200,
                        as: "\(turned).anchor(.topLeading).scale(0.5) \(turn).offset(x: 60, y: 40)", within: 12)
    }

    func testAViewThatAPathBringsOutOfTransparencyIsDrawn() throws {
        let view = "Rect().fill(\"#c00000\").frame(width: 40, height: 40)"
        try assertDrawn("\(view).opacity(0)", with: ".scrollPath(offset: 0, at: [0, 100], opacity: [0, 1])", at: 100, as: view)
    }

    func testAViewThatThePathMakesTransparentIsNotDrawn() throws {
        let page = try screen("Rect().fill(\"#c00000\").frame(width: 40, height: 40).scrollPath(offset: 0, at: [0, 100], opacity: [1, 0])"), empty = try screen("")
        XCTAssertGreaterThan(difference(try shot(page), try shot(empty)), 100)
        for screen in [page, empty] { try scroll(screen, to: 100) }
        XCTAssertEqual(difference(try shot(page), try shot(empty)), 0)
    }

    func testAViewPlacedFromTheOffsetIsNotMovedTwice() throws {
        let page = try screen("""
        Rect().frame(width: 40, height: 20).anchor(.topLeading).scale(1 - clamp(y / 200, 0, 1) * 0.5).opacity(1 - clamp(y / 200, 0, 1) * 0.5).offset(x: 10, y: max(8, 108 - y))
            .scrollPath(offset: y, at: [-1000, 0, 100, 200], x: [10, 10, 10, 10], y: [1108, 108, 8, 8], scale: [1, 1, 0.75, 0.5], opacity: [1, 1, 0.75, 0.5]).id("view")
        """)
        for (offset, y, scale) in [(50, 58, 0.875), (100, 8, 0.75), (200, 8, 0.5), (0, 108, 1)] as [(CGFloat, CGFloat, CGFloat)] {
            page.runtime.set("y", .double(Double(offset)))
            try scroll(page, to: offset)
            XCTAssertEqual(try place("view", in: page), CGRect(x: 10, y: y, width: 40 * scale, height: 20 * scale), "\(offset)")
        }
    }

    func testAViewThatThePathBringsOutOfItsParentIsClicked() throws {
        let page = try screen("""
        ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 20).scrollPath(offset: 0, at: [0, 100], x: [0, 60], y: [0, 40]).onTap { emit("view") } }.frame(width: 30, height: 30).offset(x: 10, y: 100)
        """)
        XCTAssertEqual(click(page, 80, 150), ["page"])
        try scroll(page, to: 100)
        XCTAssertEqual(click(page, 80, 150), ["view"])
        XCTAssertEqual(click(page, 20, 110), ["page"])
    }

    func testAPathGoesTheOtherWayInARightToLeftInterface() throws {
        let path = ".scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5])"
        let page = try screen("Rect().frame(width: 40, height: 20).offset(x: 10, y: 100)\(path).onTap { emit(\"view\") }.id(\"view\")", rightToLeft: true)
        XCTAssertEqual(try place("view", in: page), CGRect(x: 150, y: 100, width: 40, height: 20))
        try scroll(page, to: 100)
        XCTAssertEqual(try place("view", in: page), CGRect(x: 140, y: 50, width: 30, height: 15))
        XCTAssertEqual(click(page, 141, 51), ["view"])
        XCTAssertEqual(click(page, 139, 51), ["page"])
        let view = "Rect().fill(\"#c00000\").frame(width: 40, height: 20)"
        try assertDrawn("\(view).offset(x: 10, y: 100)", with: path, at: 200, as: "\(view.replacingOccurrences(of: "40, height: 20", with: "20, height: 10")).offset(x: 50)", rightToLeft: true)
    }

    func testAPathTurnsWithTheDirectionOfThePageAroundIt() throws {
        let page = try screen("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]).id("view")
        }.fillWidth().fillHeight().layoutDirection(turned ? .rightToLeft : .leftToRight)
        """, rightToLeft: true)
        for (turned, left) in [(false, 30), (true, 140), (false, 30)] as [(Bool, CGFloat)] {
            page.runtime.set("turned", .bool(turned))
            try scroll(page, to: 100)
            XCTAssertEqual(try place("view", in: page), CGRect(x: left, y: 50, width: 30, height: 15), "\(turned)")
        }
    }

    func testAViewOfARowFollowsTheScrollThatCarriesTheRow() throws {
        let page = try Screen(document: LoomCompiler.compile("""
        ScrollView { List(spacing: 0) { for row in range(40) key row {
            ZStack(alignment: .topLeading) { Rect().fill("#e0e0e0").fillWidth().fillHeight(); Rect().fill("#c00000").frame(width: 20, height: 20).scrollPath(offset: 0, at: [0, 1000], x: [0, 100]).id("mark-\\(row)") }.fillWidth().frame(height: 50)
        }.rowHeight(50) } }.fillWidth().fillHeight().id("scroll")
        """), title: "", size: Self.size, state: [:])
        page.clock.uptime = { 0 }
        page.frame(Self.size, scale: 1, time: 0)
        for offset in [100, 200, 300] as [CGFloat] {
            try scroll(page, to: offset)
            let picture = try shot(page), row = Int(offset) / 50 + 2, left = offset / 10
            XCTAssertEqual(try place("mark-\(row)", in: page), CGRect(x: left, y: 100, width: 20, height: 20))
            XCTAssertEqual((0 ..< 400).filter { picture.rgb($0, 220).g < 100 }, Array(Int(left) * 2 ..< Int(left) * 2 + 40), "\(offset)")
        }
    }

    func testThePointerIsOverAViewThatThePathBringsUnderIt() throws {
        let page = try screen("Rect().frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 10], y: [100, 0]).onHover { emit(\"hover\", hovering) }")
        var heard: [Bool] = []
        page.hear { _, arguments in heard.append(arguments[0] == .bool(true)) }
        page.move(CGPoint(x: 15, y: 55), held: false)
        XCTAssertEqual(heard, [])
        try scroll(page, to: 100)
        XCTAssertEqual(heard, [true])
        try scroll(page, to: 200)
        XCTAssertEqual(heard, [true, false])
    }

    func testATurnedViewIsClickedWhereItIsDrawn() throws {
        let page = try screen("""
        Rect().frame(width: 100, height: 100).rotation3D(40, axis: "y", perspective: 300).offset(x: 10, y: 150).scrollPath(offset: 0, at: [0, 100], x: [10, 90], y: [150, 20], scale: [1, 0.5]).onTap { emit("view") }.id("view")
        """), twin = try screen("""
        ZStack(alignment: .topLeading) { Rect().frame(width: 50, height: 50).onTap { emit("view") } }.frame(width: 100, height: 100).rotation3D(40, axis: "y", perspective: 300).offset(x: 90, y: 20)
        """)
        try scroll(page, to: 100)
        for x in stride(from: 81, to: 160, by: 3) { for y in stride(from: 10, to: 90, by: 7) { XCTAssertEqual(click(page, CGFloat(x), CGFloat(y)), click(twin, CGFloat(x), CGFloat(y)), "\(x) \(y)") } }
        XCTAssertEqual(click(page, 120, 45), ["view"])
    }

    func testARowIsDraggedInAListThatThePathMoved() throws {
        let page = try screen("""
        VStack(spacing: 0) { for row in ["a", "b", "c"] key row { Rect().frame(width: 100, height: 40).id(row) }.onMove { emit("move", from, to) } }
            .offset(y: 200).scrollPath(offset: 0, at: [0, 200], y: [200, 0])
        """)
        try scroll(page, to: 200)
        page.down(CGPoint(x: 50, y: 10), button: 0, clicks: 1, modifiers: 0)
        page.move(CGPoint(x: 50, y: 100), held: true)
        page.frame(Self.size, scale: 1, time: 1)
        XCTAssertEqual([20, 60, 100].map { page.hit(CGPoint(x: 50, y: $0)) { !$0.style.id.isEmpty }?.element.style.id }, ["b", "c", "a"])
        XCTAssertEqual(page.reorder?.position(at: 2), CGPoint(x: 0, y: 90))
    }

    func testADraggedRowHasTheCornersOfItsCardWhereThePathPutIt() throws {
        let page = try screen("""
        VStack(spacing: 0) {
            VStack(spacing: 0) { for row in ["a", "b", "c"] key row { Image(row).frame(width: 100, height: 40) }.onMove { emit("move", from, to) } }
                .offset(y: 200).scrollPath(offset: 0, at: [0, 200], y: [200, 0])
        }.background(.card).clip().cornerRadius(10).offset(x: 50).scrollPath(offset: 0, at: [0, 200], x: [50, 0])
        """)
        try scroll(page, to: 200)
        page.down(CGPoint(x: 50, y: 10), button: 0, clicks: 1, modifiers: 0)
        page.move(CGPoint(x: 50, y: 50), held: true)
        for time in [1, 2] { page.frame(Self.size, scale: 1, time: Double(time)) }
        XCTAssertEqual(page.hostedPage?.pictureClip("a", inPage: true), CGRect(x: 0, y: 0, width: 100, height: 120))
    }

    func testAPictureIsAskedForInItsNewSizeOnlyWhereThePathShowsIt() throws {
        let page = try screen("""
        Image("comes").frame(width: turned ? 80 : 40, height: 40).offset(y: 500).scrollPath(offset: 0, at: [0, 200], y: [500, 0])
        Image("goes").frame(width: turned ? 80 : 40, height: 40).scrollPath(offset: 0, at: [0, 200], y: [0, -300])
        """)
        try scroll(page, to: 200)
        var asked: [String: CGFloat] = [:]
        page.painter.images.host = { name, size in
            asked[name] = size.width
            return HostPicture(id: 0)
        }
        page.frame(Self.size, scale: 1, time: 1)
        XCTAssertTrue(page.runtime.handle("turn", []))
        for time in [1, 1.5] { page.frame(Self.size, scale: 1, time: time) }
        XCTAssertEqual(asked["comes"], 80)
        XCTAssertNotEqual(asked["goes"], 80)
    }

    func testAViewTiltsTowardsThePointerWhereItIsDrawn() throws {
        let page = try screen("""
        VStack { ZStack { Rect().frame(width: 100, height: 80).pointerTransform(reference: "card", parallaxX: 40, raw: true).id("layer") }.frame(width: 100, height: 80).id("card") }
            .offset(y: 200).scrollPath(offset: 0, at: [0, 200], y: [200, 0])
        """)
        try scroll(page, to: 200)
        func aim(_ y: CGFloat) throws -> Double {
            page.move(CGPoint(x: 90, y: y), held: false)
            for step in 1 ... 5 { page.frame(Self.size, scale: 1, time: page.clock.now + Double(step)) }
            var target = page.hostedPage?.observe([.string("pointerTarget"), .string("layer")])
            return try XCTUnwrap(target?.double())
        }
        XCTAssertNotEqual(try aim(40), 0)
        XCTAssertEqual(try aim(240), 0)
    }

    func testAPartThatLiftsOutOfItsBlockLeavesFromWhereThePathPutIt() throws {
        let page = try screen("""
        if !turned {
            ZStack(alignment: .topLeading) {
                Image("part").frame(width: 40, height: 40).scrollPath(offset: 0, at: [0, 200], x: [0, 30]).transition("|fade/1/linear+blur8+lift")
            }.scrollPath(offset: 0, at: [0, 200], y: [0, 100]).transition("|fade/0.2/linear")
        }
        """)
        try scroll(page, to: 200)
        var places: [CGRect] = []
        for (turned, time) in [(false, 1), (true, 1), (true, 1.5)] as [(Bool, Double)] {
            page.runtime.set("turned", .bool(turned))
            page.frame(Self.size, scale: 1, time: time)
            places += try XCTUnwrap(page.hostedPage?.presentedArt()).map { $0.place.bounds(CGRect(origin: .zero, size: $0.size)) }
        }
        XCTAssertEqual(places, Array(repeating: CGRect(x: 30, y: 100, width: 40, height: 40), count: 3))
    }

    func testGlassIsPressedWhileThePathShowsIt() throws {
        let page = try screen("""
        Rect().frame(width: 60, height: 40).glass().opacity(0).scrollPath(offset: 0, at: [0, 200], opacity: [0, 1]).id("comes")
        Rect().frame(width: 60, height: 40).glass().scrollPath(offset: 0, at: [0, 200], opacity: [1, 0]).id("goes")
        """)
        func pressed() throws -> [Bool] { try ["comes", "goes"].map { page.painter.canPressGlass(try XCTUnwrap(page.element(withId: $0)), in: page.runtime.root) } }
        XCTAssertEqual(try pressed(), [false, true])
        try scroll(page, to: 200)
        XCTAssertEqual(try pressed(), [true, false])
    }
}
