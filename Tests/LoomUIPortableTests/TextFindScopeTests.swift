import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class TextFindScopeTests: XCTestCase {
    private struct Page {
        let session: LoomLayoutSession
        let list: Element

        init(_ source: String) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedTextMeasurer(), trust: .app, visibleRowsOnly: true)
            _ = session.runtime.flush()
            list = try XCTUnwrap(session.runtime.lazyForEaches.first)
            layout()
        }

        func layout(width: CGFloat = 200) {
            _ = session.runtime.flush()
            _ = session.engine.placePage(session.runtime, in: CGSize(width: width, height: 200), realizedRowsOnly: true)
        }

        func set(_ name: String, _ value: Value) {
            session.runtime.set(name, value)
            layout()
        }
    }

    private let states = """
    state word = "a"
    state unused = 0
    state rows = [1, 2, 3, 4]
    state hidden = false
    state seen = 1

    """

    private func page() throws -> Page {
        try Page(states + """
        ScrollView {
            List(spacing: 0) { for row in rows key row { Text("\\(word) \\(row)") } }.padding(h: 12)
        }.fillWidth().fillHeight().hidden(hidden).opacity(seen)
        """)
    }

    private func holds(after change: (Page) -> Void) throws -> Bool {
        let page = try page()
        let scope = LoomTextFindScope(of: page.list, in: page.session.runtime)
        XCTAssertTrue(scope.holds(for: page.list, in: page.session.runtime))
        change(page)
        return scope.holds(for: page.list, in: page.session.runtime)
    }

    func testTheWidthOfARowLeavesOutThePaddingOfTheList() throws {
        let page = try page()
        XCTAssertEqual(LoomTextFindScope(of: page.list, in: page.session.runtime).width, 176)
    }

    func testASearchHoldsUntilSomethingItsRowsDependOnChanges() throws {
        XCTAssertTrue(try holds { $0.set("unused", .int(5)) })
        XCTAssertTrue(try holds { $0.set("word", .string("a")) })
        XCTAssertFalse(try holds { $0.set("word", .string("b")) })
        XCTAssertFalse(try holds { $0.set("rows", .list([.int(1), .int(2), .int(3)])) })
        XCTAssertFalse(try holds { $0.layout(width: 220) })
        XCTAssertFalse(try holds { XCTAssertTrue($0.session.runtime.moveRow($0.list, from: 0, to: 2)) })
        XCTAssertFalse(try holds { $0.list.lazyRows?.removeLast() })
    }

    func testASearchEndsWhenAnotherAlternativeIsShown() throws {
        let page = try Page(states + "ViewThatFits { ScrollView { \(rows) }.frame(width: 150); Text(\"chosen\") }")
        let scope = LoomTextFindScope(of: page.list, in: page.session.runtime)
        XCTAssertTrue(scope.holds(for: page.list, in: page.session.runtime))
        page.layout(width: 100)
        XCTAssertTrue(page.list.isInactiveAlternative)
        XCTAssertFalse(scope.holds(for: page.list, in: page.session.runtime))
        XCTAssertFalse(LoomTextFindScope(of: page.list, in: page.session.runtime).holds(for: page.list, in: page.session.runtime))
    }

    func testASearchHoldsAgainWhenTheChangeIsUndone() throws {
        XCTAssertTrue(try holds {
            $0.set("word", .string("b"))
            $0.set("word", .string("a"))
        })
    }

    func testASearchEndsWithItsList() throws {
        let page = try page()
        let scope = LoomTextFindScope(of: page.list, in: page.session.runtime)
        let other = try self.page()
        XCTAssertFalse(scope.holds(for: page.list, in: other.session.runtime))
        XCTAssertFalse(scope.holds(for: other.list, in: page.session.runtime))
    }

    private func canSearch(_ source: String) throws -> Bool {
        let page = try Page(states + source)
        return LoomTextFindScope.canSearch(page.list, in: page.session.runtime)
    }

    private let rows = "List { for row in rows key row { Text(\"\\(row)\") } }"

    func testAVisibleLongListCanBeSearched() throws {
        XCTAssertTrue(try canSearch("ScrollView { \(rows) }"))
        XCTAssertTrue(try canSearch("VStack { Text(\"title\"); ScrollView { \(rows) }.clip().opacity(0.4) }.background(.accent).cornerRadius(8)"))
    }

    func testOtherListsCannotBeSearched() throws {
        XCTAssertFalse(try canSearch("ScrollView(.horizontal) { HList { for row in rows key row { Text(\"\\(row)\") } } }"))
        XCTAssertFalse(try canSearch("ScrollView { LazyGrid(columns: 2) { for row in rows key row { Text(\"\\(row)\") } } }"))
        XCTAssertFalse(try canSearch("ViewThatFits { ScrollView { \(rows) }.frame(width: 1000); Text(\"chosen\") }"))
        let page = try Page(states + "ScrollView { List { Text(\"title\"); for row in rows key row { Text(\"\\(row)\") } } }")
        let title = try XCTUnwrap(page.list.layoutParent?.children.first)
        XCTAssertEqual(title.layoutParent?.kind, .list)
        XCTAssertTrue(LoomTextFindScope.canSearch(page.list, in: page.session.runtime))
        XCTAssertFalse(LoomTextFindScope.canSearch(title, in: page.session.runtime))
    }

    func testAListInsideAChangedPictureCannotBeSearched() throws {
        for change in [".hidden(true)", ".opacity(0)", ".scale(1.5)", ".scale(x: 2, y: 1)", ".scale(x: 1, y: 2)", ".rotation(30)", ".blur(4)", ".clip()"] {
            XCTAssertFalse(try canSearch("VStack { ScrollView { \(rows) } }\(change)"), change)
        }
        XCTAssertFalse(try canSearch("Pager(selection: $seen) { ScrollView { \(rows) }; ScrollView { \(rows) } }"))
    }

    func testAListWithRowResourcesCannotBeSearched() throws {
        let page = try Page(states + "ScrollView { \(rows) }")
        XCTAssertTrue(LoomTextFindScope.canSearch(page.list, in: page.session.runtime))
        XCTAssertTrue(page.session.runtime.bindLazyRowResources(to: page.list, prepare: { _, _ in }, retire: { _ in }))
        XCTAssertFalse(LoomTextFindScope.canSearch(page.list, in: page.session.runtime))
    }
}
