import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class TextInteractionRulesTests: XCTestCase {
    private func snapshot(_ texts: [String]) -> LoomRenderedTextSnapshot {
        let generation = UUID()
        let segments = texts.enumerated().map { index, text in
            LoomRenderedTextSegment(id: LoomRenderedTextID(generation: generation, index: index), text: text, sourceRange: NSRange(location: 0, length: text.utf16.count))
        }
        return LoomRenderedTextSnapshot(generation: generation, segments: segments, omissions: [])
    }

    func testFindIgnoresCaseAndDoesNotOverlap() {
        let found = snapshot(["Aa aA", "none", "🙂 ПРИВЕТ привет"])
        XCTAssertEqual(found.matches("aa").map(\.range), [NSRange(location: 0, length: 2), NSRange(location: 3, length: 2)])
        XCTAssertEqual(found.matches("привет").map(\.range), [NSRange(location: 3, length: 6), NSRange(location: 10, length: 6)])
        XCTAssertEqual(found.matches("привет").map(\.segmentID.index), [2, 2])
        XCTAssertEqual(found.matches("").count, 0)
        XCTAssertTrue(found.isComplete)
    }

    func testFindRectsJoinNeighboursOnOneLineOnly() {
        var group = LoomFindGlyphGroup()
        for (index, place) in [(0, 0), (10, 0), (30, 0), (0, 1), (10, 1)].enumerated() {
            group.append(LoomFindGlyph(range: NSRange(location: index, length: 1), rect: CGRect(x: place.0, y: place.1 * 20, width: 10, height: 15), line: place.1))
        }
        XCTAssertEqual(group.rects(in: NSRange(location: 0, length: 5)), [CGRect(x: 0, y: 0, width: 20, height: 15), CGRect(x: 30, y: 0, width: 10, height: 15), CGRect(x: 0, y: 20, width: 20, height: 15)])
        XCTAssertEqual(group.rects(in: NSRange(location: 1, length: 1)), [CGRect(x: 10, y: 0, width: 10, height: 15)])
        XCTAssertEqual(group.rects(in: NSRange(location: 1, length: 0)), [])
        var backwards = LoomFindGlyphGroup()
        for index in [2, 1, 0] {
            backwards.append(LoomFindGlyph(range: NSRange(location: index, length: 1), rect: CGRect(x: (2 - index) * 10, y: 0, width: 10, height: 15), line: 0))
        }
        XCTAssertEqual(backwards.rects(in: NSRange(location: 0, length: 2)), [CGRect(x: 10, y: 0, width: 20, height: 15)])
    }

    func testFindSegmentsSplitAtGaps() {
        var group = LoomFindGlyphGroup()
        for location in [0, 1, 5, 6] {
            group.append(LoomFindGlyph(range: NSRange(location: location, length: 1), rect: CGRect(x: location * 10, y: 0, width: 10, height: 15), line: 0))
        }
        var ranges: [NSRange] = []
        group.forEachSegment { range, _ in ranges.append(range) }
        XCTAssertEqual(ranges, [NSRange(location: 0, length: 2), NSRange(location: 5, length: 2)])
    }

    func testShiftClickExtendsTheSelectionBothWays() {
        for (index, extended) in [(2, 2..<8), (11, 5..<11), (6, 5..<8), (-1, 5..<8)] {
            XCTAssertEqual(LoomTextPress.extended(5..<8, to: index), extended)
        }
    }

    func testOnlyTheThirdClickTakesTheParagraph() {
        XCTAssertEqual((1...5).map { LoomTextPress.unit(clicks: $0, selectsWhole: false) }, [.character, .word, .paragraph, .word, .word])
        XCTAssertEqual((1...5).map { LoomTextPress.unit(clicks: $0, selectsWhole: true) }, [.character, .whole, .paragraph, .whole, .whole])
    }

    func testARangeStaysInsideItsText() {
        let range = NSRange(location: 5, length: 3)
        XCTAssertTrue(LoomTextSelectionRules.holds(range, length: 8))
        XCTAssertFalse(LoomTextSelectionRules.holds(range, length: 7))
        XCTAssertFalse(LoomTextSelectionRules.holds(LoomTextSelectionRules.none, length: 7))
    }

    func testASmallMoveIsStillAPress() {
        let down = CGPoint(x: 10.2, y: 20.2)
        XCTAssertTrue(LoomTextSelectionRules.isStillPressed(from: down, to: CGPoint(x: 11.9, y: 20)))
        XCTAssertFalse(LoomTextSelectionRules.isStillPressed(from: down, to: CGPoint(x: 13, y: 20)))
        XCTAssertFalse(LoomTextSelectionRules.isStillPressed(from: down, to: CGPoint(x: 10, y: 23)))
    }

    func testTextIsPlacedInItsContentLikeTheRenderer() {
        let content = CGRect(x: 8, y: 4, width: 100, height: 30)
        XCTAssertEqual(LoomTextSelectionRules.origin(of: CGSize(width: 61, height: 16), in: content, align: .start), CGPoint(x: 8, y: 11))
        XCTAssertEqual(LoomTextSelectionRules.origin(of: CGSize(width: 61, height: 16), in: content, align: .center), CGPoint(x: 28, y: 11))
        XCTAssertEqual(LoomTextSelectionRules.origin(of: CGSize(width: 61, height: 16), in: content, align: .end), CGPoint(x: 47, y: 11))
        XCTAssertEqual(LoomTextSelectionRules.origin(of: CGSize(width: 161, height: 46), in: content, align: .end), CGPoint(x: 8, y: 4))
    }
}
