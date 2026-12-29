import LoomCore
import XCTest
@testable import LoomUI

final class ModalStackTests: XCTestCase {
    private final class Window {}

    private final class Sheet: ModalStackMember {
        weak var window: Window?
        var isClosing = false
        var passive = false
        var blocksInput: Bool { !isClosing && !passive }

        init(_ window: Window?) {
            self.window = window
        }
    }

    func testAnOverlaySkipsSubviewLookup() {
        let anchor = modalInsertionAnchor(
            isOverlay: true, subviews: { XCTFail(); return [1] },
            isOverlayRoot: { _ in true }, isExternalOverlayRoot: { _ in true }, floatsAbove: { _ in true }
        )
        XCTAssertNil(anchor)
    }

    func testFirstOverlayOfEitherKindTakesPriorityOverFloatingViews() {
        for local in [2, 3] {
            var checks: [String] = []
            let anchor = modalInsertionAnchor(
                isOverlay: false, subviews: { [1, 2, 3] },
                isOverlayRoot: { checks.append("local \($0)"); return $0 == local },
                isExternalOverlayRoot: { checks.append("external \($0)"); return $0 >= 2 },
                floatsAbove: { _ in XCTFail(); return true }
            )
            XCTAssertEqual(anchor, 2)
            let expected = ["local 1", "external 1", "local 2"]
            XCTAssertEqual(checks, local == 2 ? expected : expected + ["external 2"])
        }
    }

    func testFloatingFallbackReadsSubviewsAgainAndStopsAtTheFirstMatch() {
        var reads = 0
        var checked: [Int] = []
        var floats: (Int) -> Bool = { _ in XCTFail(); return false }
        let anchor = modalInsertionAnchor(
            isOverlay: false, subviews: {
                reads += 1
                if reads == 1 { return [1] }
                floats = { checked.append($0); return $0 > 2 }
                return [2, 3, 4]
            },
            isOverlayRoot: { _ in false }, isExternalOverlayRoot: { _ in false }, floatsAbove: floats
        )
        XCTAssertEqual(anchor, 3)
        XCTAssertEqual(reads, 2)
        XCTAssertEqual(checked, [2, 3])
    }

    func testOrdinarySiblingsLeaveTheNewModalOnTop() {
        let anchor = modalInsertionAnchor(
            isOverlay: false, subviews: { [1, 2] },
            isOverlayRoot: { _ in false }, isExternalOverlayRoot: { _ in false }, floatsAbove: { _ in false }
        )
        XCTAssertNil(anchor)
    }

    func testReleasedAndRemovedSheetsLeaveTheStackInOrder() {
        var stack = ModalStack<Sheet>()
        let first = Sheet(nil), last = Sheet(nil)
        stack.push(first)
        do {
            let temporary = Sheet(nil)
            stack.push(temporary)
            stack.push(last)
            XCTAssertEqual(stack.presented.map(ObjectIdentifier.init), [first, temporary, last].map(ObjectIdentifier.init))
        }
        XCTAssertEqual(stack.presented.map(ObjectIdentifier.init), [first, last].map(ObjectIdentifier.init))
        XCTAssertTrue(stack.last(where: { _ in true }) === last)
        stack.remove(first)
        XCTAssertFalse(stack.contains { $0 === first })
        XCTAssertTrue(stack.contains { $0 === last })
        stack.remove(first)
        stack.remove(last)
        XCTAssertTrue(stack.presented.isEmpty)
    }

    func testKeysGoToTheLastBlockingSheetOfTheSameWindow() {
        let window = Window(), other = Window()
        var stack = ModalStack<Sheet>()
        let lower = Sheet(window), upper = Sheet(window), elsewhere = Sheet(other), detached = Sheet(nil)
        for sheet in [lower, upper, elsewhere, detached] { stack.push(sheet) }
        XCTAssertFalse(stack.receivesInput(lower))
        XCTAssertTrue(stack.receivesInput(upper))
        XCTAssertTrue(stack.receivesInput(elsewhere))
        XCTAssertTrue(stack.receivesInput(detached))
        upper.passive = true
        XCTAssertTrue(stack.receivesInput(lower))
        XCTAssertFalse(stack.receivesInput(upper))
        upper.passive = false
        upper.isClosing = true
        XCTAssertTrue(stack.receivesInput(lower))
        XCTAssertFalse(stack.receivesInput(Sheet(window)))
    }

    func testBothDimsTogetherKeepTheOpacityOfTheLowerSheet() {
        for showing in [false, true] {
            let handover = ModalDimHandover(of: 0.6, against: 0.5, showing: showing)
            XCTAssertEqual(handover.times, [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1])
            XCTAssertEqual(handover.alphas.count, 11)
            for (time, alpha) in zip(handover.times, handover.alphas) {
                let upper = 0.5 * CGFloat(showing ? 1 - time : time)
                XCTAssertEqual(1 - (1 - alpha) * (1 - upper), 0.6, accuracy: 1e-12)
            }
            XCTAssertEqual(showing ? handover.alphas.last ?? 0 : handover.alphas[0], 0.6, accuracy: 1e-12)
        }
    }

    func testALowerDimLighterThanTheUpperOneEndsTransparent() {
        let hiding = ModalDimHandover(of: 0.2, against: 0.8, showing: false)
        XCTAssertEqual(hiding.alphas[0], 0.2, accuracy: 1e-12)
        XCTAssertEqual(hiding.alphas[1], 1 - 0.8 / 0.92, accuracy: 1e-12)
        XCTAssertEqual(hiding.alphas[3...], ArraySlice(repeating: 0, count: 8))
        for (shown, hidden) in zip(ModalDimHandover(of: 0.2, against: 0.8, showing: true).alphas, hiding.alphas.reversed()) {
            XCTAssertEqual(shown, hidden, accuracy: 1e-12)
        }
    }

    func testAModalCoversTheStackUnderItButNotTheOneInsideIt() {
        final class Modal {
            let hasContent: Bool, covers: Bool
            init(content: Bool = true, covers: Bool = true) { (hasContent, self.covers) = (content, covers) }
        }
        func covered(_ presented: [Modal], inside own: Modal? = nil) -> Bool {
            modalsCoverNavigation(presented, inside: own, showsContent: \.hasContent, covers: \.covers)
        }
        let lower = Modal(), upper = Modal(), closing = Modal(content: false), elsewhere = Modal(covers: false)
        XCTAssertFalse(covered([]))
        XCTAssertTrue(covered([lower]))
        XCTAssertFalse(covered([elsewhere]))
        XCTAssertFalse(covered([lower], inside: lower))
        XCTAssertTrue(covered([lower, upper], inside: lower), "a modal above it covers it")
        XCTAssertFalse(covered([lower, upper], inside: upper))
        XCTAssertFalse(covered([lower, closing], inside: lower), "a modal without content does not count as the top one")
        XCTAssertTrue(covered([closing]), "but it still covers the stack under it")
        XCTAssertTrue(covered([lower], inside: elsewhere))
    }
}
