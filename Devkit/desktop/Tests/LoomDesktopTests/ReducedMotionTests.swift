#if os(macOS)
@testable import LoomDesktop
@testable import LoomRenderer
import AppKit
import LoomCompiler
import LoomCore
import XCTest

final class ReducedMotionTests: XCTestCase {
    func testDocumentsFollowTheWorkspaceSetting() throws {
        let previous = LoomStandardLibrary.reduceMotionSource
        defer { LoomStandardLibrary.reduceMotionSource = previous }
        ReducedMotion.install()
        let setting = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        XCTAssertEqual(LoomStandardLibrary.reduceMotion, setting)

        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        import motion
        state reduce = false from motion.reduced()
        Text(str(reduce))
        """), libraries: .standard)
        runtime.activateSources()
        XCTAssertEqual(runtime.value(of: "reduce"), .bool(setting))

        LoomStandardLibrary.reduceMotionOverride = !setting
        defer { LoomStandardLibrary.reduceMotionOverride = nil }
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        XCTAssertEqual(runtime.value(of: "reduce"), .bool(!setting))
        runtime.stopSources()
    }
}
#endif
