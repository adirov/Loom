import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextMorphCommitTests: XCTestCase {
    func testTimeoutFinishesTheMorphInTheNextFrame() throws {
        let view = try rendered("""
        state t = "Alpha beta"
        Text(t).font(size: 13).frame(width: 220).contentTransition("textMorph").id("t")
        """, width: 300, height: 100, encoded: true)
        view.runtime.set("t", .string("Alpha gamma"))
        view.updateNow()
        let layer = try PageText(view)
        let morph = try XCTUnwrap(layer.morph)
        morph.container.speed = 0
        LoomFrameCommit.beginFrames()
        defer { LoomFrameCommit.endFrames() }
        RunLoop.current.run(until: Date().addingTimeInterval(morph.total + 0.35))
        XCTAssertTrue(layer.morph === morph)
        LoomFrameCommit.frame(bracket: true) {}
        XCTAssertNil(layer.morph)
        XCTAssertNil(morph.container.superlayer)
    }
}
