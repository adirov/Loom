import AppKit
import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class AccessibilityMenuTests: XCTestCase {
    private static let source = """
    state dismissed = 0
    on key(name, modifiers) { if name == "escape" { dismissed = dismissed + 1 } }
    ZStack(alignment: .topLeading) {
        Text("Behind")
        ZStack(alignment: .topLeading) {
            ZStack { Text("Search") }.frame(width: 100, height: 40).cornerRadius(20).onTap {}
                .accessibility("Search", role: "menuItem").offset(x: 30, y: 50).id("row")
        }.frame(width: 200, height: 200).accessibility("Actions", role: "menu")
    }.frame(width: 400, height: 280)
    """

    private func hosted(routesKeys: Bool) throws -> (LoomView, NSWindow) {
        let frame = CGRect(x: 0, y: 0, width: 400, height: 280)
        let window = makeWindow(frame: frame, deferred: true)
        let view = LoomView(document: try LoomCompiler.compile(Self.source), frame: frame, trust: .app)
        view.routesKeys = routesKeys
        window.contentView = view
        view.updateNow()
        return (view, window)
    }

    private func menu(of view: LoomView) throws -> LoomAccessibilityElement {
        try XCTUnwrap((view.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .menu })
    }

    func testAMenuIsReadWithItsItems() throws {
        let (view, window) = try hosted(routesKeys: true)
        defer { window.close() }
        let menu = try menu(of: view)
        XCTAssertEqual(menu.accessibilityLabel(), "Actions")
        let items = try XCTUnwrap(menu.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(items.map { $0.accessibilityRole() }, [.menuItem])
        XCTAssertEqual(items.map { $0.accessibilityLabel() }, ["Search"])
    }

    func testCancelOnAMenuOrItsItemSendsEscapeToTheDocument() throws {
        let (view, window) = try hosted(routesKeys: true)
        defer { window.close() }
        let menu = try menu(of: view)
        let item = try XCTUnwrap(menu.accessibilityChildren()?.first as? LoomAccessibilityElement)
        let cancel = #selector(NSAccessibilityElement.accessibilityPerformCancel)
        XCTAssertTrue(menu.isAccessibilitySelectorAllowed(cancel))
        XCTAssertTrue(item.accessibilityPerformCancel())
        XCTAssertTrue(menu.accessibilityPerformCancel())
        XCTAssertEqual(view.runtime.value(of: "dismissed"), .int(2))
        let outside = try XCTUnwrap((view.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityLabel() == "Behind" })
        XCTAssertFalse(outside.isAccessibilitySelectorAllowed(cancel))
        XCTAssertFalse(outside.accessibilityPerformCancel())
    }

    func testCancelIsNotOfferedWhenTheViewDoesNotRouteKeys() throws {
        let (view, window) = try hosted(routesKeys: false)
        defer { window.close() }
        let menu = try menu(of: view)
        XCTAssertFalse(menu.isAccessibilitySelectorAllowed(#selector(NSAccessibilityElement.accessibilityPerformCancel)))
        XCTAssertFalse(menu.accessibilityPerformCancel())
    }

    func testTheFocusRingFollowsAnOffsetView() throws {
        let (view, window) = try hosted(routesKeys: true)
        defer { window.close() }
        let row = try XCTUnwrap(view.element(id: "row"))
        view.focus(row)
        let drawn = view.rect(of: row)
        XCTAssertNotEqual(drawn.minX, view.absoluteFrame(row).minX)
        XCTAssertEqual(view.focusRing.frame, drawn.insetBy(dx: -3, dy: -3))
    }
}
