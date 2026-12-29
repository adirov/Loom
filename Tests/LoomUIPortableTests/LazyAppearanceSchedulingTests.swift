import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class LazyAppearanceSchedulingTests: XCTestCase {
    private func appearancePage() throws -> LoomLayoutSession {
        let document = try LoomCompiler.compile("""
        state shown = 0
        Text("Row").onAppear { shown = shown + 1 }
        """)
        return LoomLayoutSession(document: document, measurer: ZeroTextMeasurer(), trust: .app, visibleRowsOnly: true)
    }

    func testCoordinatorIsCachedForItsRuntimeIncludingDisabledDocuments() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("Text(\"Static\")"), trust: .app))
        var cached: LoomLazyAppearanceCoordinator?
        XCTAssertNil(LoomLazyAppearanceScheduling.activeCoordinator(for: runtime, cached: &cached))
        let disabled = try XCTUnwrap(cached)
        XCTAssertNil(LoomLazyAppearanceScheduling.activeCoordinator(for: runtime, cached: &cached))
        XCTAssertTrue(cached === disabled)

        let replacement = try appearancePage().runtime
        let active = try XCTUnwrap(LoomLazyAppearanceScheduling.activeCoordinator(for: replacement, cached: &cached))
        XCTAssertFalse(active === disabled)
        XCTAssertTrue(LoomLazyAppearanceScheduling.activeCoordinator(for: replacement, cached: &cached) === active)
    }
}
