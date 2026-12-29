import LoomCompiler
import LoomCore
import XCTest

final class ModuleConstantTests: XCTestCase {
    private func compile(_ view: String, module: String) throws -> Document {
        try LoomCompiler.compile("import \"./values.loom\"\n" + view, modules: { path, _ in LoomModuleSource(id: path, text: module) })
    }

    private func texts(_ view: String, module: String) throws -> [String] {
        let runtime = LoomTestPage(document: try compile(view, module: module))
        var found: [String] = []
        func walk(_ element: Element) {
            if element.kind == .text { found.append(element.style.text) }
            element.children.forEach(walk)
        }
        walk(runtime.root)
        return found
    }

    func testFunctionsUseConstantsAndConstantsUseFunctions() throws {
        XCTAssertEqual(try texts("Text(str(area(3)))", module: """
        let base = 4 + 1
        let size = base * 2
        export func area(n) = n * size + base
        """), ["35"])
        XCTAssertEqual(try texts("Text(str(area(3)))", module: """
        let base = 4 + 1
        let size = double(base)
        func double(n) = n * 2
        export func area(n) = n * size + base
        """), ["35"])
        XCTAssertEqual(try texts("Text(str(area(3)))", module: """
        let sizes = map([1, 2], n => double(n))
        func double(n) = n * 2 + extra
        let extra = 1 + 1
        export func area(n) = n * sum(sizes)
        """), ["30"])
    }

    func testAConstantCallsTheFunctionThatReplacesABuiltin() throws {
        XCTAssertEqual(try texts("Text(shown())", module: """
        func unique(list) = "own " + str(count(list))
        let size = unique([1, 1])
        export func shown() = size
        """), ["own 2"])
    }

    func testAComputedConstantLeavesTheSameDocumentAsItsValue() throws {
        func document(_ size: String) throws -> Data {
            try compile("VStack { Text(str(area(3))) Text(str(area(4))) }", module: """
            let size = \(size)
            let names = \(size == "5" ? "[\"a1\", \"a2\"]" : "map([1, 2], n => \"a\" + str(n))")
            export func area(n) = n > 3 ? join(names, " ") : n * size
            """).encoded()
        }
        XCTAssertEqual(try document("2 + 3"), try document("5"))
    }

    func testTheErrorOfAFunctionComesBeforeTheErrorOfAConstant() {
        func message(_ module: String) -> String {
            do {
                _ = try compile("Text(str(area(3)))", module: module)
                return ""
            } catch { return "\(error)" }
        }
        let both = message("let size = nothing(1)\nfunc broken(n) = missing(n)\nexport func area(n) = n * size")
        XCTAssertTrue(both.contains("missing"), both)
        let one = message("let size = nothing(1)\nexport func area(n) = n * 2")
        XCTAssertTrue(one.contains("nothing"), one)
        let cycle = message("let size = other + 1\nlet other = size + 1\nexport func area(n) = n * 2")
        XCTAssertTrue(cycle.contains("cycle"), cycle)
        let copies = (0..<70).map { "let copy\($0) = list" }.joined(separator: "\n")
        let expensive = message("let list = range(100000)\n\(copies)\nlet size = nothing(1)\nexport func area(n) = n * 2")
        XCTAssertTrue(expensive.contains("nothing"), expensive)
    }
}
