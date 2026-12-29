import LoomCompiler
@testable import LoomCore
import XCTest

final class TabGroupSessionTests: XCTestCase {
    private typealias Step = LoomTabGroupSession.Step

    private final class Bar: LoomTabGroupSession {
        private let engine = LoomHostLayout(measurer: ZeroMeasurer())
        private var steps: [Step] = []
        var page: LoomRustSession?
        var lens = Lens.flat
        var isStill = false
        var hasLayer = true
        var lenses = 0
        var time = 0.0
        var answers: (String) -> Void = { _ in }

        override var runtime: LoomRustSession? { page }
        override var rightToLeft: Bool { engine.rightToLeft }
        override var reducesMotion: Bool { isStill }
        override var wantsLens: Bool { lens != .flat }
        override var stretchesBar: Bool { hasLayer }
        override var now: TimeInterval { time }

        override func makeLens(_ wanted: Bool) -> Lens {
            lenses += 1
            return lens
        }

        override func perform(_ step: Step) {
            steps.append(step)
            if case let .reports(name, _) = step { answers(name) }
        }

        func layOut() {
            guard let page else { return }
            _ = page.flush()
            engine.placePage(page, in: CGSize(width: 440, height: 100))
        }

        func steps(of change: () -> Void) -> [Step] {
            steps = []
            change()
            return steps
        }

        func show(_ values: [String: Value] = [:]) -> [Step] {
            values.forEach { page?.set($0.key, $0.value) }
            layOut()
            return steps { sync() }
        }
    }

    private static let page = """
    meta tabGroup = "tabs"
    meta tabGroupState = "group"
    state tabs = ["a", "b", "c", "d"]
    state group = ["selected": 0, "reorder": false, "hidden": false]
    state shown = true
    state locked = false
    state waiting = false
    ZStack(alignment: .topLeading) {
        if shown {
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(count(tabs)) key tabs[i] {
                        Rect().frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).id("tabs.item." + tabs[i])
                    }
                }.id("tabs.items").frame(width: 400, height: 48)
            }.id("tabs").frame(width: 400, height: 48).margin(leading: 20, top: 10).disabled(locked).busy(waiting)
        }
    }.fillWidth().fillHeight()
    """

    private func bar(_ source: String = page, selected: Int = 0, reorder: Bool = false, elastic: Bool = false, lens: LoomTabGroupSession.Lens = .flat) throws -> Bar {
        let page = LoomRustSession(document: try LoomCompiler.compile((elastic ? "meta tabGroupElasticSelection = true\n" : "") + source), trust: .app)
        let bar = try XCTUnwrap(Bar(page.document))
        (bar.page, bar.lens) = (page, lens)
        _ = bar.show(["group": group(selected, reorder: reorder)])
        return bar
    }

    private func group(_ selected: Int, reorder: Bool = false, hidden: Bool = false) -> Value {
        .record(LoomRecord(["selected": .int(selected), "reorder": .bool(reorder), "hidden": .bool(hidden)]))
    }

    private func names(_ names: String) -> Value { .list(names.map { .string(String($0)) }) }
    private func slot(_ index: Int) -> CGRect { CGRect(x: 4 + 98 * index, y: 4, width: 98, height: 40) }
    private func item(_ index: Int, _ x: CGFloat = 0, _ y: CGFloat = 0) -> CGPoint { CGPoint(x: 73 + 98 * CGFloat(index) + x, y: 34 + y) }
    private func rests(_ index: Int, _ transition: LoomSegmentsTransition) -> Step { .marks(TabGroupPill(frame: slot(index), isLifted: false, lens: 0, pill: 1, plate: 0), transition) }
    private func rises(_ frame: CGRect, _ transition: LoomSegmentsTransition) -> Step { .marks(TabGroupPill(frame: frame.insetBy(dx: -8, dy: -8), isLifted: true, lens: 0, pill: 1, plate: 1), transition) }
    private func hides(_ frame: CGRect, _ transition: LoomSegmentsTransition = .immediate) -> Step { .marks(TabGroupPill(frame: frame, isLifted: false, lens: 0, pill: 0, plate: 0), transition) }
    private func grows(_ index: Int, _ transition: LoomSegmentsTransition) -> Step { .poses(index, TabGroupPoses.Pose(scale: 1.15), transition, from: nil) }
    private func moves(_ index: Int, _ offset: CGFloat, _ transition: LoomSegmentsTransition, from: CGFloat? = nil) -> Step { .poses(index, TabGroupPoses.Pose(offset: offset), transition, from: from) }
    private func previews(_ index: Int, _ animated: Bool) -> Step { .reports("tabPreview", [.int(index), .bool(animated)]) }

    private let slides = LoomSegmentsTransition.spring(0.4), settles = LoomSegmentsTransition.easeOut(0.22)

    func testTheMarkerRestsThenFollowsTheDocument() throws {
        let bar = try bar()
        XCTAssertEqual(bar.show(), [.attaches, rests(0, .immediate)])
        XCTAssertEqual(bar.show(["group": group(2)]), [.attaches, rests(2, slides)])
        XCTAssertEqual(bar.show(["tabs": names("dabc")]), [.attaches, rests(2, .immediate)])
        XCTAssertEqual(bar.show(["tabs": names("abcde"), "group": group(1)]).last, .marks(TabGroupPill(frame: CGRect(x: 82, y: 4, width: 78.5, height: 40), isLifted: false, lens: 0, pill: 1, plate: 0), .immediate))
        XCTAssertEqual(bar.show(["group": group(3, hidden: true)]), [.attaches])
        bar.isStill = true
        XCTAssertEqual(bar.show(["tabs": names("abcd"), "group": group(0)]).last, rests(0, .immediate))
        XCTAssertEqual(bar.show(["group": group(2)]), [.attaches, rests(2, .immediate)])
    }

    func testAPressPreviewsAndAReleaseSelectsOrRepeats() throws {
        let bar = try bar()
        XCTAssertEqual(bar.steps { XCTAssertTrue(bar.press(at: item(2), timestamp: 1)) }, [.holds(true), grows(2, slides), rises(slot(2), slides), previews(2, true)])
        XCTAssertEqual(bar.steps { XCTAssertTrue(bar.drag(to: item(2, 2), timestamp: 1)) }, [])
        XCTAssertEqual(bar.steps { XCTAssertTrue(bar.release(at: item(2, 2))) },
                       [.holds(false), moves(2, 0, slides), rests(2, slides), .reports("tabSelect", [.int(2), .bool(false)]), previews(-1, true)])
        _ = bar.press(at: item(2), timestamp: 2)
        XCTAssertEqual(bar.steps { XCTAssertTrue(bar.release(at: item(2))) }, [.holds(false), moves(2, 0, slides), rests(2, slides), .reports("tabRepeat", [.int(2)]), previews(-1, true)])
        XCTAssertEqual(bar.steps { XCTAssertFalse(bar.drag(to: item(0), timestamp: 3) || bar.release(at: item(0)) || bar.cancelSelection()) }, [])
    }

    func testADragCarriesTheMarkerWithoutMotion() throws {
        let bar = try bar()
        _ = bar.press(at: item(0), timestamp: 1)
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(0, 49), timestamp: 2) }, [moves(0, 0, .immediate), grows(1, .immediate), rises(slot(0).offsetBy(dx: 49, dy: 0), .immediate), previews(1, false)])
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(0, 49), timestamp: 2) }, [])
        XCTAssertEqual(bar.steps { _ = bar.release(at: item(3)) },
                       [moves(1, 0, .immediate), grows(3, .immediate), rises(slot(3), .immediate), previews(3, false), .holds(false), moves(3, 0, slides), rests(3, slides), .reports("tabSelect", [.int(3), .bool(true)]), previews(-1, true)])
    }

    func testACancelledPressGoesBackWithOrWithoutMotion() throws {
        for (animated, transition) in [(true, slides), (false, .immediate)] {
            let bar = try bar(selected: 1)
            _ = bar.press(at: item(0), timestamp: 1)
            XCTAssertEqual(bar.steps { XCTAssertTrue(bar.cancelSelection(animated: animated)) }, [.holds(false), moves(0, 0, transition), rests(1, transition), previews(-1, animated)])
            _ = bar.press(at: item(0), timestamp: 2)
            bar.isStill = true
            XCTAssertEqual(bar.steps { bar.displayChanged() }, [.holds(false), moves(0, 0, .immediate), rests(1, .immediate), previews(-1, false), rests(1, .immediate)])
        }
    }

    func testAHeldTabIsLiftedCarriedAndLanded() throws {
        let bar = try bar(reorder: true)
        _ = bar.press(at: item(0), timestamp: 1)
        let carried = slot(0).offsetBy(dx: 147, dy: 0)
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(1, 49), timestamp: 2) },
                       [.grabs(true), moves(0, 0, .immediate), hides(slot(0)), previews(-1, false), .lifts(0),
                        moves(0, 147, .immediate), .carries(carried.insetBy(dx: -8, dy: -8)), moves(1, -98, settles), hides(carried)])
        XCTAssertTrue(bar.isReordering && bar.pickup === bar.items[0])
        bar.answers = { name in
            guard name == "tabReorder" else { return }
            bar.page?.set("tabs", self.names("bacd"))
            bar.page?.set("group", self.group(1, reorder: true))
            bar.layOut()
            bar.sync()
        }
        XCTAssertEqual(bar.steps { _ = bar.release(at: item(1, 49)) },
                       [.grabs(false), .lands(carried.insetBy(dx: 2, dy: 0), settles), .holds(false), .reports("tabReorder", [.int(0), .int(1)]), .attaches, rests(1, settles),
                        moves(0, 0, settles, from: 0), moves(1, 0, settles, from: 49), moves(2, 0, settles, from: 0), moves(3, 0, settles, from: 0), rests(1, settles)])
        XCTAssertTrue(bar.pickup === bar.items[1])
        XCTAssertEqual(bar.steps { bar.dropPickup() }, [.drops])
        XCTAssertEqual(bar.steps { bar.dropPickup() }, [])
    }

    func testAPickedTabStaysPickedWhenItsNameMovesToAnotherView() throws {
        let bar = try bar(Self.page.replacingOccurrences(of: "key tabs[i]", with: "key i"), reorder: true)
        _ = bar.press(at: item(0), timestamp: 1)
        _ = bar.drag(to: item(1), timestamp: 2)
        bar.answers = { name in
            guard name == "tabReorder" else { return }
            bar.page?.set("tabs", self.names("bacd"))
            bar.layOut()
            bar.sync()
        }
        let steps = bar.steps { _ = bar.release(at: item(1)) }
        XCTAssertTrue(bar.pickup === bar.items[1])
        XCTAssertEqual(steps.filter { if case .lifts = $0 { return true } else { return false } }, [.lifts(1)])
        XCTAssertEqual(steps.filter { if case .poses = $0 { return true } else { return false } }, [moves(0, 0, settles, from: 0), moves(1, 0, settles, from: 0), moves(2, 0, settles, from: 0), moves(3, 0, settles, from: 0)])
    }

    func testATabThatIsDroppedAsideGoesHome() throws {
        let bar = try bar(selected: 2, reorder: true)
        _ = bar.press(at: item(0), timestamp: 1)
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(1), timestamp: 2) }.last, .marks(TabGroupPill(frame: slot(2), isLifted: false, lens: 0, pill: 0, plate: 0), settles))
        XCTAssertEqual(bar.steps { _ = bar.release(at: item(1, 0, 60)) },
                       [moves(0, 0, settles), moves(1, 0, settles), .grabs(false), .lands(slot(1).insetBy(dx: 2, dy: 0), settles), .holds(false), rests(2, settles)])
        XCTAssertEqual(bar.steps { bar.cancelSelection(animated: false) }, [.drops, rests(2, .immediate)])
    }

    func testReducedMotionReordersWithoutAPickup() throws {
        let bar = try bar(reorder: true)
        bar.isStill = true
        _ = bar.press(at: item(0), timestamp: 1)
        let row = TabGroupPill(frame: slot(1), isLifted: false, lens: 0, pill: 1, plate: 0)
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(1), timestamp: 2) }, [.grabs(true), rests(0, .immediate), previews(-1, false), moves(0, 98, .immediate), moves(1, -98, .immediate), .marks(row, .immediate)])
        XCTAssertEqual(Array(bar.steps { _ = bar.release(at: item(1)) }.prefix(3)), [.grabs(false), .holds(false), .reports("tabReorder", [.int(0), .int(1)])])
    }

    func testAnAnswerThatLocksTheGroupEndsThePickup() throws {
        let bar = try bar(reorder: true)
        _ = bar.press(at: item(3), timestamp: 1)
        bar.answers = { _ in
            bar.page?.set("tabs", self.names("ab"))
            bar.layOut()
            bar.sync()
        }
        let steps = bar.steps { _ = bar.drag(to: item(1), timestamp: 2) }
        XCTAssertNil(bar.gesture)
        XCTAssertNil(bar.pickup)
        XCTAssertEqual(steps.filter { [.grabs(true), .grabs(false), .holds(false), .lifts(3)].contains($0) }, [.grabs(true), .grabs(false), .holds(false)])
    }

    func testAnElasticBarStretchesUntilTheRelease() throws {
        let bar = try bar(elastic: true), size = CGSize(width: 400, height: 48)
        let lift = LoomGlassTouchPlan.stretch(size: size, tracking: true, delta: .zero), pull = LoomGlassTouchPlan.stretch(size: size, tracking: true, delta: CGPoint(x: 2, y: 6))
        XCTAssertEqual(bar.steps { _ = bar.press(at: item(0), timestamp: 1) }.last, .stretches(lift, .liftOn))
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(0, 2, 6), timestamp: 1) }, [.stretches(pull, nil), rises(LoomTabGroupLayout.stretched(slot(0), by: pull), .immediate)])
        XCTAssertEqual(Array(bar.steps { _ = bar.release(at: item(0, 2, 6)) }.prefix(2)), [.stretches(nil, .liftOff), .holds(false)])
        XCTAssertEqual(bar.steps { _ = bar.press(at: item(0), timestamp: 2) }.filter { if case .stretches = $0 { return true } else { return false } }, [.stretches(lift, .liftOn)])
        bar.isStill = true
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(0, 2, 6), timestamp: 2) }.first, .stretches(nil, nil))
        XCTAssertNil(bar.stretched)
        (bar.isStill, bar.hasLayer) = (false, false)
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(0, 2, 6), timestamp: 2) }, [rises(slot(0), .immediate)])
    }

    func testABarUnderItsOwnLensGlowsAndFollowsAfterTheLift() throws {
        let bar = try bar(reorder: true, elastic: true, lens: .glass)
        func pull(_ x: CGFloat) -> LoomGlassStretch { LoomGlassTouchPlan.barStretch(size: CGSize(width: 400, height: 48), start: CGPoint(x: 53, y: 24), point: CGPoint(x: 53 + x, y: 24)) }
        XCTAssertEqual(Array(bar.steps { _ = bar.press(at: item(0), timestamp: 1) }.suffix(2)), [.stretches(pull(0), .barLiftOn), .glows(CGPoint(x: 53, y: 24))])
        XCTAssertEqual(bar.steps { _ = bar.drag(to: item(0, 2.2), timestamp: 1.2) }.first, .glows(CGPoint(x: 55, y: 24)))
        XCTAssertEqual(Array(bar.steps { _ = bar.drag(to: item(0, 2.2), timestamp: 1.5) }.prefix(2)), [.stretches(pull(2), .barLiftOn), .glows(CGPoint(x: 55, y: 24))])
        XCTAssertEqual(Array(bar.steps { _ = bar.drag(to: item(1), timestamp: 2) }.prefix(5)), [.stretches(pull(98), .barLiftOn), .glows(CGPoint(x: 151, y: 24)), .glows(nil), .stretches(nil, .barLiftOff), .grabs(true)])
    }

    func testAnotherLensEndsThePress() throws {
        let bar = try bar(elastic: true)
        _ = bar.press(at: item(1), timestamp: 1)
        bar.lens = .native
        XCTAssertEqual(bar.show(), [.attaches, .stretches(nil, nil), .holds(false), moves(1, 0, .immediate), .marks(TabGroupPill(frame: slot(0), isLifted: false, lens: 1, pill: 0, plate: 0), .immediate), previews(-1, false)])
        XCTAssertFalse(bar.state.hasGlassLens)
        bar.lens = .flat
        _ = bar.show()
        _ = bar.press(at: item(1), timestamp: 2)
        bar.lens = .glass
        XCTAssertEqual(bar.steps { _ = bar.release(at: item(1)) }.last { if case .marks = $0 { return true } else { return false } }, .marks(TabGroupPill(frame: slot(1), isLifted: false, lens: 1, pill: 0, plate: 0), .immediate))
        XCTAssertTrue(bar.state.hasGlassLens)
    }

    func testADetachedGroupStartsAnew() throws {
        let bar = try bar(reorder: true, lens: .native)
        _ = bar.press(at: item(0), timestamp: 1)
        _ = bar.drag(to: item(1), timestamp: 2)
        XCTAssertEqual(bar.steps { bar.detach() }, [moves(0, 0, .immediate), moves(1, 0, .immediate), .grabs(false), .drops, .holds(false)])
        XCTAssertEqual(bar.lenses, 1)
        _ = bar.show()
        XCTAssertEqual(bar.lenses, 2)
    }

    func testThePlateLiesUnderATabThatIsDrawnAside() throws {
        for (lens, inset) in [(LoomTabGroupSession.Lens.flat, CGFloat(-8)), (.native, -10), (.glass, -8)] {
            let bar = try bar(Self.page.replacingOccurrences(of: "top: 4).id(", with: "top: 4).offset(x: 3, y: 2).id("), reorder: true, lens: lens)
            _ = bar.press(at: item(0), timestamp: 1)
            XCTAssertTrue(bar.steps { _ = bar.drag(to: item(1), timestamp: 2) }.contains(.carries(slot(1).offsetBy(dx: 3, dy: 2).insetBy(dx: inset, dy: -8))))
        }
    }

    func testAGroupThatLeavesEndsItsPressOnce() throws {
        let bar = try bar()
        _ = bar.press(at: item(1), timestamp: 1)
        let steps = bar.show(["shown": .bool(false)])
        XCTAssertEqual(steps.first, .holds(false))
        XCTAssertEqual(steps.suffix(2), [previews(-1, false), .leaves])
        XCTAssertNil(bar.gesture)
        XCTAssertTrue(bar.items.isEmpty)
        XCTAssertEqual(bar.show(), [])
        XCTAssertFalse(bar.press(at: item(1), timestamp: 2))
        XCTAssertEqual(bar.show(["shown": .bool(true)]), [.attaches, rests(0, .immediate)])
    }

    func testOnlyAnOpenGroupTakesAPressInsideItsRoundEnds() throws {
        for (name, value) in [("locked", Value.bool(true)), ("waiting", .bool(true)), ("group", group(0, hidden: true))] {
            let bar = try bar()
            _ = bar.press(at: item(1), timestamp: 1)
            XCTAssertTrue(bar.show([name: value]).contains(.holds(false)), name)
            XCTAssertEqual(bar.steps { XCTAssertFalse(bar.press(at: item(1), timestamp: 2)) }, [], name)
        }
        let bar = try bar()
        XCTAssertFalse(bar.hits(CGPoint(x: 21, y: 11)) || bar.hits(CGPoint(x: 419, y: 57)) || bar.hits(CGPoint(x: 220, y: 9)))
        XCTAssertTrue(bar.hits(CGPoint(x: 21, y: 34)) && bar.hits(CGPoint(x: 419, y: 34)) && bar.hits(CGPoint(x: 220, y: 11)))
    }
}
