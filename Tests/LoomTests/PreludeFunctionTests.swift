import XCTest
@testable import LoomCompiler
import LoomCore

final class PreludeFunctionTests: XCTestCase {
    private let prelude = #"""
    let unit = 4
    func double(x) = x * 2
    func badgeModel(count) {
        let shown = count > 99 ? "99+" : "\(count)"
        return ["text": shown, "width": double(unit) + count(shown) * unit]
    }
    component Badge(count) {
        let m = badgeModel(count)
        Text(m.text).frame(width: m.width)
    }
    """#

    private let inlined = #"""
    component Badge(count) {
        let shown = count > 99 ? "99+" : "\(count)"
        let m = ["text": shown, "width": 8 + count(shown) * 4]
        Text(m.text).frame(width: m.width)
    }
    """#

    func testAPreludeComponentCallsPreludeFuncs() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("Badge(count: 120)", prelude: prelude))
        XCTAssertEqual(runtime.root.style.text, "99+")
        XCTAssertEqual(runtime.root.style.width, 20)
        let inline = LoomTestPage(document: try LoomCompiler.compile("Badge(count: 120)", prelude: inlined))
        XCTAssertEqual(inline.root.style.width, runtime.root.style.width)
    }

    func testDocumentsAndModulesCallPreludeFuncs() throws {
        XCTAssertEqual(LoomTestPage(document: try LoomCompiler.compile("Text(\"\\(double(21))\")", prelude: prelude)).root.style.text, "42")
        let viaModule = try LoomCompiler.compile("import parts from \"./parts.loom\"\nText(\"\\(parts.quad(3))\")", prelude: prelude, modules: { path, _ in
            LoomModuleSource(id: path, text: "func quad(x) = double(double(x))")
        })
        XCTAssertEqual(LoomTestPage(document: viaModule).root.style.text, "12")
    }

    func testOnlyReachedFuncsAreCompiled() throws {
        let plain = try LoomCompiler.compile("Text(\"a\")", prelude: prelude)
        let without = try LoomCompiler.compile("Text(\"a\")", prelude: "let unit = 4\n" + inlined)
        XCTAssertEqual(plain.encoded(), without.encoded())
        let reached = try LoomCompiler.compile("Badge(count: 1)", prelude: prelude)
        XCTAssertNotNil(reached.symbols?.exprs.values.first { $0.name == "badgeModel" && $0.kind == .function })
        XCTAssertNotNil(reached.symbols?.exprs.values.first { $0.name == "double" && $0.kind == .function })
    }

    func testFamilyFuncsLoadWithTheirFamily() throws {
        let bundle = LoomPreludeBundle(core: "component Card(title) { Text(title) }", families: [
            .init(name: "chat", text: "func shout(text) = upper(text) + \"!\"\ncomponent Shout(text) { Card(title: shout(text)) }"),
        ])
        XCTAssertEqual(Set(LoomPreludeNames.declared(in: bundle.families[0].text)), ["shout", "Shout"])
        let prepared = try LoomCompiler.PreparedPrelude(bundle.text)
        XCTAssertEqual(prepared.families(referencing: ["Text(shout(\"a\"))"]).map(\.name), ["chat"])
        XCTAssertEqual(LoomTestPage(document: try LoomCompiler.compile("Shout(text: \"hi\")", prelude: prepared)).root.style.text, "HI!")
    }

    func testFuncsAreReachedThroughComponentsAndOtherFamilies() throws {
        let bundle = LoomPreludeBundle(core: "func thrice(x) = x * 3\ncomponent Plain(title) { Text(title) }\ncomponent Sum() { Plain(title: \"\\(thrice(2))\") }", families: [
            .init(name: "rows", text: "component Row() { Sum() }\ncomponent Other() { Plain(title: \"\\(unused(1))\") }"),
            .init(name: "sums", text: "func unused(x) = x + 1\nfunc total(x) = thrice(x) + 1"),
        ])
        func functions(_ source: String) throws -> Set<String> {
            let document = try LoomCompiler.compile(source, prelude: bundle.text)
            return Set((document.symbols?.exprs.values.filter { $0.kind == .function } ?? []).map(\.name))
        }
        XCTAssertEqual(try functions("Row()"), ["thrice"])
        XCTAssertEqual(try functions("Text(\"\\(total(2))\")"), ["thrice", "total"])
        XCTAssertEqual(try functions("Other()"), ["unused"])
        XCTAssertEqual(try functions("Plain(title: \"total thrice\")"), ["thrice", "total"])
        XCTAssertEqual(try functions("Plain(title: \"a\")"), [])
        let appended = try LoomCompiler.PreparedPrelude(bundle.text).appending("component Plain(title) { Text(\"\\(total(1))\") }")
        let document = try LoomCompiler.compile("Plain(title: \"a\")", prelude: appended)
        XCTAssertEqual(LoomTestPage(document: document).root.style.text, "4")
    }

    func testTheLastDefinitionOfAFuncIsTheOneReached() throws {
        let bundle = LoomPreludeBundle(core: "func tone(x) = low(x)\nfunc low(x) = x + 1\nfunc high(x) = x + 100", families: [
            .init(name: "loud", text: "component Loud() { Text(\"loud\") }\nfunc tone(x) = high(x)"),
        ])
        func shown(_ source: String, _ prelude: LoomCompiler.PreparedPrelude) throws -> (text: String?, functions: Set<String>) {
            let document = try LoomCompiler.compile(source, prelude: prelude)
            return (LoomTestPage(document: document).root.style.text, Set((document.symbols?.exprs.values.filter { $0.kind == .function } ?? []).map(\.name)))
        }
        let prepared = try LoomCompiler.PreparedPrelude(bundle.text)
        let families = try shown("Text(\"\\(tone(1))\")", prepared)
        XCTAssertEqual(families.text, "101")
        XCTAssertEqual(families.functions, ["tone", "high"])
        let appended = try shown("Text(\"\\(tone(1))\")", prepared.appending("func tone(x) = low(x) * 10"))
        XCTAssertEqual(appended.text, "20")
        XCTAssertEqual(appended.functions, ["tone", "low"])
    }

    func testADocumentFuncMayNotReuseAPreludeFuncName() {
        XCTAssertThrowsError(try LoomCompiler.compile("func double(x) = x\nText(\"\\(double(1))\")", prelude: prelude)) { error in
            XCTAssertTrue("\(error)".contains("prelude func"), "\(error)")
        }
    }

    func testPreludeFuncsMustBePure() {
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\")", prelude: "state n = 0\nfunc bump() { n = n + 1 }")) { error in
            XCTAssertTrue("\(error)".contains("must be pure"), "\(error)")
        }
    }
}
