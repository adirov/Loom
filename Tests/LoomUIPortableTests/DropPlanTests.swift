import XCTest
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomUI

final class DropPlanTests: XCTestCase {
    func testContentsKeepTheirFilesAndSetTheirKinds() {
        let modern = LoomDropContents(files: ["/tmp/a.png"], hasImage: true, text: "hello", board: "drag")
        XCTAssertEqual(modern.files, ["/tmp/a.png"])
        XCTAssertEqual(modern.text, "hello")
        XCTAssertEqual(modern.board, "drag")
        XCTAssertEqual(modern.kinds, DropKinds.files | DropKinds.image | DropKinds.text)

        let plain = LoomDropContents(files: ["/tmp/legacy.txt"], hasImage: false, text: nil, board: "drag")
        XCTAssertEqual(plain.files, ["/tmp/legacy.txt"])
        XCTAssertEqual(plain.text, "")
        XCTAssertEqual(plain.kinds, DropKinds.files)
    }

    private func elements(_ source: String) throws -> [String: Element] {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        var found: [String: Element] = [:]
        func visit(_ e: Element) {
            if !e.style.id.isEmpty { found[e.style.id] = e }
            e.children.forEach(visit)
        }
        visit(runtime.root)
        return found
    }

    func testTheShieldCoversEveryDropTargetInsideTheView() {
        let bounds = CGRect(x: 0, y: 0, width: 100, height: 80)
        var shield = LoomDropShieldPlan()
        XCTAssertNil(shield.area(in: bounds))
        shield.cover(CGRect(x: -10, y: 20, width: 50, height: 40), kinds: DropKinds.files)
        XCTAssertEqual(shield.area(in: bounds), CGRect(x: 0, y: 20, width: 40, height: 40))
        XCTAssertEqual(shield.kinds, DropKinds.files)
        shield.cover(CGRect(x: 60, y: 10, width: 10, height: 10), kinds: DropKinds.text)
        XCTAssertEqual(shield.area(in: bounds), CGRect(x: 0, y: 10, width: 70, height: 50))
        XCTAssertEqual(shield.kinds, DropKinds.files | DropKinds.text)
    }

    func testThereIsNoShieldForTargetsOutsideTheViewOrWithoutASize() {
        let bounds = CGRect(x: 0, y: 0, width: 100, height: 80)
        var outside = LoomDropShieldPlan()
        outside.cover(CGRect(x: 200, y: 0, width: 20, height: 20), kinds: DropKinds.files)
        XCTAssertNil(outside.area(in: bounds))
        var beside = LoomDropShieldPlan()
        beside.cover(CGRect(x: 100, y: 0, width: 20, height: 20), kinds: DropKinds.files)
        XCTAssertNil(beside.area(in: bounds))
        var flat = LoomDropShieldPlan()
        flat.cover(CGRect(x: 10, y: 10, width: 0, height: 20), kinds: DropKinds.files)
        XCTAssertNil(flat.area(in: bounds))
    }

    func testOnlyVisibleEnabledDropTargetsNeedTheShield() throws {
        let e = try elements("""
        state seen = ""
        VStack {
            Rect().frame(width: 10, height: 10).id("drop").onDrop { seen = "drop" }
            Rect().frame(width: 10, height: 10).id("hover").onDropHover { seen = "hover" }
            Rect().frame(width: 10, height: 10).id("off").onDrop { seen = "off" }.disabled(true)
            Rect().frame(width: 10, height: 10).id("hidden").onDrop { seen = "hidden" }.hidden(true)
            Rect().frame(width: 10, height: 10).id("plain")
        }
        """)
        let ids = ["drop", "hover", "off", "hidden", "plain"]
        XCTAssertEqual(try ids.filter { LoomDropShieldPlan.covers(try XCTUnwrap(e[$0]), isShown: true) }, ["drop", "hover"])
        XCTAssertFalse(LoomDropShieldPlan.covers(try XCTUnwrap(e["drop"]), isShown: false))
    }
}
