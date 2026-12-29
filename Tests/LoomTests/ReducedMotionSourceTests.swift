import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class ReducedMotionSourceTests: XCTestCase {
    func testReducedMotionSourceEmitsUpdatesAndCancels() throws {
        let previousSource = LoomStandardLibrary.reduceMotionSource
        let previousOverride = LoomStandardLibrary.reduceMotionOverride
        defer {
            LoomStandardLibrary.reduceMotionSource = previousSource
            LoomStandardLibrary.reduceMotionOverride = previousOverride
        }
        var reduced = true
        var observers: [() -> Void] = []
        var cancelled = 0
        LoomStandardLibrary.reduceMotionOverride = nil
        LoomStandardLibrary.reduceMotionSource = (current: { reduced }, observe: { changed in
            observers.append(changed)
            return { cancelled += 1 }
        })
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        import motion
        state reduce = false from motion.reduced()
        Text(str(reduce))
        """), libraries: .standard, trust: .untrusted))
        runtime.activateSources()
        XCTAssertEqual(runtime.value(of: "reduce"), .bool(true))
        XCTAssertEqual(observers.count, 1)

        reduced = false
        observers.first?()
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "reduce"), .bool(false))

        LoomStandardLibrary.reduceMotionOverride = true
        observers.first?()
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "reduce"), .bool(true))

        runtime.suspendSources()
        XCTAssertEqual(cancelled, 1)
    }
}
