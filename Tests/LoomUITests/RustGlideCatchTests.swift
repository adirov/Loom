#if DEBUG && os(macOS)
import AppKit
import LoomCore
@_spi(LoomBench) @testable import LoomUI
import XCTest

final class RustGlideCatchTests: XCTestCase {
    private func withList(_ body: (EventStage, LoomView, Element) throws -> Void) throws {
        try EventStage.open(.list((0 ..< 900).map { $0 % 40 < 20 ? 30 + $0 % 7 * 5 : 160 + $0 % 11 * 20 })) { stage in
            let scroll = try stage.element(.scroll)
            stage.view.scroll(scroll, toOffset: scroll.maxScrollOffset * 0.6, animated: false)
            stage.show()
            try stage.checkEngine()
            try body(stage, stage.view, scroll)
        }
    }

    private func step(_ stage: EventStage) {
        stage.clock += EventStage.frame
        stage.view.stepGlideReplay(EventStage.frame)
        stage.show()
    }

    func testCatchingAGlideKeepsTheRowsWhereACorrectionPutThem() throws {
        try withList { stage, view, scroll in
            var corrections = 0
            for _ in 0 ..< 60 where corrections < 5 {
                XCTAssertTrue(view.layerScrollMotion.startPhysicsGlide(scroll, velocity: -3000))
                for _ in 0 ..< 40 {
                    step(stage)
                    let glide = view.layerScrollMotion.glide
                    guard glide.owned else { break }
                    guard abs(scroll.scrollOffset.y - glide.lastModel) > 2 else { continue }
                    XCTAssertNil((scroll.renderObject as? ScrollLayer)?.glideTrack)
                    let before = scroll.scrollOffset.y, row = try XCTUnwrap(view.rustPage?.firstVisibleRow())
                    view.layerScrollMotion.stopGlide(touching: true, reason: "test")
                    stage.show()
                    XCTAssertEqual(scroll.scrollOffset.y, before, accuracy: 0.01)
                    let after = try XCTUnwrap(view.rustPage?.firstVisibleRow())
                    XCTAssertEqual(after.index, row.index)
                    XCTAssertEqual(after.place, row.place, accuracy: 0.01)
                    corrections += 1
                    break
                }
            }
            XCTAssertGreaterThan(corrections, 0)
        }
    }
}
#endif
