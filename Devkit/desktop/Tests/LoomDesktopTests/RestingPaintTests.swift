@testable import LoomRenderer
@testable import LoomCore
import LoomGeometry
import XCTest

final class RestingPaintTests: XCTestCase {
    private typealias Change = (PaintStage) throws -> Void

    private let source = """
    ZStack(alignment: .topLeading) {
        VStack { Rect().fill(.surface).frame(width: 40, height: 30) }.background(.text).id("first")
        VStack { Rect().fill(.accent).frame(width: 60, height: 40).id("box") }.padding(20).background(.surface).id("holder")
        Text("Resting view").id("text")
    }
    """

    override func setUp() {
        super.setUp()
        prepareDesktopText()
        hold(GlassSetting.requested, .gpui) { GlassSetting.requested = $0 }
        hold(GlassClock.override, { 1 }) { GlassClock.override = $0 }
    }

    private func element(_ id: String, in stage: PaintStage) throws -> Element { try XCTUnwrap(stage.session.runtime.root.descendant(id: id)) }

    private func attempt(_ change: Change, _ stage: PaintStage) {
        do { try change(stage) } catch { XCTFail("\(error)") }
    }

    private func lift(_ e: Element, in stage: PaintStage) {
        GlassClock.override = { 0.9 }
        stage.painter.setExternalGlassPress(e, to: LoomGlassStretch(scaleX: 1.2, scaleY: 1.1, tx: 3, ty: 0).transform, timing: nil)
        GlassClock.override = { 1 }
    }

    private var changes: [(name: String, change: Change)] {
        [
            ("shake", { $0.painter.shakes.begin(try self.element("box", in: $0), at: 0.95) }),
            ("hidden view", { $0.painter.conceal(try self.element("box", in: $0), true) }),
            ("pressed glass", { self.lift(try self.element("box", in: $0), in: $0) }),
            ("moved row", { $0.painter.rowMoves.add(try self.element("box", in: $0), offset: CGPoint(x: 0, y: 24), fades: true, height: nil, duration: 1, curve: "linear", at: 0.8) })
        ]
    }

    private func still(_ stage: PaintStage) throws {
        let e = try element("box", in: stage)
        stage.painter.shakes = Shakes()
        stage.painter.conceal(e, false)
        stage.painter.swells = [:]
        stage.painter.setExternalGlassPress(e, to: .identity, timing: nil)
        stage.painter.rowMoves.removeSettled(at: .infinity)
    }

    private func picture(_ times: [Double], _ change: @escaping (PaintStage, Double) throws -> Void = { _, _ in }) throws -> Data {
        let stage = try PaintStage(source)
        stage.before = { time in
            _ = stage.session.layout(in: stage.size)
            self.attempt({ try change($0, time) }, stage)
        }
        return try times.count == 1 ? stage.shot(times[0]) : stage.shot(times[0], times[1])
    }

    func testViewsWithoutMotionAreDrawnAtRest() throws {
        let stage = try PaintStage(source)
        _ = try stage.shot(0)
        XCTAssertGreaterThanOrEqual(stage.painter.rested, 5)
    }

    func testAChangeAfterAFrameAtRestIsDrawn() throws {
        let rest = try picture([1])
        for (name, change) in changes {
            let later = try picture([0, 1]) { stage, time in if time == 1 { try change(stage) } }
            XCTAssertNotEqual(later, rest, name)
            XCTAssertEqual(later, try picture([1]) { stage, _ in try change(stage) }, name)
        }
    }

    func testAChangeInTheMiddleOfAFrameReachesTheViewsAfterIt() throws {
        let rest = try picture([1])
        for (name, change) in changes {
            let stage = try PaintStage(source)
            stage.before = { _ in
                _ = stage.session.layout(in: stage.size)
                self.attempt(self.still, stage)
            }
            stage.painter.confetti = { e, _ in if e.style.id == "first" { self.attempt(change, stage) } }
            let within = try stage.shot(1)
            XCTAssertNotEqual(within, rest, name)
            XCTAssertEqual(within, try picture([1]) { stage, _ in try change(stage) }, name)
        }
    }

    func testAViewShownInAnotherHostIsNotDrawnInItsDocument() throws {
        let rest = try picture([1]), hidden = try picture([1]) { stage, _ in stage.painter.conceal(try self.element("box", in: stage), true) }
        func present(_ stage: PaintStage, _ shows: Bool) throws {
            let e = try element("box", in: stage)
            stage.painter.presentedElements = { shows ? [e] : [] }
        }
        XCTAssertNotEqual(hidden, rest)
        XCTAssertEqual(try picture([1]) { stage, _ in try present(stage, true) }, hidden)
        XCTAssertEqual(try picture([0, 1]) { stage, time in try present(stage, time == 1) }, hidden)
        XCTAssertEqual(try picture([0, 1]) { stage, time in try present(stage, time == 0) }, rest)
    }

    func testViewsRestAgainAfterTheChange() throws {
        let rest = try picture([3])
        for (name, change) in changes {
            XCTAssertEqual(try picture([1, 3]) { stage, time in try time == 1 ? change(stage) : self.still(stage) }, rest, name)
        }
    }

    func testAsManyViewsRestAfterTheChangeAsBefore() throws {
        for (name, change) in changes {
            let stage = try PaintStage(source)
            var counts: [Double: Int] = [:]
            stage.before = { time in
                if counts[time] == nil { counts[time] = stage.painter.rested }
                _ = stage.session.layout(in: stage.size)
                if time == 1 { self.attempt(change, stage) } else { self.attempt(self.still, stage) }
            }
            _ = try stage.shot(0, 1, 3, 4)
            func drawn(from start: Double, to end: Double) throws -> Int { try XCTUnwrap(counts[end]) - XCTUnwrap(counts[start]) }
            XCTAssertGreaterThanOrEqual(try drawn(from: 0, to: 1), 5, name)
            XCTAssertLessThan(try drawn(from: 1, to: 3), try drawn(from: 0, to: 1), name)
            XCTAssertEqual(try drawn(from: 3, to: 4), try drawn(from: 0, to: 1), name)
        }
    }

    func testTheShortWayDrawsWhatTheFullWayDraws() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            VStack { Rect().fill(.surface).frame(width: 40, height: 30) }.background(.text).id("first")
            VStack { Rect().fill(.accent).frame(width: 60, height: 40).id("box") }.padding(20).background(.surface).id("holder")
            Text("Resting view").id("text")
            VStack { Text("Between").background(.accent) }.padding(3.3).background(.surface).pixelSnap(false).offset(x: 90.4, y: 60.3)
            VStack { VStack { Text("Raised").background(.accent) }.background(.surface).aboveNatives() }.offset(y: 110)
        }
        """
        var stretch = LoomTransform3D.identity
        (stretch.m11, stretch.m22) = (1.3, 0.8)
        let states: [(name: String, change: Change)] = changes + [
            ("view in another host", { stage in
                let e = try self.element("box", in: stage)
                stage.painter.presentedElements = { [e] }
            }),
            ("stretched glass", { $0.painter.setExternalGlassPress(try self.element("box", in: $0), to: stretch, timing: nil) })
        ]
        let layers: [(name: String, change: Change)] = [("raised views", { $0.painter.holdsRaised = true }), ("sunk view", { $0.painter.holdsContent = true })]
        func picture(directly: Bool, _ change: @escaping Change, within: Bool) throws -> (data: Data, rested: Int) {
            let stage = try PaintStage(source)
            stage.painter.restsDirectly = directly
            stage.before = { _ in
                _ = stage.session.layout(in: stage.size)
                self.attempt(self.still, stage)
                stage.painter.cancelExternalGlassPresses()
                if !within { self.attempt(change, stage) }
            }
            if within { stage.painter.confetti = { e, _ in if e.style.id == "first" { self.attempt(change, stage) } } }
            return (try stage.shot(1), stage.painter.rested)
        }
        let rest = try picture(directly: true, { _ in }, within: false), full = try picture(directly: false, { _ in }, within: false)
        XCTAssertEqual(rest.data, full.data)
        XCTAssertGreaterThan(rest.rested, 5)
        XCTAssertEqual(full.rested, 0)
        for (name, change, moments) in states.map({ ($0.name, $0.change, [false, true]) }) + layers.map({ ($0.name, $0.change, [false]) }) {
            var isSeen = false
            for within in moments {
                let short = try picture(directly: true, change, within: within).data
                XCTAssertEqual(short, try picture(directly: false, change, within: within).data, name)
                isSeen = isSeen || short != rest.data
            }
            XCTAssertTrue(isSeen, name)
        }
    }

    func testRowMovesKnowWhenTheyAreEmpty() throws {
        let stage = try PaintStage(source), moves = stage.painter.rowMoves
        _ = stage.session.layout(in: stage.size)
        let text = try element("text", in: stage)
        XCTAssertTrue(moves.isEmpty)
        moves.add(text, offset: CGPoint(x: 0, y: 5), fades: false, height: nil, duration: 1, curve: "linear", at: 0)
        XCTAssertFalse(moves.isEmpty)
        moves.removeSettled(at: 0.5)
        XCTAssertFalse(moves.isEmpty)
        moves.removeSettled(at: 1)
        XCTAssertTrue(moves.isEmpty)
        moves.add(text, offset: CGPoint(x: 0, y: 5), fades: false, height: nil, duration: 1, curve: "linear", at: 1)
        moves.add(text, offset: .zero, fades: false, height: nil, duration: 1, curve: "linear", at: 1)
        XCTAssertTrue(moves.isEmpty)
        moves.add(FlightPicture(0), as: "ghost", in: .zero, duration: 1, at: 1)
        XCTAssertFalse(moves.isEmpty)
        moves.removeGhosts(["ghost"])
        XCTAssertTrue(moves.isEmpty)
        moves.lift([text], duration: 1)
        XCTAssertFalse(moves.isEmpty)
        moves.removeSettled(at: 1)
        XCTAssertTrue(moves.hasLifts)
        XCTAssertFalse(moves.isEmpty)
        moves.removeSettled(at: 2)
        XCTAssertTrue(moves.isEmpty)
    }
}
