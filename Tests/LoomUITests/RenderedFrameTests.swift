import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RenderedFrameTests: XCTestCase {
    func testLazyRowIsFramedByWhatItDraws() throws {
        _ = NSApplication.shared
        let view = try loomView("""
        List(spacing: 0) {
            for i in range(40) key i {
                Rect().frame(width: 200, height: 30)
                Rect().frame(width: 200, height: 20)
            }
        }.frame(width: 200, height: 300)
        """, width: 200, height: 300, encoded: true)
        let window = makeWindow(view); defer { window.close() }
        view.updateNow(); view.rustPage?.flushPendingSync()
        XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true))
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let row = try XCTUnwrap(list.children.first { $0.key == .int(1) })
        XCTAssertTrue(row.kind.isTransparent)
        XCTAssertEqual(view.renderedFrame(row), CGRect(x: 0, y: 50, width: 200, height: 50))
    }
}
