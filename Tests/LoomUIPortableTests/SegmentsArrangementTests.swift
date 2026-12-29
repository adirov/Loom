import LoomCore
@testable import LoomUI
import XCTest

final class SegmentsArrangementTests: XCTestCase {
    private func state(_ widths: [CGFloat], selected: Int? = nil, rightToLeft: Bool = false) -> LoomSegmentsState {
        var state = LoomSegmentsState()
        state.layout.labelSizes = widths.map { CGSize(width: $0, height: 14) }
        state.layout.elementRightToLeft = rightToLeft
        if let selected {
            state.selectedIndex = selected
            _ = state.select(CGFloat(selected), animated: false, now: 0, reduceMotion: true)
        }
        return state
    }

    func testAWideControlFitsTheSelectionWithoutScrolling() {
        var state = state([40, 40], selected: 1)
        state.layout.bounds = CGRect(x: 0, y: 0, width: 300, height: 36)
        XCTAssertEqual(state.fitViewport(), 0)
        XCTAssertEqual(state.scrollOffset, 0)
        XCTAssertEqual(state.layout.pillFrame(at: 1, slots: state.slots), state.slots[1])
    }

    func testANarrowControlRevealsTheSelectionFirst() {
        var state = state([90, 90, 90, 90], selected: 3)
        let bounds = CGRect(x: 0, y: 0, width: 150, height: 36)
        state.layout.bounds = bounds
        XCTAssertGreaterThan(state.fitViewport(), 0)
        XCTAssertGreaterThan(state.scrollOffset, 0)
        XCTAssertEqual(state.layout.pillFrame(at: 3, slots: state.slots).maxX, bounds.width - state.layout.slotInset, accuracy: 0.001)
    }

    func testLabelsSitInTheirSlots() {
        var state = state([40, 60])
        state.layout.bounds = CGRect(x: 0, y: 0, width: 300, height: 36)
        XCTAssertEqual(state.slots.count, 2)
        XCTAssertEqual(state.layout.labelSizes[1], CGSize(width: 60, height: 14))
        for (size, slot) in zip(state.layout.labelSizes, state.slots) {
            let frame = state.layout.labelFrame(size: size, slot: slot, scale: 2)
            XCTAssertEqual(frame.size, size)
            XCTAssertEqual(frame.midX, slot.midX, accuracy: 0.5)
            XCTAssertEqual(frame.midY, 18, accuracy: 0.5)
        }
    }

    func testTextAndIconsSwapSidesRightToLeft() {
        let label = CGSize(width: 100, height: 18), text = CGSize(width: 40, height: 14)
        let left = state([100]).layout, right = state([100], rightToLeft: true).layout
        XCTAssertEqual(left.textFrame(size: text, label: label, scale: 1), CGRect(x: 0, y: 2, width: 40, height: 14))
        XCTAssertEqual(right.textFrame(size: text, label: label, scale: 1), CGRect(x: 60, y: 2, width: 40, height: 14))
        for index in 0..<2 {
            let icon = left.iconFrame(at: index, textWidth: 40, label: label, scale: 1)
            let mirrored = right.iconFrame(at: index, textWidth: 40, label: label, scale: 1)
            XCTAssertGreaterThan(icon.minX, 40)
            XCTAssertEqual(mirrored.minX, 100 - icon.maxX, accuracy: 0.001)
            XCTAssertEqual(mirrored.minY, icon.minY)
        }
        XCTAssertGreaterThan(left.iconFrame(at: 1, textWidth: 40, label: label, scale: 1).minX, left.iconFrame(at: 0, textWidth: 40, label: label, scale: 1).minX)
    }
}
