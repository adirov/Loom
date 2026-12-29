@testable import LoomCore
import XCTest

final class SegmentSelectionTests: XCTestCase {
    private let values: [Double] = [-1, -0.5, 0, 1.9, 2, 3, 1e300, .infinity, -.infinity, .nan]

    private func update(_ selection: inout LoomSegmentSelection, to index: Int?, position: Double? = nil, shown: CGFloat? = nil,
                        overlapping: Bool = false, contentChanged: Bool = false) -> LoomSegmentSelection.Change {
        selection.update(to: index, position: position, shown: shown, count: 3, overlapping: overlapping, contentChanged: contentChanged)
    }

    private func steps(_ titles: [String] = ["One", "Two", "Three"]) -> Value { .list(titles.map(Value.string)) }

    func testOverlappingTitlesRespectADocumentSelectionWhilePressed() throws {
        for (overlaps, next, shouldHold) in [(true, 2, false), (true, 0, true), (false, 2, true)] {
            var state = LoomSegmentsState()
            state.layout.overlapping = overlaps
            state.layout.bounds = CGRect(x: 0, y: 0, width: 240, height: 40)
            state.layout.labelSizes = Array(repeating: CGSize(width: 30, height: 16), count: 3)
            _ = state.follow(steps(), overlapping: overlaps, index: 0, count: 3)
            _ = state.apply(index: 0, position: nil, count: 3, resets: false, clears: true)
            let middle = CGPoint(x: state.slots[1].midX, y: 20)
            XCTAssertTrue(state.press(at: middle))
            _ = state.lift(permitted: true)
            _ = state.follow(steps(), overlapping: overlaps, index: next, count: 3)
            _ = state.apply(index: next, position: nil, count: 3, resets: false, clears: true)
            XCTAssertEqual(state.isTracking, shouldHold)
            if !shouldHold {
                XCTAssertFalse(state.lifted)
                XCTAssertEqual(state.selectedIndex, next)
            }
            XCTAssertEqual(state.release(at: middle).pick?.index, shouldHold ? 1 : nil)
        }
    }

    func testExactIndexRejectsValuesOutsideTheTitles() {
        XCTAssertEqual(values.map { LoomSegmentSelection.exactIndex(of: $0, count: 3) }, [nil, 0, 0, 1, 2, nil, nil, nil, nil, nil])
        XCTAssertNil(LoomSegmentSelection.exactIndex(of: 0, count: 0))
    }

    func testNearestIndexClampsValuesToTheTitles() {
        XCTAssertEqual(values.map { LoomSegmentSelection.nearestIndex(of: $0, count: 3) }, [0, 0, 0, 1, 2, 2, 2, 2, 0, nil])
        XCTAssertNil(LoomSegmentSelection.nearestIndex(of: 0, count: 0))
    }

    func testAValueChoosesTheNearestTitleAndOnlySomeControlsMayChooseNone() {
        XCTAssertEqual(values.map { LoomSegmentSelection.index(of: $0, count: 3, overlapping: false) }, [nil, 0, 0, 1, 2, 2, 2, 2, 0, nil])
        XCTAssertEqual(values.map { LoomSegmentSelection.index(of: $0, count: 3, overlapping: true) }, [nil, 0, 0, 1, 2, nil, nil, nil, nil, nil])
        XCTAssertEqual(values.map { LoomSegmentSelection.allowsNone($0, overlapping: false) }, values.map { $0 == -1 })
        XCTAssertTrue(LoomSegmentSelection.allowsNone(1, overlapping: true))
    }

    private func pressed(overlapping: Bool = false, selected: Int = 0, position: Double? = nil) throws -> LoomSegmentsState {
        var state = LoomSegmentsState()
        state.layout.overlapping = overlapping
        state.layout.bounds = CGRect(x: 0, y: 0, width: 306, height: 40)
        state.layout.labelSizes = Array(repeating: CGSize(width: 40, height: 16), count: 3)
        _ = state.follow(steps(), overlapping: overlapping, index: selected, count: 3)
        _ = state.apply(index: selected, position: position, count: 3, resets: false)
        XCTAssertTrue(state.press(at: middle(state)))
        _ = state.lift(permitted: true)
        return state
    }

    private func middle(_ state: LoomSegmentsState) -> CGPoint { CGPoint(x: state.slots[1].midX, y: 20) }

    func testAPressGoesOnUntilItsTitlesChangeOrGoAway() throws {
        let titles = ["One", "Two", "Three"], renamed = ["One", "Two", "New"], fewer = ["One", "Two"]
        for (overlapping, next, index, holds, restarts) in [
            (false, titles, 0, true, false), (false, titles, 2, true, false), (false, renamed, 0, true, false), (false, titles + ["Four"], 0, true, false),
            (false, fewer, 0, false, false), (true, titles, 0, true, false), (true, titles, 2, false, true), (true, renamed, 0, false, true), (true, fewer, 0, false, true),
        ] {
            var state = try pressed(overlapping: overlapping)
            let first = state.follow(steps(next), overlapping: overlapping, index: index, count: next.count)
            XCTAssertEqual(first.restarts, restarts, "\(overlapping) \(next) \(index)")
            XCTAssertEqual(first.change, holds ? .none : .selection(0, animated: true), "\(overlapping) \(next) \(index)")
            XCTAssertEqual([state.isTracking, state.lifted], [holds, holds], "\(overlapping) \(next) \(index)")
            let second = state.follow(steps(next), overlapping: overlapping, index: index, count: next.count)
            XCTAssertFalse(second.restarts, "\(overlapping) \(next) \(index)")
            XCTAssertEqual(second.change, .none, "\(overlapping) \(next) \(index)")
            XCTAssertEqual(state.release(at: middle(state)).pick?.index, holds ? 1 : nil, "\(overlapping) \(next) \(index)")
        }
    }

    func testOverlappingTitlesStartOncePerState() throws {
        var state = LoomSegmentsState()
        XCTAssertEqual([1, 2].map { _ in state.follow(steps(), overlapping: true, index: 0, count: 3).restarts }, [true, false])
        state = LoomSegmentsState()
        XCTAssertTrue(state.follow(steps(), overlapping: true, index: 0, count: 3).restarts)
        XCTAssertTrue(state.follow(steps(), overlapping: false, index: 0, count: 3).restarts)
    }

    func testFewerTitlesGiveThePillBackToThePositionOfTheDocument() throws {
        for (overlapping, change) in [(false, LoomSegmentsState.Change.selection(0.5, animated: false)), (true, .selection(0, animated: true))] {
            var state = try pressed(overlapping: overlapping, position: 0.5)
            let (restarts, end) = state.follow(steps(["One", "Two"]), overlapping: overlapping, index: 0, count: 2)
            XCTAssertEqual(end, .selection(0, animated: true))
            XCTAssertEqual(state.apply(index: 0, position: 0.5, count: 2, resets: restarts), change)
        }
    }

    func testAReleaseIsJudgedByTheValueThatTheDocumentHasThen() throws {
        for (selected, next, changed) in [(0, 1, false), (1, 2, true)] {
            var state = try pressed(selected: selected)
            XCTAssertEqual(state.apply(index: next, position: nil, count: 3, resets: false), .layout(.immediate))
            XCTAssertEqual(state.release(at: middle(state)).pick, LoomSegmentsState.Pick(index: 1, changed: changed))
        }
        for (next, change) in [(2, LoomSegmentsState.Change.selection(2, animated: true)), (nil, .layout(.immediate))] as [(Int?, LoomSegmentsState.Change)] {
            var state = try pressed()
            _ = state.select(1, animated: false, now: 0, reduceMotion: true)
            _ = state.apply(index: next, position: nil, count: 3, resets: false, clears: next == nil)
            XCTAssertEqual(state.release(at: CGPoint(x: 153, y: 90)).change, change)
            XCTAssertEqual(state.position, next == nil ? nil : 1)
        }
        var missing = try pressed()
        _ = missing.apply(index: nil, position: nil, count: 3, resets: false)
        XCTAssertEqual(missing.selectedIndex, 0)
    }

    func testAPositionThatComesDuringAPressStillMovesThePillAfterIt() throws {
        var state = try pressed(position: 0)
        _ = state.apply(index: 1, position: 0.6, count: 3, resets: false)
        XCTAssertEqual(state.release(at: middle(state)).change, .selection(1, animated: true))
        XCTAssertEqual(state.apply(index: 1, position: 0.6, count: 3, resets: false), .selection(0.6, animated: false))
    }

    func testOnlyALaterSelectionIsAnimated() {
        var selection = LoomSegmentSelection()
        XCTAssertEqual(update(&selection, to: 1), .move(to: 1, animated: false))
        XCTAssertEqual(update(&selection, to: 1, shown: 1), .keep)
        XCTAssertEqual(update(&selection, to: 2, shown: 1), .move(to: 2, animated: true))
        XCTAssertEqual(selection.index, 2)
    }

    func testAMissingSelectionClearsOnlyOverlappingSegments() {
        var selection = LoomSegmentSelection()
        selection.index = 1
        XCTAssertEqual(update(&selection, to: nil, shown: 1), .keep)
        XCTAssertEqual(selection.index, 1)
        XCTAssertEqual(update(&selection, to: nil, shown: 1, overlapping: true), .clear)
        XCTAssertNil(selection.index)
        XCTAssertEqual(update(&selection, to: nil, overlapping: true), .keep)
        XCTAssertEqual(update(&selection, to: nil, overlapping: true, contentChanged: true), .clear)
        XCTAssertEqual(update(&selection, to: 2, overlapping: true), .move(to: 2, animated: false))
    }

    func testNewContentPlacesOnlyAnOverlappingSelectionAgain() {
        var selection = LoomSegmentSelection()
        selection.index = 1
        XCTAssertEqual(update(&selection, to: 1, shown: 1, contentChanged: true), .keep)
        XCTAssertEqual(update(&selection, to: 1, shown: 1, overlapping: true, contentChanged: true), .move(to: 1, animated: true))
    }

    func testANewPositionMovesTheSelectionOnce() {
        var selection = LoomSegmentSelection()
        XCTAssertEqual(update(&selection, to: 0, position: 0), .move(to: 0, animated: false))
        XCTAssertEqual(update(&selection, to: 0, position: 0.4, shown: 0), .move(to: 0.4, animated: false))
        XCTAssertEqual(update(&selection, to: 0, position: 0.4, shown: 0), .keep)
        XCTAssertEqual(update(&selection, to: 0, position: 0, shown: 0.4), .move(to: 0, animated: true))
        XCTAssertEqual(update(&selection, to: 0, position: nil, shown: 0), .keep)
        XCTAssertEqual(selection.followedPosition, 0)
    }

    func testAPositionStaysInsideTheTitles() {
        var selection = LoomSegmentSelection()
        selection.index = 0
        XCTAssertEqual(update(&selection, to: 0, position: -3, shown: 0), .keep)
        XCTAssertEqual(selection.followedPosition, -3)
        XCTAssertEqual(update(&selection, to: 0, position: 9, shown: 0), .move(to: 2, animated: false))
        XCTAssertEqual(update(&selection, to: 1, position: -9, shown: 2), .move(to: 0, animated: false))
        XCTAssertEqual(selection.update(to: nil, position: 5, shown: 0, count: 0, overlapping: true, contentChanged: false), .clear)
        XCTAssertEqual(selection.followedPosition, 5)
    }

    func testAPositionGivenWithANewSelectionPlacesItThere() {
        var selection = LoomSegmentSelection()
        XCTAssertEqual(update(&selection, to: 0, position: 0), .move(to: 0, animated: false))
        XCTAssertEqual(update(&selection, to: 1, position: 0.6, shown: 0), .move(to: 0.6, animated: false))
        XCTAssertEqual(update(&selection, to: 2, position: 0.6, shown: 0.6), .move(to: 2, animated: true))
        XCTAssertEqual(update(&selection, to: 1, position: 1, shown: 2), .move(to: 1, animated: true))
    }

    func testOnlyASelectionChangeAnimatesTheFollowedPosition() {
        var selection = LoomSegmentSelection()
        selection.index = 0
        XCTAssertEqual(update(&selection, to: 0, position: 0.5, shown: 0), .move(to: 0.5, animated: false))
        XCTAssertEqual(selection.index, 0)
        XCTAssertEqual(update(&selection, to: 1, position: 0.5, shown: 0.5), .move(to: 1, animated: true))
        XCTAssertEqual(selection.index, 1)
    }
}
