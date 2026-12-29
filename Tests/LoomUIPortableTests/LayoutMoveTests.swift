import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class LayoutMoveTests: XCTestCase {
    private var session: LoomLayoutSession!

    private func list(_ rows: Int = 4) throws -> Element {
        let source = "ScrollView { List(spacing: 0) { for n in range(\(rows)) key n { VStack(spacing: 0) { Rect().frame(width: 200, height: 12)  Rect().frame(width: 200, height: 8) } } } }"
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
        for index in 0..<list.rowCount { session.runtime.realize(list, row: index) }
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200))
        return list
    }

    private func part(_ list: Element, row: Int, _ child: Int = 0) throws -> Element {
        try XCTUnwrap(try XCTUnwrap(list.lazyRows?[row]).layoutChildren.first).children[child]
    }

    private func origin(_ heights: [CGFloat], anchor: Int, scroll: CGFloat = 0) throws -> LoomRowMotionOrigin {
        func places(_ heights: [CGFloat], _ scroll: CGFloat) -> LoomRowPlaces {
            var top: CGFloat = 0
            return LoomRowPlaces(offsets: heights.map { height in defer { top += height }; return top }, heights: heights, scroll: scroll)
        }
        return try XCTUnwrap(LoomRowMotionOrigin(from: places(heights, scroll), to: places([CGFloat](repeating: 20, count: heights.count), 0), top: 0, anchor: anchor))
    }

    private func move(structural: Bool = false, compensates: Bool = false, slides: Bool = false, isRow: Bool = true, shift: CGFloat = 0, contentMoves: Bool = false,
                      isFree: Bool = true, isMoving: Bool = false) -> LoomLayoutMove {
        LoomLayoutMove.next(structural: structural, compensates: compensates, slides: slides, isRow: isRow, shift: shift, contentMoves: contentMoves, isFree: isFree, isMoving: isMoving)
    }

    func testAViewOutsideOfARowFollowsTheCurveOrTheSlide() {
        XCTAssertEqual(move(structural: true, isRow: false, shift: 5, isMoving: true), .curve)
        XCTAssertEqual(move(structural: true, slides: true, isRow: false), .slide)
        XCTAssertEqual(move(structural: true, slides: true), .slide)
    }

    func testARestingRowMovesImplicitlyAndADisturbedOneWithAResidual() {
        XCTAssertEqual(move(structural: true), .implicit)
        XCTAssertEqual(move(structural: true, shift: 5), .residual)
        XCTAssertEqual(move(structural: true, isFree: false), .residual)
        XCTAssertEqual(move(structural: true, isMoving: true), .residual)
        XCTAssertEqual(move(structural: true, contentMoves: true), .implicit)
    }

    func testWithoutAMotionOnlyAnUnsettledRowIsCompensated() {
        XCTAssertEqual(move(shift: 5, contentMoves: true, isMoving: true), .settled)
        XCTAssertEqual(move(compensates: true), .settled)
        XCTAssertEqual(move(compensates: true, shift: 5), .compensation)
        XCTAssertEqual(move(compensates: true, contentMoves: true), .compensation)
        XCTAssertEqual(move(compensates: true, isMoving: true), .compensation)
    }

    func testRunningAnimationsAreReadOnlyWhenTheyDecide() {
        var reads = 0
        func moving() -> Bool {
            reads += 1
            return false
        }
        func decide(structural: Bool, compensates: Bool, shift: CGFloat, isFree: Bool = true) {
            _ = LoomLayoutMove.next(structural: structural, compensates: compensates, slides: false, isRow: true, shift: shift, contentMoves: false, isFree: isFree, isMoving: moving())
        }
        decide(structural: false, compensates: false, shift: 0)
        decide(structural: true, compensates: false, shift: 3)
        decide(structural: true, compensates: false, shift: 0, isFree: false)
        decide(structural: false, compensates: true, shift: 3)
        XCTAssertEqual(reads, 0)
        decide(structural: true, compensates: false, shift: 0)
        decide(structural: false, compensates: true, shift: 0)
        XCTAssertEqual(reads, 2)
    }

    func testWhichMovesNeedAResidual() {
        XCTAssertEqual([LoomLayoutMove.settled, .curve, .slide, .implicit, .residual, .compensation].map(\.addsResidual), [false, false, false, false, true, true])
        XCTAssertEqual([LoomLayoutMove.settled, .curve, .slide, .implicit, .residual, .compensation].map(\.movesRow), [false, false, false, true, true, false])
    }

    func testAPartBelongsToTheRowOfItsList() throws {
        let list = try list(), row = try XCTUnwrap(list.lazyRows?[2])
        XCTAssertTrue(try part(list, row: 2, 1).enclosingRow === row)
        XCTAssertTrue(row.enclosingRow === row)
        XCTAssertTrue(list.enclosingRow === session.runtime.root)
    }

    func testRowsMoveAsBlocksAroundTheAnchor() throws {
        let list = try list(), origin = try origin([20, 50, 20, 20], anchor: 1, scroll: 10)
        let origins = [ObjectIdentifier(list): origin]
        XCTAssertEqual(LoomRowMotionOrigin.blockShift(of: try part(list, row: 0), in: origins), origin.above)
        XCTAssertEqual(LoomRowMotionOrigin.blockShift(of: try part(list, row: 3, 1), in: origins), origin.below)
        XCTAssertEqual(origin.below, 20)
        XCTAssertNil(LoomRowMotionOrigin.blockShift(of: try part(list, row: 1), in: origins))
        XCTAssertNil(LoomRowMotionOrigin.blockShift(of: try part(list, row: 0), in: [:]))
        XCTAssertNil(LoomRowMotionOrigin.blockShift(of: session.runtime.root, in: origins))
        XCTAssertNil(LoomRowMotionOrigin.blockShift(of: try part(list, row: 0), in: [ObjectIdentifier(list): try self.origin([20, 20, 20], anchor: 1)]))
    }

    func testANewPartEntersFromTheOldPlaceOfItsRow() throws {
        let list = try list(), origins = [ObjectIdentifier(list): try origin([20, 50, 20, 20], anchor: 0)]
        let center = CGPoint(x: 100, y: 46), size = CGSize(width: 200, height: 12)
        let entrance = try XCTUnwrap(LoomRowMotionOrigin.entrance(of: try part(list, row: 2), in: origins, center: center, size: size))
        XCTAssertEqual(entrance.center, CGPoint(x: 100, y: 76))
        XCTAssertEqual(entrance.size, size)
        XCTAssertNil(LoomRowMotionOrigin.entrance(of: try part(list, row: 2), in: [:], center: center, size: size))
        XCTAssertNil(LoomRowMotionOrigin.entrance(of: try part(list, row: 2), in: [ObjectIdentifier(list): try origin([20, 20], anchor: 0)], center: center, size: size))
    }

    func testALatePartJoinsAMotionThatStillRuns() throws {
        let list = try list(), origin = try origin([20, 50, 20, 20], anchor: 0)
        let linger = LoomRowMotionLinger(origin: origin, start: 10, end: 10.2, curve: LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        let lingering = [ObjectIdentifier(list): linger]
        XCTAssertEqual(LoomRowMotionLinger.shift(of: try part(list, row: 3), in: lingering, now: 10.1)?.shift, origin.below)
        XCTAssertNil(LoomRowMotionLinger.shift(of: try part(list, row: 3), in: lingering, now: 10.2))
        XCTAssertNil(LoomRowMotionLinger.shift(of: try part(list, row: 0), in: lingering, now: 10.1))
        var clock = 0
        func now() -> Double {
            clock += 1
            return 10.1
        }
        XCTAssertNil(LoomRowMotionLinger.shift(of: try part(list, row: 3), in: [:], now: now()))
        XCTAssertEqual(clock, 0)
    }

    func testMoveTemplatesReplaceTheOriginAndForgetNonBasicAnimations() {
        class Animation {}
        final class Basic: Animation {
            var origin: Int?
        }
        let linear = LoomCurve(kind: .timing("linear"), duration: 0.2, delay: 0)
        let spring = LoomCurve.spring(response: 0.3, bounce: 0)
        var keys: [String] = []
        func make(_ key: String, from: Int?, curve: LoomCurve) -> Animation {
            keys.append(key)
            if curve.delay > 0 { return Animation() }
            let basic = Basic()
            basic.origin = from
            return basic
        }
        func reuse(_ basic: Basic, from: Int?) -> Animation {
            basic.origin = from
            return basic
        }
        var position = LoomMoveTemplate("position", make: make, reuse: reuse)
        var bounds = LoomMoveTemplate("bounds", make: make, reuse: reuse)
        let first = position.animation(from: 1, curve: linear)
        let size = bounds.animation(from: 2, curve: linear)
        XCTAssertTrue(position.animation(from: 3, curve: linear) === first)
        XCTAssertEqual((first as? Basic)?.origin, 3)
        XCTAssertEqual((size as? Basic)?.origin, 2)
        XCTAssertTrue(position.animation(from: nil, curve: linear) === first)
        XCTAssertNil((first as? Basic)?.origin)
        XCTAssertFalse(position.animation(from: 4, curve: spring) === first)
        var delayed = spring
        delayed.delay = 0.1
        let group = position.animation(from: 5, curve: delayed)
        XCTAssertFalse(position.animation(from: 6, curve: delayed) === group)
        XCTAssertTrue(bounds.animation(from: 7, curve: linear) === size)
        XCTAssertEqual(keys, ["position", "bounds", "position", "position", "position"])
    }

    func testPaintedCellLimitsTheRadiusToHalfTheShorterSide() {
        for (width, height) in [(12, 30), (30, 12), (12, 12), (0, 12), (12, 0)] {
            let bounds = CGRect(x: 4, y: -7, width: width, height: height)
            let cell = LoomPaintedCell(position: CGPoint(x: -1, y: 22), bounds: bounds)
            let limit = min(bounds.width, bounds.height) / 2
            XCTAssertEqual(cell.cornerRadius(20), limit)
            XCTAssertEqual(cell.cornerRadius(limit), limit)
            XCTAssertEqual(cell.cornerRadius(3), min(3, limit))
        }
    }
}
