#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class ObservedWindowReleaseTests: XCTestCase {
    private func releasesItsWindow(_ fill: (LoomViewWindow) throws -> AnyObject?, file: StaticString = #filePath, line: UInt = #line) rethrows {
        weak var gone: LoomViewWindow?
        try autoreleasepool {
            let window = LoomViewWindow(size: CGSize(width: 200, height: 200))
            gone = window
            let owner = try fill(window)
            withExtendedLifetime(owner) { XCTAssertNotNil(gone, file: file, line: line) }
        }
        XCTAssertNil(gone, "the window stays in memory", file: file, line: line)
    }

    private func view(_ source: String) throws -> LoomView {
        var context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField])
        context.makeNativeControl = { _, _ in nil }
        return LoomView(document: try LoomCompiler.compile(source), context: context, frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
    }

    func testAViewThatReportsItsAreaDoesNotKeepItsWindow() throws {
        try releasesItsWindow { window in
            let view = try view("Rect()"), parent = LoomHostView(frame: window.root.bounds)
            view.onVisibleRectChange = { _ in }
            parent.addSubview(view)
            window.root.addSubview(parent)
            return nil
        }
    }

    func testAViewThatFollowsTheFocusDoesNotKeepItsWindow() throws {
        try releasesItsWindow { window in
            let view = try view("state name = \"\"\nVStack { Text(focusedField); TextField(text: $name).id(\"name\") }")
            window.root.addSubview(view)
            view.updateNow()
            XCTAssertNotNil(view.controlFocus)
            return nil
        }
    }

    func testASearchFieldDoesNotKeepItsWindow() throws {
        try releasesItsWindow { window in
            let field = try PortableHostPartsTests.searchField()
            window.root.addSubview(field.makeLoomPresentation(document: try LoomCompiler.compile("Media(\"search.editor\").fillWidth().fillHeight()")))
            window.root.subviews.forEach { ($0 as? LoomView)?.updateNow() }
            XCTAssertTrue(field.window === window)
            return field
        }
    }

    func testAnObserverHearsOnlyItsObject() {
        let name = Notification.Name("ObservedWindowReleaseTests"), first = NSObject(), second = NSObject()
        var heard = 0, any = 0
        let tokens = [NotificationCenter.default.observe(name, of: first) { heard += 1 }, NotificationCenter.default.observe(name, of: nil) { any += 1 }]
        defer { tokens.forEach(NotificationCenter.default.removeObserver) }
        NotificationCenter.default.post(name: name, object: first)
        NotificationCenter.default.post(name: name, object: second)
        NotificationCenter.default.post(name: name, object: nil)
        XCTAssertEqual(heard, 1)
        XCTAssertEqual(any, 3)
    }

    func testAClosedWindowIsFreedWhileItsListenersAreStillThere() {
        let observations = LoomHostObservations()
        withExtendedLifetime(observations) {
            releasesItsWindow { window in
                let view = LoomHostView(frame: window.root.bounds)
                window.root.addSubview(view)
                observations.watch(LoomHostView.frameDidChangeNotification, of: view) {}
                observations.watch(LoomHostView.boundsDidChangeNotification, of: window) {}
                return view
            }
        }
    }

    #if compiler(>=6.4)
    func testAPostDoesNotTakeLongerForListenersOfOtherViews() {
        let center = NotificationCenter(), name = Notification.Name("ObservedWindowReleaseTests"), view = NSObject(), others = (0..<2000).map { _ in NSObject() }
        var heard = 0, tokens = [center.observe(name, of: view) { heard += 1 }]
        defer { tokens.forEach(center.removeObserver) }
        func shortest() -> TimeInterval {
            (0..<5).map { _ in
                let start = ProcessInfo.processInfo.systemUptime
                for _ in 0..<20 { center.post(name: name, object: view) }
                return ProcessInfo.processInfo.systemUptime - start
            }.min()!
        }
        let alone = shortest()
        tokens += others.map { center.observe(name, of: $0) { XCTFail("called for another view") } }
        XCTAssertLessThan(shortest(), alone * 50)
        XCTAssertEqual(heard, 200)
    }

    func testAnObserverOfAFreedViewDoesNotHearTheNextOneAtItsAddress() {
        let center = NotificationCenter(), name = Notification.Name("ObservedWindowReleaseTests")
        var tokens: [any NSObjectProtocol] = [], heard = 0, reused = 0
        defer { tokens.forEach(center.removeObserver) }
        for _ in 0..<200 {
            var address: ObjectIdentifier?
            autoreleasepool {
                let view = NSObject()
                address = ObjectIdentifier(view)
                tokens.append(center.observe(name, of: view) { heard += 1 })
            }
            let next = NSObject()
            if ObjectIdentifier(next) == address { reused += 1 }
            center.post(name: name, object: next)
        }
        XCTAssertGreaterThan(reused, 0)
        XCTAssertEqual(heard, 0)
    }
    #endif
}
#endif
