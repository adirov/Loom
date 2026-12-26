import LoomCompiler
import LoomCore
import XCTest

final class EagerRepeatLintTests: XCTestCase {
    func testWarningUsesTheRenderedListParent() throws {
        let source = """
        state items = []
        state visible = true
        component Rows(items) {
            for row in items { Text(row) }
        }
        VStack {
            List { if visible { Rows(items: items) } }
            HList { Rows(items: items) }
            List { VStack { Rows(items: items) } }
            for row in [1, 2] { Text(row) }
            for row in slice(items, 0, 5) { Text(row) }
        }
        """
        var warnings: [CompileError] = []
        _ = try LoomCompiler.compile(source, warnings: { warnings.append($0) })
        XCTAssertEqual(warnings.count, 1)
        XCTAssertEqual(warnings.first?.line, 4)
        XCTAssertEqual(warnings.first?.message.hasPrefix("This for loop builds every row at once and its collection has no compile-time bound."), true)
        XCTAssertEqual(warnings.first?.message.contains("slice(items, 0, 50)"), true)
    }

    func testUserCodeIsToldThatABareListDoesNotScroll() throws {
        let source = """
        state items = []
        VStack {
            List { for row in items key row { Text(row) } }.grow()
            ScrollView { List { for row in items key row { Text(row) } } }.grow()
            ScrollView { VStack { List { for row in items key row { Text(row) } } } }.grow()
        }
        """
        var user: [CompileError] = []
        _ = try LoomCompiler.compile(source, trust: .user, warnings: { user.append($0) })
        let unscrolled = user.filter { $0.message.hasPrefix("This List doesn't scroll by itself") }
        XCTAssertEqual(unscrolled.map(\.line), [3])
        XCTAssertEqual(unscrolled.first?.strict, false)
        var app: [CompileError] = []
        _ = try LoomCompiler.compile(source, warnings: { app.append($0) })
        XCTAssertTrue(app.allSatisfy { !$0.message.hasPrefix("This List doesn't scroll by itself") })
    }

    func testATopLevelLetListThatNoActionWritesIsBounded() throws {
        func warnings(_ source: String) throws -> [Int] {
            var found: [CompileError] = []
            _ = try LoomCompiler.compile(source, warnings: { found.append($0) })
            return found.filter { $0.message.hasPrefix("This for loop builds every row at once") }.map(\.line)
        }
        XCTAssertEqual(try warnings("let names = [\"All\", \"Missed\", \"Outgoing\"]\nVStack { for n in names { Text(n) } }"), [])
        XCTAssertEqual(try warnings("let names = [\"All\"]\nVStack { for n in names { Text(n) }\n Button(\"x\") { names.append(\"y\") } }"), [2])
        XCTAssertEqual(try warnings("let names = [\"All\"]\non add() { names = names + [\"z\"] }\nVStack { for n in names { Text(n) } }"), [3])
        XCTAssertEqual(try warnings("let names = [\"All\"]\nstate t = nil\nVStack { for n in names { Text(n) }\n Button(\"x\") { names = after(1) { emit(\"done\") } } }"), [3])
        XCTAssertEqual(try warnings("state names = [\"All\"]\nVStack { for n in names { Text(n) } }"), [2])
        XCTAssertEqual(try warnings("let names = []\nVStack { for n in names { Text(n) } }"), [])
    }

    func testAHostThatNamesItsGrowingListsHearsOnlyAboutThose() throws {
        let prelude = "let growingLists = [\"members\", \"stickers\"]\ncomponent Card() { VStack { content } }"
        let state = "state data = [:]\nstate shown = 5\nlet first = 8\nfunc active() = filter(data.members, m => m.on)\n"
        func warnings(_ source: String, checks: Bool = true) throws -> [CompileError] {
            var found: [CompileError] = []
            _ = try LoomCompiler.compile(state + source, prelude: prelude, modules: { _, _ in
                LoomModuleSource(id: "/rows.loom", text: "component Rows(items) { for row in items { Text(row) } }")
            }, performanceChecks: checks, warnings: { found.append($0) })
            return found.filter { $0.message.hasPrefix("This for loop builds every row at once") }
        }
        for loud in ["data.members", "active()", "sortBy(data.pack.stickers, s => s.date)", "data.topStickers ?? []", "slice(data.members, 0, shown)", "slice(data.members, 5, count(data.members))",
                     "data.members + [data.me]", "shown > 1 ? data.members : [1]", "data.members.items"] {
            XCTAssertEqual(try warnings("VStack { Card { for row in \(loud) { Text(row.name) } } }").map(\.line), [5], loud)
            XCTAssertEqual(try warnings("VStack { let list = \(loud)\nfor row in list { Text(row.name) } }").map(\.line), [6], loud)
            XCTAssertEqual(try warnings("ScrollView { List { for row in \(loud) { Text(row.name) } } }").count, 0, loud)
            XCTAssertEqual(try warnings("VStack { for row in \(loud) { Text(row.name) } }", checks: false).count, 0, loud)
        }
        for silent in ["data.buttons", "slice(data.members, 0, first)", "slice(data.members, shown * 3, shown * 3 + 3)", "slice(data.members, 0, min(shown, 40))", "data.members[0].tags", "range(shown)", "keys(data.member)"] {
            XCTAssertEqual(try warnings("VStack { for row in \(silent) { Text(str(row)) } }").count, 0, silent)
        }
        XCTAssertEqual(try warnings("component Panel() { slot body }\nVStack { Panel { slot body { for row in data.members { Text(row.name) } } } }").map(\.line), [6])
        XCTAssertEqual(try warnings("component Tiles(members) { for m in members { Text(m) } }\nVStack { for i in range(3) { Tiles(members: slice(data.members, i * 3, i * 3 + 3)) } }").count, 0)
        XCTAssertEqual(try warnings("VStack { for row in slice(data.members, 0, first) { for tag in row.tags { Text(tag) } } }").count, 0)
        XCTAssertEqual(try warnings("import \"./rows.loom\"\nVStack { Rows(items: data.members) }").map(\.file), ["/rows.loom"])
        XCTAssertEqual(try warnings("import \"./rows.loom\"\nVStack { Rows(items: data.buttons) }").count, 0)
    }

    func testWarningIdentifiesTheModuleFile() throws {
        var warnings: [CompileError] = []
        _ = try LoomCompiler.compile("""
        import "./rows.loom"
        state items = []
        VStack { Rows(items: items) }
        """, modules: { _, _ in
            LoomModuleSource(id: "/modules/rows.loom", text: "component Rows(items) { for row in items { Text(row) } }")
        }, warnings: { warnings.append($0) })
        XCTAssertEqual(warnings.count, 1)
        XCTAssertEqual(warnings.first?.file, "/modules/rows.loom")
        XCTAssertEqual(warnings.first?.line, 1)
    }
}
