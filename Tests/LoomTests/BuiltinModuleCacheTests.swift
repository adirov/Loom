import Dispatch
import XCTest
import LoomCompiler
import LoomCore

final class BuiltinModuleCacheTests: XCTestCase {
    func testDocumentOnlyCompilationKeepsBytecodeAndImportedCallRanges() throws {
        let source = #"""
        import ui from "./parts.loom"
        ui.Badge("👩🏽‍💻")
        """#
        let resolve: LoomModuleResolver = { path, _ in
            XCTAssertEqual(path, "./parts.loom")
            return LoomModuleSource(id: path, text: "component Badge(label) { Text(label).padding(4) }")
        }
        let mapped = try LoomCompiler.compileWithSourceMap(source, modules: resolve)
        let document = try LoomCompiler.compile(source, modules: resolve)
        XCTAssertEqual(document.encoded(), mapped.document.encoded())

        let range = try XCTUnwrap(mapped.sourceMap[mapped.document.root])
        XCTAssertEqual((source as NSString).substring(with: NSRange(location: range.lowerBound, length: range.count)), #"ui.Badge("👩🏽‍💻")"#)
    }

    func testRepeatedBuiltinCompilationKeepsAliasesAndSourceRanges() throws {
        let source = #"""
        import axis from "loom:vec3"
        import wind from "loom:wind"
        Text(axis.dot([1, 2, 3], [4, 5, 6]))
        """#
        let first = try LoomCompiler.compileWithSourceMap(source)
        let renamed = source.replacingOccurrences(of: "axis", with: "direction")
        let second = try LoomCompiler.compileWithSourceMap(renamed)
        let repeated = try LoomCompiler.compileWithSourceMap(source)
        XCTAssertEqual(first.sourceMap, repeated.sourceMap)
        XCTAssertNotEqual(first.sourceMap, second.sourceMap)
        XCTAssertEqual(first.document.encoded(), repeated.document.encoded())
        for result in [first, second, repeated] {
            let runtime = LoomTestPage(document: try Document(data: result.document.encoded()))
            XCTAssertEqual(runtime.root.style.text, "32")
        }
    }

    func testConcurrentCompilesKeepIndependentModuleAliases() throws {
        let originals = [
            #"""
            import axis from "loom:vec3"
            import wind from "loom:wind"
            Text(axis.lerp(2, 8, 0.5))
            """#,
            #"""
            import flow from "loom:wind"
            import basis from "loom:vec3"
            Text(basis.lerp(2, 6, 0.5))
            """#,
        ]
        let expected = try originals.map { try LoomCompiler.compile($0).encoded() }
        DispatchQueue.concurrentPerform(iterations: 16) { index in
            let variant = index % originals.count
            let compiled = try? LoomCompiler.compile(originals[variant]).encoded()
            XCTAssertEqual(compiled, expected[variant])
        }
    }

    func testWarmBuiltinStillChecksDuplicateImports() throws {
        _ = try LoomCompiler.compile("import axis from \"loom:vec2\"\nText(0)")
        let source = #"""
        import "loom:vec2"
        import "loom:vec2"
        Text(0)
        """#
        XCTAssertThrowsError(try LoomCompiler.compile(source)) { error in
            XCTAssertEqual((error as? CompileError)?.line, 2)
            XCTAssertTrue(String(describing: error).contains("duplicate imported declaration add"))
        }
    }

    func testFileModulesStillUseTheCurrentResolverContent() throws {
        let source = #"""
        import axis from "loom:vec2"
        import local from "./caption.loom"
        Text(local.caption())
        """#
        for caption in ["Opening", "Changed"] {
            var requested: [String] = []
            let document = try LoomCompiler.compile(source, modules: { path, _ in
                requested.append(path)
                return LoomModuleSource(id: path, text: "func caption() = \"\(caption)\"")
            })
            XCTAssertEqual(requested, ["./caption.loom"])
            XCTAssertEqual(LoomTestPage(document: document).root.style.text, caption)
        }
        XCTAssertThrowsError(try LoomCompiler.compile(source, modules: { path, _ in
            LoomModuleSource(id: path, text: "import \"./caption.loom\"")
        })) { error in
            XCTAssertTrue(String(describing: error).contains("module import cycle"))
        }
    }
}
