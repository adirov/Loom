import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class HostedPaintOrderTests: XCTestCase {
    private final class View {}

    private func names(_ body: String, drawn: (Element) -> Bool = { _ in false }) throws -> [String] {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(body), trust: .app)
        let root = try XCTUnwrap(runtime.root)
        let ranks = HostedPaintOrder(from: root, hosts: { $0.kind == .media }, isDrawn: drawn).ranks
        var found: [(Int, String)] = []
        root.forEachDescendant { e in if let rank = ranks[ObjectIdentifier(e)] { found.append((rank, e.style.id)) } }
        XCTAssertEqual(found.count, ranks.count)
        XCTAssertEqual(found.map(\.0).sorted(), Array(0..<ranks.count))
        return found.sorted { $0.0 < $1.0 }.map(\.1)
    }

    func testHostedViewsFollowTheTreeAndTheirDepth() throws {
        XCTAssertEqual(try names("VStack { Media(\"a\").id(\"a\"); HStack { Media(\"b\").id(\"b\") }; Media(\"c\").id(\"c\") }"), ["a", "b", "c"])
        XCTAssertEqual(try names("""
        ZStack {
            HStack { Media("a").id("a"); Media("b").id("b").zIndex(-1) }.zIndex(2)
            Media("c").id("c").zIndex(1)
            Media("d").id("d").zIndex(1)
            Media("e").id("e").zIndex(-3)
        }
        """), ["e", "c", "d", "b", "a"])
        XCTAssertEqual(try names("VStack { Text(\"nothing hosted\") }"), [])
    }

    func testDepthReachesAcrossRowsThatDrawNothing() throws {
        let rows = "ZStack { for i in range(0, 3) key i { Media(\"m\").id(\"m\\(i)\").zIndex([5, 0, 1][i]) }; Media(\"top\").id(\"top\").zIndex(2) }"
        XCTAssertEqual(try names(rows), ["m1", "m2", "top", "m0"])
        XCTAssertEqual(try names(rows, drawn: { $0.kind.isTransparent }), ["m0", "m1", "m2", "top"], "a drawn row keeps its views together")
    }

    func testANewViewGoesBelowTheNextOneOrAboveTheLast() {
        let views = (0..<4).map { _ in View() }
        func place(_ rank: Int, among ranks: [Int]) -> (Int, Bool)? {
            var neighbour = HostedPaintOrder.Neighbour<View>(of: rank)
            for other in ranks { neighbour.add(views[other], rank: other) }
            return neighbour.place.flatMap { place in views.firstIndex { $0 === place.view }.map { ($0, place.above) } }
        }
        XCTAssertTrue(try XCTUnwrap(place(1, among: [3, 0, 2])) == (2, false))
        XCTAssertTrue(try XCTUnwrap(place(3, among: [1, 2, 0])) == (2, true))
        XCTAssertTrue(try XCTUnwrap(place(0, among: [3])) == (3, false))
        XCTAssertNil(place(2, among: []))
    }

    func testOnlyHostedViewsChangePlaces() throws {
        let views = (0..<5).map { _ in View() }
        func order(_ ranks: [(rank: Int, view: Int)]) -> [Int]? {
            HostedPaintOrder.restacked(views, hosted: ranks.map { ($0.rank, views[$0.view]) })?.compactMap { v in views.firstIndex { $0 === v } }
        }
        XCTAssertEqual(order([(9, 0), (2, 4), (5, 2)]), [4, 1, 2, 3, 0])
        XCTAssertNil(order([(9, 4), (2, 0), (5, 2)]), "already in order")
        XCTAssertNil(order([(1, 3)]))
        XCTAssertNil(order([]))
    }
}
