#if DEBUG && os(macOS)
@testable import LoomUI
import XCTest

private struct StripOffset: EventReading {
    let x: CGFloat

    init(_ stage: EventStage) throws { x = try stage.element(.hscroll).scrollOffset.x }

    func difference(from swift: StripOffset) -> String? { abs(x - swift.x) <= 1 ? nil : "the strip is at \(swift.x) in Swift and at \(x) in Rust" }
}

private struct Taps: EventReading {
    let count: Int

    init(_ stage: EventStage) { count = integer(stage.view, "taps") }

    func difference(from swift: Taps) -> String? { count == swift.count ? nil : "\(swift.count) taps in Swift and \(count) in Rust" }
}

private struct GlideCorrection: EventReading {
    let distance: CGFloat

    init(_ stage: EventStage) throws {
        let glide = stage.view.layerScrollMotion.glide
        distance = glide.owned ? abs(try stage.element(.scroll).scrollOffset.y - glide.lastModel) : 0
    }

    func difference(from swift: GlideCorrection) -> String? { nil }
}

final class ScrollReplayTests: XCTestCase {
    @discardableResult
    private func replay(_ name: String, reaching range: ClosedRange<CGFloat>, file: StaticString = #filePath, line: UInt = #line) throws -> [CGFloat] {
        let recording = try EventRecording.load(name)
        if let difference = try EventStage.compare(recording, named: name, by: ShownRows.self) { XCTFail("\(name): \(difference)", file: file, line: line) }
        let places = try EventStage.play(recording, reading: ShownRows.self).map { shown in
            let row = try XCTUnwrap(shown.rows.min { $0.key < $1.key }, "\(name) shows no row", file: file, line: line)
            return CGFloat((0 ... row.key).reduce(0) { $0 + recording.page.height(ofRow: $1) }) - row.value.upperBound
        }
        let moved = places.map { $0 - places[0] }, reached = moved.min()! ... moved.max()!
        XCTAssertTrue(reached.lowerBound <= range.lowerBound && reached.upperBound >= range.upperBound, "\(name) reached only \(reached)", file: file, line: line)
        return moved
    }

    func testAWheelMovesTheSameRows() throws { try replay("scroll-wheel", reaching: 0 ... 2900) }
    func testAWheelMovesTheSameRowsFromTheEnd() throws { try replay("scroll-wheel-from-the-end", reaching: -2900 ... 0) }
    func testAFlickMovesTheSameRows() throws { try replay("scroll-flick", reaching: 0 ... 280) }
    func testAFlickMovesTheSameRowsFromTheEnd() throws { try replay("scroll-flick-from-the-end", reaching: -280 ... 0) }
    func testAFlickCatchesAGlide() throws { try replay("scroll-catch", reaching: 0 ... 1200) }
    func testAFlickCatchesAGlideFromTheEnd() throws { try replay("scroll-catch-from-the-end", reaching: -1200 ... 0) }
    func testAFingerCatchesAGlideInTheFrameOfACorrection() throws {
        try replay("scroll-catch-a-correction", reaching: -200 ... 0)
        let recording = try EventRecording.load("scroll-catch-a-correction"), frame = Int((recording.events.last { $0.phase == .began }!.at / EventStage.frame).rounded())
        XCTAssertGreaterThan(try EventStage.play(recording, reading: GlideCorrection.self)[frame].distance, 10)
    }

    func testAJumpEndsTheMovementOfItsList() throws {
        for name in ["scroll-jump", "scroll-jump-to-a-message", "scroll-jump-from-a-bounce"] {
            let recording = try EventRecording.load(name), jump = try XCTUnwrap(recording.events.first { $0.kind == .jump }), landed = Int((jump.at / EventStage.frame).rounded()) + 1
            var standing = recording
            standing.events.removeAll { $0.at < jump.at }
            let moving = try EventStage.play(recording, reading: ShownRows.self).map(\.rows), resting = try EventStage.play(standing, reading: ShownRows.self).map(\.rows)
            XCTAssertNotEqual(moving[landed - 1], moving[landed - 2], name)
            XCTAssertEqual((landed ... recording.frames).filter { moving[$0] != resting[$0] }, [], name)
            XCTAssertNotEqual(moving[landed], moving[recording.frames], name)
        }
    }

    func testAJumpInAnotherListLeavesAGlideAlone() throws {
        let recording = try EventRecording.load("scroll-jump-in-another-list")
        var without = recording
        without.events.removeAll { $0.kind == .jump }
        XCTAssertEqual(try EventStage.play(recording, reading: ShownRows.self).map(\.rows), try EventStage.play(without, reading: ShownRows.self).map(\.rows))
    }

    func testATouchTurnsBack() throws { XCTAssertLessThan(try replay("scroll-turning-back", reaching: 0 ... 140).drop { $0 < 140 }.min()!, 20) }
    func testAPullOverTheFirstRowSpringsBack() throws { XCTAssertEqual(try replay("scroll-over-the-edge", reaching: -8 ... 300).last!, 0, accuracy: 1) }
    func testAFreshListIsPulledOverItsFirstRow() throws { XCTAssertEqual(try replay("scroll-over-the-edge-when-fresh", reaching: -8 ... 0).last!, 0, accuracy: 1) }
    func testAFreshListIsPulledOverItsLastRow() throws { XCTAssertEqual(try replay("scroll-over-the-end-when-fresh", reaching: 0 ... 8).last!, 0, accuracy: 1) }

    func testASidewaysWheelMovesAStripAsFar() throws {
        let recording = try EventRecording.load("scroll-sideways")
        XCTAssertNil(try EventStage.compare(recording, named: "scroll-sideways", by: StripOffset.self))
        XCTAssertEqual(try EventStage.play(recording, reading: StripOffset.self).map(\.x).max(), 780)
    }

    func testAClickCountsOnlyWhereItWasPressed() throws {
        let recording = try EventRecording.load("press")
        XCTAssertNil(try EventStage.compare(recording, named: "press", by: Taps.self))
        XCTAssertEqual(try EventStage.play(recording, reading: Taps.self).last?.count, 1)
    }

    func testTheRowsAreReadFromThePicture() throws {
        let recording = try EventRecording.load("scroll-wheel"), page = recording.page
        let recorded: [ShownRows] = try swiftDrawing("scroll-wheel")
        for (engine, shown) in [("Swift", recorded), ("Rust", try EventStage.play(recording, reading: ShownRows.self))] {
            var top = CGFloat(0), row = 0
            while top < page.height {
                let place = try XCTUnwrap(shown[0].rows[row], "\(engine) row \(row)"), height = CGFloat(page.height(ofRow: row))
                XCTAssertEqual(place, top ... min(top + height, page.height))
                (top, row) = (top + height, row + 1)
            }
            XCTAssertEqual(shown[0].rows.count, row)
            XCTAssertTrue(shown.allSatisfy { !$0.rows.isEmpty })
            XCTAssertGreaterThan(try XCTUnwrap(shown.compactMap { $0.rows.keys.min() }.max()), 20, "\(engine) did not scroll")
        }
    }

    func testEveryRowHasAColorOfItsOwn() {
        for row in 0 ..< RowColor.limit {
            let color = Int(RowColor.name(row).dropFirst(), radix: 16)!, channels = [color >> 16, color >> 8 & 255, color & 255]
            for off in [-3, 0, 3] {
                let read = channels.map { UInt8($0 + off) }
                XCTAssertEqual(RowColor.row(read), row)
            }
        }
        XCTAssertNil(RowColor.row([255, 255, 255]))
        XCTAssertNil(RowColor.row([0, 0, 0]))
    }

    func testAMissingEventIsNoticed() throws {
        let recording = try EventRecording.load("scroll-wheel")
        var shorter = recording
        shorter.events.remove(at: 20)
        let difference = try XCTUnwrap(EventStage.compare(recording, named: "scroll-wheel", with: shorter, by: ShownRows.self))
        XCTAssertTrue(difference.contains("after wheel by"), difference)
        XCTAssertTrue(difference.contains(" in Swift and "), difference)
    }
}
#endif
