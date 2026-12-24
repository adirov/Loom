import Foundation
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class HostViewMembersTests: XCTestCase {
    private final class Counted: LoomHostView {
        var passes: [CGSize] = []
        var wantsMore = false
        override func layout() {
            passes.append(frame.size)
            subviews.first?.frame = bounds.insetBy(dx: 10, dy: 10)
            if wantsMore { wantsMore = false; needsLayout = true }
        }
    }

    func testAViewIsLaidOutWhenItAsksOrChangesItsSize() {
        let outer = Counted(frame: CGRect(x: 0, y: 0, width: 100, height: 60)), inner = Counted(frame: .zero)
        outer.addSubview(inner)
        outer.layoutSubtreeIfNeeded()
        XCTAssertEqual(outer.passes, [CGSize(width: 100, height: 60)])
        XCTAssertEqual(inner.passes, [CGSize(width: 80, height: 40)])
        outer.layoutSubtreeIfNeeded()
        outer.setFrameOrigin(CGPoint(x: 5, y: 5))
        outer.layoutSubtreeIfNeeded()
        XCTAssertEqual(outer.passes.count, 1)
        outer.needsLayout = true
        outer.wantsMore = true
        outer.layoutSubtreeIfNeeded()
        XCTAssertTrue(outer.needsLayout, "a view that asks during its layout gets another one")
        outer.layoutSubtreeIfNeeded()
        XCTAssertFalse(outer.needsLayout)
        XCTAssertEqual(outer.passes.count, 3)
        XCTAssertEqual(inner.passes.count, 1)
        outer.setFrameSize(CGSize(width: 50, height: 50))
        outer.layoutSubtreeIfNeeded()
        XCTAssertEqual(outer.passes.last, CGSize(width: 50, height: 50))
        XCTAssertEqual(inner.passes.last, CGSize(width: 30, height: 30))
    }

    func testAskingForLayoutAsksForAFrame() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), before = LoomHostMotion.onNeedsFrame
        defer { LoomHostMotion.onNeedsFrame = before }
        var frames = 0
        LoomHostMotion.onNeedsFrame = { frames += 1 }
        view.needsLayout = true
        XCTAssertEqual(frames, 1)
    }

    func testAWindowDrawsInSRGB() {
        XCTAssertEqual(LoomViewWindow(size: CGSize(width: 10, height: 10)).colorSpace?.cgColorSpace, LoomRasterSpace.sRGB)
    }

    func testADoubleClickTakesWhatAppKitTakes() {
        let expected: [(String, [Int: NSRange])] = [
            ("don't stop", [0: NSRange(location: 0, length: 5), 3: NSRange(location: 0, length: 5), 5: NSRange(location: 5, length: 1)]),
            ("a  b", [1: NSRange(location: 1, length: 2), 2: NSRange(location: 1, length: 2)]),
            ("world!!", [5: NSRange(location: 5, length: 1), 6: NSRange(location: 6, length: 1)]),
            ("3.14 x", [1: NSRange(location: 0, length: 4)]),
            ("user@mail.com", [4: NSRange(location: 4, length: 1), 9: NSRange(location: 5, length: 8)]),
            ("😀😀", [1: NSRange(location: 0, length: 2), 2: NSRange(location: 2, length: 2)]),
            ("x👨‍👩‍👧y", [4: NSRange(location: 1, length: 8)]),
            ("one\ntwo", [3: NSRange(location: 3, length: 1), 4: NSRange(location: 4, length: 3)]),
        ]
        for (text, ranges) in expected {
            for (index, range) in ranges { XCTAssertEqual(NSAttributedString(string: text).doubleClick(at: index), range, "\(text) \(index)") }
        }
    }
}
