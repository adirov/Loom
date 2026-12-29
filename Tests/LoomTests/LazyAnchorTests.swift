import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class LazyAnchorTests: XCTestCase {
    private func makeLazyRuntime(items: [Value]) throws -> (LoomRustSession, Element) {
        let source = """
        state items = []
        ScrollView {
            LazyVStack {
                for item in items key item.id {
                    HStack {
                        Text(item.title)
                    }
                }
            }
        }
        """
        let runtime = try loomRuntime(source, trust: .app)
        runtime.set("items", .list(items))
        _ = runtime.flush()
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        for index in 0 ..< list.rowCount {
            runtime.realize(list, row: index)
        }
        _ = runtime.flush()
        return (runtime, list)
    }

    func testCaptureAndResolveSameAndRebuiltRow() throws {
        let items: [Value] = [
            .record(["id": .string("a"), "title": .string("Alpha")]),
            .record(["id": .string("b"), "title": .string("Beta")]),
        ]
        let (runtime, list) = try makeLazyRuntime(items: items)
        let secondRow = list.children[1]
        let textElement = secondRow.children[0]

        let anchor = try XCTUnwrap(LoomLazyAnchor.capture(for: textElement, in: runtime))
        XCTAssertEqual(anchor.key, .string("b"))
        XCTAssertEqual(anchor.path, [0])
        XCTAssertTrue(anchor.list === list)
        XCTAssertTrue(LoomLazyAnchor.isAttached(textElement, in: runtime))
        XCTAssertEqual(LoomLazyAnchor.rowKey(above: textElement, in: runtime), .string("b"))
        XCTAssertTrue(anchor.resolve(current: textElement, in: runtime) === textElement)

        let wrongCurrent = list.children[0].children[0]
        XCTAssertTrue(anchor.resolve(current: wrongCurrent, in: runtime) === textElement)
        XCTAssertTrue(anchor.resolve(current: nil, in: runtime) === textElement)
    }

    func testCaptureOutsideLazyListReturnsNil() throws {
        let source = """
        VStack {
            Text("Plain")
        }
        """
        let runtime = try loomRuntime(source, trust: .app)
        let text = runtime.root.children[0]
        XCTAssertNil(LoomLazyAnchor.capture(for: text, in: runtime))
        XCTAssertNil(LoomLazyAnchor.rowKey(above: text, in: runtime))
        XCTAssertTrue(LoomLazyAnchor.isAttached(text, in: runtime))
    }

    func testResolveFallsBackToOriginWhenRowMissing() throws {
        let items: [Value] = [
            .record(["id": .string("a"), "title": .string("Alpha")]),
            .record(["id": .string("b"), "title": .string("Beta")]),
        ]
        let (runtime, list) = try makeLazyRuntime(items: items)
        let textElement = list.children[1].children[0]
        let anchor = try XCTUnwrap(LoomLazyAnchor.capture(for: textElement, in: runtime))

        runtime.set("items", .list([.record(["id": .string("a"), "title": .string("Alpha")])]))
        _ = runtime.flush()

        XCTAssertTrue(anchor.resolve(current: nil, in: runtime) === anchor.origin)
    }
}
