@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class ReorderTests: ScreenTestCase {
    override var holdsClock: Bool { true }

    private static let list = """
    state rows = ["a", "b", "c", "d"]
    state fixed = ""
    state busy = false
    VStack(spacing: 0) {
        for row in rows key row {
            Rect().frame(width: 200, height: 40).id(row).moveDisabled(row == fixed).onTap { emit("tap", row) }
        }.onMove { emit("move", from, to) }
        Spacer()
    }.busy(busy)
    """

    private static let chips = """
    VStack(spacing: 0) {
        HStack(spacing: 0) {
            for chip in ["a", "b", "c", "d"] key chip {
                Rect().frame(width: 50, height: 40).id(chip).onTap { emit("tap", chip) }
            }.onMove { emit("move", from, to) }
        }
        Spacer()
    }
    """

    private func press(_ screen: Screen, _ x: Double, _ y: Double) { screen.down(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }
    private func drag(_ screen: Screen, _ x: Double, _ y: Double) { screen.move(CGPoint(x: x, y: y), held: true) }
    private func release(_ screen: Screen, _ x: Double, _ y: Double) { screen.up(CGPoint(x: x, y: y), button: 0, clicks: 1, modifiers: 0) }

    private func settle(_ screen: Screen) {
        time += 1
        screen.frame(size, scale: 1, time: time)
    }

    private func drop(_ screen: Screen, _ x: Double, _ y: Double) {
        release(screen, x, y)
        settle(screen)
    }

    private func ids(_ screen: Screen, _ points: [CGPoint]) -> String {
        points.map { screen.hit($0) { !$0.style.id.isEmpty }?.element.style.id ?? "-" }.joined()
    }

    private func column(_ screen: Screen) -> String { ids(screen, [20, 60, 100, 140].map { CGPoint(x: 100, y: $0) }) }
    private func line(_ screen: Screen) -> String { ids(screen, [25, 75, 125, 175].map { CGPoint(x: $0, y: 20) }) }

    private func dragFirstRow(to y: Double) throws -> Screen {
        let screen = try open(Self.list)
        press(screen, 100, 20)
        drag(screen, 100, y)
        return screen
    }

    func testARowFollowsThePointerAndMovesOnceWhenItLands() throws {
        let screen = try open(Self.list)
        press(screen, 100, 10)
        drag(screen, 100, 60)
        settle(screen)
        XCTAssertEqual(column(screen), "bacd")
        XCTAssertEqual(screen.reorder?.position(at: time), CGPoint(x: 0, y: 50))
        drag(screen, 130, 110)
        XCTAssertEqual(column(screen), "bcad")
        XCTAssertEqual(screen.reorder?.position(at: time + 1), CGPoint(x: 0, y: 100))
        release(screen, 130, 110)
        XCTAssertEqual(events, [])
        settle(screen)
        XCTAssertEqual(events, ["move 0 2"])
        XCTAssertNil(screen.reorder)
        settle(screen)
        XCTAssertEqual(events, ["move 0 2"])
        XCTAssertEqual(column(screen), "bcad")
    }

    func testTheNeighbourSlidesIntoTheFreeSlot() throws {
        let screen = try dragFirstRow(to: 60)
        let reorder = try XCTUnwrap(screen.reorder), neighbour = try XCTUnwrap(reorder.loop.children.first)
        XCTAssertFalse(neighbour === reorder.row)
        XCTAssertGreaterThan(reorder.slide(of: neighbour, at: time).y, 20)
        XCTAssertEqual(reorder.slide(of: neighbour, at: time + 1), .zero)
        XCTAssertFalse(reorder.isMoving(at: time + 1))
    }

    func testALiftedRowCatchesUpWithThePointerAsFastAsOnTheMac() throws {
        let screen = try dragFirstRow(to: 70)
        let reorder = try XCTUnwrap(screen.reorder)
        for (at, y) in [(0, 0), (0.05, 33.3), (0.07, 41.4), (0.1, 47.1), (0.2, 50)] { XCTAssertEqual(reorder.position(at: at).y, y, accuracy: 0.1) }
    }

    func testTheCornersOfALiftedRowMoveInStepWithItsPlaceInTheCard() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                for row in ["a", "b", "c", "d"] key row { Image(row).frame(width: 200, height: 40) }.onMove { emit("move", from, to) }
            }.background(.card).clip().cornerRadius(10)
            Spacer()
        }
        """)
        var corners: Double?
        screen.draw { name, canvas, _ in
            if name == "a" { corners = canvas.clips.last(where: { !$0.radii.isZero }).map { Double($0.rect.minY) - canvas.t.ty } }
            return true
        }
        func top(at now: Double) throws -> Double {
            time = now
            screen.frame(size, scale: 1, time: now)
            return try XCTUnwrap(screen.drawsRustPage ? screen.hostedPage?.pictureClip("a").map { Double($0.minY) } : corners)
        }
        press(screen, 100, 20)
        drag(screen, 100, 60)
        XCTAssertEqual(try top(at: 0), 0, accuracy: 0.01)
        XCTAssertEqual(try top(at: 0.09), -40 * RowDrag.cornersCurve.progress(at: 0.09), accuracy: 0.51)
        let shown = try top(at: 0.1)
        XCTAssertLessThan(shown, -20)
        XCTAssertGreaterThan(shown, -40)
        drag(screen, 100, 140)
        XCTAssertEqual(try top(at: 0.1), shown, accuracy: 1.01)
        XCTAssertEqual(try top(at: 0.28), -120, accuracy: 0.51)
        drag(screen, 100, 20)
        XCTAssertEqual(try top(at: 0.28), -120, accuracy: 0.51)
        XCTAssertEqual(try top(at: 0.46), 0, accuracy: 0.51)
    }

    func testTheFreePlaceAndADroppedRowSlideLikeTheOtherRows() throws {
        let screen = try dragFirstRow(to: 70)
        let reorder = try XCTUnwrap(screen.reorder), left = 1 - reorder.slideCurve.progress(at: 0.1)
        for (at, y) in [(0, -40), (0.1, -40 * left), (0.25, 0)] { XCTAssertEqual(reorder.gapSlide(at: at).y, y, accuracy: 0.001) }
        XCTAssertEqual(reorder.drop(at: 1), 0.25)
        for (at, y) in [(1, 50), (1.1, 40 + 10 * left), (1.25, 40)] { XCTAssertEqual(reorder.position(at: at).y, y, accuracy: 0.001) }
    }

    private func color(_ x: Int, _ y: Int, hold: Bool, from start: String, to end: String) throws -> [Int] {
        let screen = try make("""
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                for row in ["a", "b", "c", "d"] key row {
                    HStack(spacing: 0) { Rect().fill("#00ff00").opacity(row == "a" ? 0 : 1).frame(width: 20, height: 40); Spacer() }.frame(width: 200, height: 40)
                }.onMove(hold: \(hold)) { emit("move", from, to) }
            }.background("#ff0000").clip().cornerRadius(20)
            Spacer()
        }.background("#0000ff")
        """)
        let steps = ["--mouse-down", start, "--wait", "1", "--mouse-drag", end, "--wait", "1"]
        let shown = try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--size", "200x200", "--scale", "1"] + steps))).rgb(x, y)
        return [shown.r, shown.g, shown.b]
    }

    func testALiftedRowCoversTheListAndItsFreePlaceShowsWhatIsBelowTheCard() throws {
        XCTAssertEqual(try color(150, 45, hold: false, from: "100,20", to: "100,70"), [0, 0, 255])
        XCTAssertEqual(try color(10, 85, hold: false, from: "100,20", to: "100,70"), [255, 0, 0])
        XCTAssertEqual(try color(1, 1, hold: false, from: "100,60", to: "100,20"), [0, 0, 255])
        XCTAssertEqual(try color(1, 1, hold: true, from: "100,60", to: "100,20"), [0, 255, 0])
    }

    func testAMoveInsideTheRowDoesNotLiftIt() throws {
        let screen = try open(Self.list)
        press(screen, 100, 5)
        drag(screen, 150, 35)
        XCTAssertEqual(screen.reorder?.drag.isActive, false)
        drop(screen, 150, 35)
        XCTAssertEqual(events, [])
        press(screen, 100, 5)
        drag(screen, 102, 5)
        drop(screen, 102, 5)
        XCTAssertEqual(events, ["tap a"])
    }

    func testARowDroppedWhereItStartedNeitherMovesNorTaps() throws {
        let screen = try open(Self.list)
        press(screen, 100, 60)
        drag(screen, 100, 110)
        drag(screen, 100, 61)
        drop(screen, 100, 61)
        XCTAssertEqual(events, [])
        XCTAssertEqual(column(screen), "abcd")
    }

    func testAFixedRowNeitherLiftsNorLetsAnotherAcross() throws {
        let screen = try open(Self.list, ["fixed": .string("c")])
        press(screen, 100, 100)
        drag(screen, 100, 20)
        XCTAssertNil(screen.reorder)
        release(screen, 100, 20)
        press(screen, 100, 20)
        drag(screen, 100, 150)
        drop(screen, 100, 150)
        XCTAssertEqual(events, ["move 0 1"])
        XCTAssertEqual(column(screen), "bacd")
    }

    func testEscapePutsTheRowBack() throws {
        let screen = try open(Self.list)
        XCTAssertFalse(screen.takes("escape", modifiers: 0))
        press(screen, 100, 20)
        drag(screen, 100, 110)
        XCTAssertEqual(column(screen), "bcad")
        XCTAssertTrue(screen.takes("escape", modifiers: 0))
        XCTAssertEqual(column(screen), "abcd")
        drag(screen, 100, 140)
        drop(screen, 100, 20)
        XCTAssertEqual(events, [])
        XCTAssertEqual(column(screen), "abcd")
    }

    func testAPointerThatLostItsButtonPutsTheRowBack() throws {
        let screen = try dragFirstRow(to: 110)
        screen.exit()
        XCTAssertEqual(screen.reorder?.drag.phase, .dragging)
        screen.move(CGPoint(x: 100, y: 110), held: false)
        XCTAssertNil(screen.reorder)
        settle(screen)
        XCTAssertEqual(events, [])
        XCTAssertEqual(column(screen), "abcd")
    }

    func testMovingThePointerWhileTheRowLandsKeepsTheMove() throws {
        let screen = try dragFirstRow(to: 70)
        release(screen, 100, 70)
        screen.move(CGPoint(x: 100, y: 90), held: false)
        XCTAssertFalse(screen.takes("escape", modifiers: 0))
        settle(screen)
        XCTAssertEqual(events, ["move 0 1"])
    }

    func testAPressWhileTheRowLandsFinishesTheMoveFirst() throws {
        let screen = try dragFirstRow(to: 70)
        release(screen, 100, 70)
        press(screen, 100, 140)
        release(screen, 100, 140)
        XCTAssertEqual(events, ["move 0 1", "tap d"])
    }

    func testANewListOrABusyRowEndsTheDrag() throws {
        for (name, value, order) in [("rows", Value.list(["d", "c", "b", "a"].map { .string($0) }), "dcba"), ("busy", .bool(true), "----")] {
            let screen = try dragFirstRow(to: 110)
            screen.change(0) { $0.set(name, value) }
            settle(screen)
            XCTAssertNil(screen.reorder)
            drop(screen, 100, 110)
            XCTAssertEqual(events, [])
            XCTAssertEqual(column(screen), order)
            screen.change(0) { $0.set("busy", .bool(false)) }
            settle(screen)
            press(screen, 100, 20)
            release(screen, 100, 20)
            XCTAssertEqual(events, [name == "busy" ? "tap a" : "tap d"])
            events = []
        }
    }

    func testAChipDragsAlongItsLineOnly() throws {
        let screen = try open(Self.chips)
        press(screen, 25, 20)
        drag(screen, 25, 120)
        XCTAssertEqual(screen.reorder?.drag.isActive, false)
        drag(screen, 130, 30)
        XCTAssertEqual(line(screen), "bcad")
        XCTAssertEqual(screen.reorder?.position(at: time + 1), CGPoint(x: 105, y: 0))
        drop(screen, 130, 30)
        XCTAssertEqual(events, ["move 0 2"])
    }

    func testChipsKeepTheirWidthsWhenAnActionMovesThem() throws {
        let screen = try open("""
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                for chip in [["id": "a", "width": 30], ["id": "b", "width": 60], ["id": "c", "width": 90]] key chip.id {
                    Rect().frame(width: chip.width, height: 40).id(chip.id)
                }.onMove { emit("move", from, to) }
            }
            Spacer()
        }.frame(width: 200)
        """)
        let points = [10, 55, 65, 85, 95, 175].map { CGPoint(x: $0, y: 20) }
        XCTAssertEqual(ids(screen, points), "abbbcc")
        let chip = try XCTUnwrap(screen.hit(points[0]) { $0.style.id == "a" }?.element)
        screen.moveRow(of: chip, by: 1)
        settle(screen)
        XCTAssertEqual(events, ["move 0 1"])
        XCTAssertEqual(ids(screen, points), "bbaacc")
        XCTAssertNil(screen.move(chip, to: 2))
        settle(screen)
        XCTAssertEqual(ids(screen, points), "bbccca")
    }

    func testAChipDragsToTheLeftInARightToLeftLine() throws {
        let screen = try open(Self.chips, rightToLeft: true)
        XCTAssertEqual(line(screen), "dcba")
        press(screen, 175, 20)
        drag(screen, 75, 20)
        XCTAssertEqual(line(screen), "dacb")
        drop(screen, 75, 20)
        XCTAssertEqual(events, ["move 0 2"])
    }

    func testAHeldChipLiftsAfterTheDelayUnderViewsThatStopNoClick() throws {
        let covered = try open("ZStack(alignment: .topLeading) { \(Self.chips) Rect().fillWidth().fillHeight() }")
        press(covered, 25, 20)
        XCTAssertNil(covered.reorder)
        let screen = try open("ZStack(alignment: .topLeading) { \(Self.chips.replacingOccurrences(of: ".onMove {", with: ".onMove(hold: true) {")) ZStack { }.fillWidth().fillHeight() ZStack { Rect().fillWidth().fillHeight() }.fillWidth().fillHeight().hitThrough() }")
        press(screen, 25, 20)
        drag(screen, 125, 20)
        settle(screen)
        XCTAssertNil(screen.reorder)
        release(screen, 125, 20)
        press(screen, 25, 20)
        settle(screen)
        XCTAssertEqual(screen.reorder?.drag.phase, .dragging)
        drag(screen, 75, 20)
        drop(screen, 75, 20)
        press(screen, 25, 20)
        settle(screen)
        drop(screen, 25, 20)
        XCTAssertEqual(events, ["move 0 1"])
    }

    func testAHeldRowEasesToThePointerOnceItLeavesItsPlace() throws {
        let screen = try open(Self.list.replacingOccurrences(of: ".onMove {", with: ".onMove(hold: true) {"))
        press(screen, 100, 20)
        settle(screen)
        drag(screen, 130, 20)
        XCTAssertEqual(screen.reorder?.position(at: time), .zero)
        drag(screen, 130, 50)
        XCTAssertEqual(screen.reorder?.position(at: time), .zero)
        XCTAssertEqual(screen.reorder?.position(at: time + 1), CGPoint(x: 0, y: 30))
    }

    func testALiftedChipKeepsItsColumnWhenItsPlaceMovesToAnotherLine() throws {
        let screen = try open("""
        state chips = [["id": "a", "width": 50], ["id": "b", "width": 100], ["id": "c", "width": 100], ["id": "d", "width": 50]]
        Wrap(spacing: 0) {
            for chip in chips key chip.id { Rect().frame(width: chip.width, height: 40).id(chip.id) }.onMove { emit("move", from, to) }
        }.frame(width: 200)
        """)
        press(screen, 100, 20)
        drag(screen, 100, 60)
        XCTAssertEqual(ids(screen, [CGPoint(x: 25, y: 20), CGPoint(x: 100, y: 20)]), "ac")
        XCTAssertEqual(screen.reorder?.slot.origin.x, 0)
        XCTAssertEqual(screen.reorder?.position(at: time + 1).x, 50)
    }

    func testCellsOfAGridMoveInBothDirections() throws {
        let screen = try open("""
        Grid(columns: 2, spacing: 0) {
            for cell in ["a", "b", "c", "d"] key cell { Rect().frame(width: 100, height: 100).id(cell) }.onMove { emit("move", from, to) }
        }
        """)
        press(screen, 50, 50)
        drag(screen, 52, 52)
        XCTAssertEqual(screen.reorder?.drag.isActive, false)
        drag(screen, 150, 160)
        XCTAssertEqual(screen.reorder?.position(at: time + 1), CGPoint(x: 100, y: 110))
        drop(screen, 150, 160)
        XCTAssertEqual(events, ["move 0 3"])
        XCTAssertEqual(ids(screen, [CGPoint(x: 50, y: 50), CGPoint(x: 150, y: 50), CGPoint(x: 50, y: 150), CGPoint(x: 150, y: 150)]), "bcda")
    }

    private func openLongList(_ list: String, count: Int) throws -> Screen {
        try open("""
        VStack(spacing: 0) {
            ScrollView { \(list)(spacing: 0) { for row in range(\(count)) key row { Rect().frame(width: 200, height: 40).id("\\(row)") }.onMove { emit("move", from, to) } } }.frame(width: 200, height: 160)
            Rect().frame(width: 200, height: 40)
        }
        """)
    }

    func testAListScrollsWhileThePointerIsPastItsEdge() throws {
        for list in ["VStack", "List"] {
            let screen = try openLongList(list, count: 100)
            let scroll = try XCTUnwrap(screen.hit(CGPoint(x: 100, y: 20)) { $0.kind == .scroll }?.element)
            press(screen, 100, 20)
            drag(screen, 100, 150)
            XCTAssertEqual(scroll.scrollOffset.y, 0, list)
            for step in 1...60 {
                drag(screen, 100, 200)
                time += 0.01
                screen.frame(size, scale: 1, time: time)
                XCTAssertEqual(scroll.scrollOffset.y, CGFloat(step) * 40, list)
            }
            XCTAssertEqual(screen.reorder?.drag.hole, 65, list)
            XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 20), CGPoint(x: 100, y: 140)]), "6164", list)
            drag(screen, 100, 140)
            drop(screen, 100, 140)
            XCTAssertEqual(events, ["move 0 63"], list)
            XCTAssertEqual(scroll.scrollOffset.y, 2400, list)
            XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 20), CGPoint(x: 100, y: 140)]), "610", list)
        }
    }

    func testARecycledRowDoesNotFlyAcrossTheList() throws {
        let screen = try openLongList("List", count: 400)
        press(screen, 100, 20)
        var names: [ObjectIdentifier: Set<String>] = [:]
        for _ in 1...60 {
            drag(screen, 100, 200)
            time += 0.01
            screen.frame(size, scale: 1, time: time)
            let reorder = try XCTUnwrap(screen.reorder)
            for row in reorder.loop.children {
                XCTAssertLessThanOrEqual(abs(reorder.slide(of: row, at: time).y), 80)
                if let rect = row.layoutChildren.first { names[ObjectIdentifier(row), default: []].insert(rect.style.id) }
            }
        }
        XCTAssertTrue(names.values.contains { $0.count > 1 })
    }

    func testADragInsideAHeldChipKeepsTheDragWhenTheHoldIsDue() throws {
        let screen = try open("""
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) { for chip in ["a", "b"] key chip { Rect().frame(width: 50, height: 40).id(chip).onDrag { emit("drag", ended) } }.onMove(hold: true) { emit("move", from, to) } }
            Spacer()
        }
        """)
        press(screen, 25, 20)
        drag(screen, 35, 20)
        XCTAssertNil(screen.reorder)
        settle(screen)
        XCTAssertNil(screen.reorder)
        release(screen, 35, 20)
        XCTAssertEqual(events, ["drag false", "drag true"])
    }

    func testEscapeInAScrolledLazyListKeepsItsPlace() throws {
        let (screen, _, _) = try startScrolledReorder(from: 20, to: 140, fixed: true)
        settle(screen)
        XCTAssertEqual(ids(screen, [20, 60, 100, 140, 180].map { CGPoint(x: 100, y: $0) }), "2122232024")
        XCTAssertTrue(screen.takes("escape", modifiers: 0))
        settle(screen)
        XCTAssertEqual(ids(screen, [20, 60, 100, 140, 180].map { CGPoint(x: 100, y: $0) }), "2021222324")
        XCTAssertEqual(events, [])
    }

    private func startScrolledReorder(from start: Double = 60, to end: Double = 150, fixed: Bool = false) throws -> (Screen, Reorder, Element) {
        let screen = try open("""
        \(fixed ? "" : "state rows = range(100)")
        ScrollView { List(spacing: 0) { for row in \(fixed ? "range(100)" : "rows") key row { Rect().frame(width: 200, height: 40).id("\\(row)") }.onMove { emit("move", from, to) } } }
        """)
        screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -800, precise: true)
        settle(screen)
        XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 20)]), "20")
        press(screen, 100, start)
        drag(screen, 100, end)
        let reorder = try XCTUnwrap(screen.reorder)
        XCTAssertEqual(reorder.drag.hole, 23)
        XCTAssertNotNil(reorder.loop.displayOrder)
        return (screen, reorder, try XCTUnwrap(reorder.scroll))
    }

    func testRemovingTheDraggedRowBeforeTheNextInputKeepsTheScrollAnchor() throws {
        for escape in [false, true] {
            let (screen, reorder, scroll) = try startScrolledReorder()
            let rows = (1..<100).filter { $0 != 21 }
            screen.change(0) { $0.set("rows", .list(rows.map { .int($0) })) }
            if escape {
                XCTAssertTrue(screen.takes("escape", modifiers: 0))
            } else {
                drag(screen, 100, 175)
            }
            XCTAssertNil(screen.reorder)
            drop(screen, 100, 175)
            XCTAssertNil(reorder.loop.displayOrder)
            XCTAssertEqual(scroll.scrollOffset.y, 760, accuracy: 0.5)
            XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 20)]), "20")
            XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 60)]), "22")
            XCTAssertEqual(events, [])
        }
    }

    func testChangingTheListOrderWhileTheRowLandsDiscardsTheMove() throws {
        let (screen, reorder, scroll) = try startScrolledReorder()
        release(screen, 100, 150)
        XCTAssertTrue(reorder.drag.isLanding)
        XCTAssertEqual(events, [])
        let rows = Array(1..<100) + [0]
        screen.change(0) { $0.set("rows", .list(rows.map { .int($0) })) }
        settle(screen)
        XCTAssertNil(screen.reorder)
        XCTAssertNil(reorder.loop.displayOrder)
        XCTAssertEqual(scroll.scrollOffset.y, 760, accuracy: 0.5)
        XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 20)]), "20")
        XCTAssertEqual(ids(screen, [CGPoint(x: 100, y: 60)]), "21")
        XCTAssertEqual(events, [])
    }

    private func counted(_ ids: [String], count: Int) -> Value {
        .list(ids.map { .record(["id": .string($0), "count": .int(count)]) })
    }

    private func dragCounted(_ list: String) throws -> Screen {
        let screen = try open("""
        state rows = []
        on count(value) { rows[0].count = value }
        VStack(spacing: 0) {
            \(list)(spacing: 0) {
                for row in rows key row.id { Rect().frame(width: 200, height: 40).id(row.id).opacity(1 - row.count * 0.1) }.onMove { emit("move", from, to) }
            }
            Spacer()
        }
        """, ["rows": counted(["a", "b", "c", "d"], count: 0)])
        press(screen, 100, 20)
        drag(screen, 100, 110)
        return screen
    }

    func testChangingARowsValueKeepsTheDrag() throws {
        for list in ["VStack", "List"] {
            for wholeList in [false, true] {
                let screen = try dragCounted(list), name = "\(list), whole list \(wholeList)"
                let update = { (count: Int) in
                    screen.change(0) {
                        if wholeList { $0.set("rows", self.counted(["a", "b", "c", "d"], count: count)) } else { _ = $0.handle("count", [.int(count)]) }
                    }
                }
                XCTAssertEqual(column(screen), "bcad", name)
                update(1)
                settle(screen)
                XCTAssertEqual(screen.reorder?.drag.phase, .dragging, name)
                XCTAssertEqual(column(screen), "bcad", name)
                update(2)
                drag(screen, 100, 150)
                XCTAssertEqual(column(screen), "bcda", name)
                release(screen, 100, 150)
                update(3)
                settle(screen)
                XCTAssertEqual(events, ["move 0 3"], name)
                XCTAssertNil(screen.reorder, name)
                update(4)
                settle(screen)
                XCTAssertEqual(column(screen), "abcd", name)
            }
        }
    }

    func testAValueChangedAfterEscapeShowsTheListOrder() throws {
        let screen = try dragCounted("VStack")
        screen.change(0) { _ = $0.handle("count", [.int(1)]) }
        XCTAssertTrue(screen.takes("escape", modifiers: 0))
        settle(screen)
        XCTAssertEqual(column(screen), "abcd")
        drop(screen, 100, 110)
        XCTAssertEqual(events, [])
    }

    func testChangingTheRowOrderStillEndsTheDrag() throws {
        for list in ["VStack", "List"] {
            for ids in [["a", "b", "d", "c"], ["a", "b", "c"]] {
                let screen = try dragCounted(list)
                screen.change(0) { $0.set("rows", self.counted(ids, count: 0)) }
                settle(screen)
                XCTAssertNil(screen.reorder)
                drop(screen, 100, 110)
                XCTAssertEqual(events, [])
                XCTAssertEqual(column(screen), ids.joined().padding(toLength: 4, withPad: "-", startingAt: 0))
            }
        }
    }

    func testAStripScrollsWhileThePointerIsPastItsEdge() throws {
        let screen = try open("""
        VStack(alignment: .leading, spacing: 0) { ScrollView(.horizontal) { HStack(spacing: 0) { for chip in range(20) key chip { Rect().frame(width: 50, height: 40).id("\\(chip)") }.onMove { emit("move", from, to) } } }.frame(width: 160, height: 40); Spacer() }
        """)
        let scroll = try XCTUnwrap(screen.hit(CGPoint(x: 25, y: 20)) { $0.kind == .hscroll }?.element)
        press(screen, 25, 20)
        drag(screen, 60, 20)
        XCTAssertEqual(scroll.scrollOffset.x, 0)
        drag(screen, 172, 20)
        XCTAssertEqual(scroll.scrollOffset.x, 12)
        drag(screen, -500, 20)
        XCTAssertEqual(scroll.scrollOffset.x, 0)
        XCTAssertEqual(screen.reorder?.position(at: time + 1), .zero)
        drop(screen, -500, 20)
        XCTAssertEqual(events, [])
    }

    func testAControlOrADragInsideTheRowKeepsThePointer() throws {
        let screen = try open("""
        state level = 0.5
        VStack(spacing: 0) {
            for row in ["a", "b", "c", "d"] key row {
                HStack(spacing: 0) {
                    Slider(value: $level).frame(width: 100, height: 40)
                    Rect().frame(width: 100, height: 40).onDrag { emit("drag", ended) }
                }
            }.onMove { emit("move", from, to) }
        }
        """)
        press(screen, 50, 20)
        XCTAssertNil(screen.reorder)
        drag(screen, 50, 100)
        release(screen, 50, 100)
        press(screen, 150, 20)
        drag(screen, 150, 100)
        drop(screen, 150, 100)
        XCTAssertEqual(events, ["drag false", "drag true"])
    }

    func testARowOfAnEmbeddedScreenMovesAndCancels() throws {
        let window = try open("VStack(spacing: 0) { Rect().frame(width: 200, height: 40); Media(\"screen:child\").frame(width: 200, height: 160) }")
        let child = try open(Self.list)
        window.embedded = { $0 == "screen:child" ? child : nil }
        settle(window)
        press(window, 100, 60)
        drag(window, 100, 100)
        XCTAssertTrue(window.takes("escape", modifiers: 0))
        release(window, 100, 100)
        settle(window)
        XCTAssertEqual(events, [])
        press(window, 100, 60)
        drag(window, 100, 100)
        release(window, 100, 100)
        settle(window)
        XCTAssertEqual(events, ["move 0 1"])
    }
}
