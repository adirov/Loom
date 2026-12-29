import LoomGeometry
import LoomCompiler
import LoomCore
import XCTest

final class ComponentCallActionScopeTests: XCTestCase {
    private func run(_ source: String, id: String, kind: (Element) -> Int32?, arguments: [Value]) throws -> [(String, [Value])] {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let page = LoomTestPage(document: doc)
        var events: [(String, [Value])] = []
        page.onEmit = { events.append(($0, $1)) }
        let element = try XCTUnwrap(page.element(id))
        page.perform(action: try XCTUnwrap(kind(element)), on: element, arguments: arguments)
        return events
    }

    private let component = """
    state rows = [["key": "a"], ["key": "b"]]
    component Part(key) {
        let idp = key + "-p"
        let s = 3
        ZStack { Rect().frame(width: s, height: s).id(idp) }.id("part-" + key)
    }
    """

    func testOnDragOnComponentCallReadsCallerLocalsAndHandlerValues() throws {
        let source = component + """

        VStack {
            for row in rows key row.key {
                let st = row.key + "!"
                Part(key: row.key).onDrag { emit("drag", row.key, st, dx, dy, ended) }
            }
        }
        """
        let events = try run(source, id: "part-b", kind: { $0.style.onDrag }, arguments: [.double(12), .double(-7), .bool(true), .double(1), .double(2)])
        XCTAssertEqual(events.count, 1)
        XCTAssertEqual(events.first?.1, [.string("b"), .string("b!"), .double(12), .double(-7), .bool(true)])
    }

    func testOnHoverOnComponentCallReadsItsValue() throws {
        let source = component + """

        VStack {
            for row in rows key row.key {
                Part(key: row.key).onHover { emit("hover", row.key, hovering) }
            }
        }
        """
        let events = try run(source, id: "part-a", kind: { $0.style.onHover }, arguments: [.bool(true)])
        XCTAssertEqual(events.first?.1, [.string("a"), .bool(true)])
    }

    func testLocalsOfAnOnTapKeepTheirValuesWhenTheControlPassesOne() throws {
        let source = """
        state draft = "  hello  "
        state tab = 0
        VStack {
            for row in ["a"] {
                TextField("Message", text: $draft).onTap {
                    let text = trim(draft)
                    if text != "" { let line = row + ": " + text; emit("send", text, line) }
                }.id("field")
                Segments(titles: ["One", "Two"], binding: $tab).onTap { let name = "tab"; emit("pick", name) }.id("tabs")
                Slider(value: $tab).onChange { let doubled = newValue * 2; emit("change", newValue, doubled) }.id("slider")
            }
        }
        """
        let submitted = try run(source, id: "field", kind: { $0.style.onTap }, arguments: [.string("  hello  ")])
        XCTAssertEqual(submitted.first?.1, [.string("hello"), .string("a: hello")])
        let picked = try run(source, id: "tabs", kind: { $0.style.onTap }, arguments: [.int(1)])
        XCTAssertEqual(picked.first?.1, [.string("tab")])
        let changed = try run(source, id: "slider", kind: { $0.style.onChange }, arguments: [.int(3)])
        XCTAssertEqual(changed.first?.1, [.int(3), .int(6)])
        let point = "VStack { Text(\"x\").onTap { let across = x * 2; emit(\"tap\", across, y) }.id(\"text\") }"
        let tapped = try run(point, id: "text", kind: { $0.style.onTap }, arguments: [.int(4), .int(5), .int(6), .int(7), .list([])])
        XCTAssertEqual(tapped.first?.1, [.int(8), .int(5)])
    }

    func testRenamingStateKeepsScrollArgumentsInOrderAfterOuterLocals() throws {
        let source = """
        state phase = "screen"
        VStack {
            for row in ["one"] {
                Rect().id("target")
                    .onScroll { emit("scroll", row, [dx, dy, phase, momentum, x, y, t, precise, modifiers, inverted, momentumPhase]) }
                    .onTap { emit("tap", row, phase) }
            }
        }
        """
        let renamed = try LoomElementSource.edit(source, ["op": "rename", "from": "phase", "toName": "screenPhase"])
        let values: [Value] = [.int(3), .int(4), .string("changed"), .bool(false), .int(10), .int(20), .int(50),
                               .bool(true), .list([.string("shift")]), .bool(false), .string("none")]
        for text in [source, renamed] {
            let scroll = try run(text, id: "target", kind: { $0.style.onScroll }, arguments: values)
            XCTAssertEqual(scroll.first?.1, [.string("one"), .list(values)])
            let tap = try run(text, id: "target", kind: { $0.style.onTap }, arguments: [])
            XCTAssertEqual(tap.first?.1, [.string("one"), .string("screen")])
        }
    }

    func testJointOnComponentCallKeepsTheComponentsOwnJointArguments() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        component Box(anchor) { Rect().frame(width: 4, height: 4).body(.dynamic).joint(anchor, kind: .rope) }
        VStack { Box("a").joint("b").id("box") }
        """))
        let joints = try XCTUnwrap(runtime.element("box")?.style.joint.asList)
        let targets = joints.compactMap { joint -> String? in
            guard case let .record(fields) = joint else { return nil }
            return fields["to"]?.asString
        }
        XCTAssertEqual(targets, ["a", "b"])
    }

    func testTypedLocalsInModuleComponentActionsUseTheirOwnModuleTypes() throws {
        let modules = [
            "./ui.loom": """
            export type Pick { label: string }
            component Picker(selected) {
                Button("pick") {
                    let next: Pick = ["label": "A"]
                    let all: [Pick] = [next]
                    selected = all[0].label
                }.id("pick")
            }
            """,
            "./mid.loom": """
            import "./ui.loom"
            component Panel(selected) { Picker(selected: selected) }
            """,
        ]
        let cases = [
            ("import ui from \"./ui.loom\"", "ui.Picker(selected: $chosen)"),
            ("import \"./mid.loom\"", "Panel(selected: $chosen)"),
            ("import ui from \"./ui.loom\"\ntype Pick { count: int }", "ui.Picker(selected: $chosen)"),
        ]
        for (header, call) in cases {
            let document = try LoomCompiler.compile("\(header)\nstate chosen = \"\"\nVStack { \(call) }", modules: { path, _ in
                LoomModuleSource(id: path, text: try XCTUnwrap(modules[path]))
            })
            let runtime = LoomTestPage(document: document)
            let element = try XCTUnwrap(runtime.element("pick"))
            runtime.perform(action: try XCTUnwrap(element.style.onTap), on: element)
            XCTAssertEqual(runtime.value(of: "chosen"), .string("A"), header)
        }
    }

    func testPreparedPreludeKeepsLocalOverridesAndImportedScreenOriginsSeparate() throws {
        let prelude = try LoomCompiler.PreparedPrelude(#"""
        component Screen { Text("default") }
        component FillScreen { Text("fill") }
        component Caption { Text("caption") }
        """#)
        let clear = "meta background = \"clear\"\n"
        let local = #"component Screen { Text("local") }"#
        let imported = #"import parts from "./parts.loom""#
        let modules: LoomModuleResolver = { path, _ in
            LoomModuleSource(id: path, text: #"component Screen { Text("imported") }; component Panel { FillScreen() }"#)
        }
        let source = clear + local + "\n" + imported + "\nVStack { Screen(); parts.Screen(); Caption() }"
        let document = try LoomCompiler.compile(source, prelude: prelude, modules: modules)
        XCTAssertEqual(LoomTestPage(document: document).root.children.map(\.style.text), ["local", "imported", "caption"])
        for body in ["Screen()", local + "\nFillScreen()", imported + "\nparts.Panel()"] {
            XCTAssertThrowsError(try LoomCompiler.compile(clear + body, prelude: prelude, modules: modules)) { error in
                XCTAssertTrue(String(describing: error).contains("paints .background"), "\(error)")
            }
        }
        let original = try LoomCompiler.compile("Screen()", prelude: prelude)
        XCTAssertEqual(LoomTestPage(document: original).root.style.text, "default")
    }

    func testDuplicateDocumentComponentsAreRejectedButPreludeOverridesStillWork() throws {
        let components = #"""
        component Header { Text("First") }
        export component Header { Text("Second") }
        """#
        let source = components + "\nHeader()"
        XCTAssertThrowsError(try LoomCompiler.compile(source)) { error in
            let failure = error as? CompileError
            XCTAssertEqual(failure?.message, "duplicate component Header")
            XCTAssertEqual(failure?.line, 2)
            XCTAssertEqual(failure?.column, 18)
        }
        let imported = #"import parts from "./parts.loom"; parts.Header()"#
        XCTAssertThrowsError(try LoomCompiler.compile(imported, modules: { path, _ in
            LoomModuleSource(id: path, text: components)
        })) { error in
            XCTAssertTrue(String(describing: error).contains("duplicate component Header"))
        }
        let prelude = try LoomCompiler.PreparedPrelude(components)
        let document = try LoomCompiler.compile("Header()", prelude: prelude)
        XCTAssertEqual(LoomTestPage(document: document).root.style.text, "Second")
        let local = try LoomCompiler.compile(#"component Header { Text("Local") }; Header()"#, prelude: prelude)
        XCTAssertEqual(LoomTestPage(document: local).root.style.text, "Local")
    }
}
