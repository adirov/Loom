import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RestingRowsTests: XCTestCase {
    private func makeList(_ row: String = "Text(item.name).id(item.name)") throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("""
        state rows = []
        ScrollView { List(spacing: 0) {
            for item in rows key item.name { HStack { \(row) }.frame(height: 20) }
        } }
        """))
        view.frame = CGRect(x: 0, y: 0, width: 200, height: 100)
        view.runtime.set("rows", .list((0 ..< 40).map { .record(["name": .string("row \($0)")]) }))
        view.updateNow()
        return view
    }

    private func drawn(_ view: LoomView) -> Int {
        view.elements { element in
            guard element.kind == .text, let anchor = LoomLazyAnchor.capture(for: element, in: view.runtime),
                  let row = anchor.list?.children.first(where: { view.runtime.rowKey(of: $0) == anchor.key }) else { return false }
            return row.children.contains { $0.renderObject != nil }
        }.count
    }

    func testRestingRowsHaveNoLayersAndComeBack() throws {
        let view = try makeList(), before = drawn(view)
        XCTAssertGreaterThan(before, 3)
        view.restRows(true)
        XCTAssertEqual(drawn(view), 0)
        view.runtime.set("rows", .list((1 ..< 40).map { .record(["name": .string("row \($0)")]) }))
        view.updateNow()
        XCTAssertEqual(drawn(view), 0)
        XCTAssertNotNil(view.element(id: "row 2"))
        view.restRows(false)
        XCTAssertGreaterThanOrEqual(drawn(view), before)
    }

    func testOneRowIsDrawnWhenItIsAskedFor() throws {
        let view = try makeList()
        view.restRows(true)
        view.drawForItself(try XCTUnwrap(view.element(id: "row 1")))
        XCTAssertEqual(drawn(view), 1)
        view.runtime.set("rows", .list((1 ..< 40).map { .record(["name": .string("row \($0)")]) }))
        view.updateNow()
        XCTAssertEqual(drawn(view), 1)
        view.restRows(true)
        XCTAssertEqual(drawn(view), 1)
    }

    func testAskingForNestedDrawingWakesTheOuterRow() throws {
        let view = LoomView(document: try LoomCompiler.compile(Self.fixture("resting-nested-rows")))
        view.frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        view.updateNow()
        func element(_ id: String) throws -> Element { try XCTUnwrap(view.element(id: id)) }
        let first = try element("one"), child = try element("onechild"), second = try element("two")
        XCTAssertNotNil(first.renderObject)
        view.restRows(true)
        XCTAssertNil(first.renderObject)
        XCTAssertNil(child.renderObject)
        view.drawForItself(child)
        XCTAssertNotNil(first.renderObject)
        XCTAssertNotNil(child.renderObject)
        XCTAssertNil(second.renderObject)
        view.restRows(false)
        XCTAssertNotNil(second.renderObject)

        let list = try makeList("for part in [1] key part { Text(item.name).id(item.name) }")
        let nested = try XCTUnwrap(list.element(id: "row 1"))
        let anchor = try XCTUnwrap(LoomLazyAnchor.capture(for: nested, in: list.runtime))
        XCTAssertEqual(anchor.list?.isLazy, true)
        XCTAssertEqual(anchor.key, .string("row 1"))
    }

    func testRepeatedPicturesBesideMediaRestUntilRequested() throws {
        let view = try makeList(#"Media("clip").frame(width: 10, height: 10); Text(item.name).id(item.name); for k in [1,2] key k { Image("spot").frame(width: 6, height: 6).id(item.name + "-\(k)") }"#)
        let spot = try XCTUnwrap(view.element(id: "row 1-1"))
        XCTAssertNotNil(spot.renderObject)
        view.restRows(true)
        XCTAssertNil(spot.renderObject)
        XCTAssertNil(view.element(id: "row 1")?.renderObject)
        view.drawForItself(spot)
        XCTAssertNotNil(view.element(id: "row 1")?.renderObject)
        XCTAssertNotNil(spot.renderObject)
        XCTAssertNil(view.element(id: "row 2-1")?.renderObject)
        view.restRows(false)
        XCTAssertNotNil(view.element(id: "row 2-1")?.renderObject)
    }

    func testRowsWithControlsKeepTheirLayers() throws {
        let view = try makeList("Text(item.name); Toggle(value: false)"), before = drawn(view)
        view.restRows(true)
        XCTAssertEqual(drawn(view), before)
    }
}
