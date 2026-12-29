import XCTest
@testable import LoomCompiler
import LoomCore

final class UnusedExpressionTests: XCTestCase {
    private func written(_ source: String) throws -> (whole: Document, written: Document) {
        let whole = try LoomCompiler.compile(source)
        return (whole, try Document(data: LoomCompiler.compileForBuild(source, prelude: nil, libraries: nil, resources: nil, modules: nil, sourceID: "").encoded()))
    }

    func testAWrittenDocumentHoldsOnlyTheFunctionsItCalls() throws {
        let (whole, written) = try written("""
        state n = 2
        func double(x) = x * 2
        func half(x) = x / 2
        func unused(list) = map(list, x => half(x) + n)
        VStack { Text(str(double(n))) }
        """)
        XCTAssertLessThan(written.exprs.count, whole.exprs.count)
        XCTAssertLessThan(written.encoded().count, whole.encoded().count)
        guard case .pure(_, 1)? = whole.symbols?.documentFunctions["half"] else { return XCTFail("a test can't call half") }
    }

    func testFunctionsThatCallEachOtherStay() throws {
        let source = """
        state n = 5
        func unused(x) = x + 1
        func even(x) = x == 0 ? "even" : odd(x - 1)
        func odd(x) = x == 0 ? "odd" : even(x - 1)
        VStack { Text(even(n)) Text(join(map([1, 2, 3], x => str(x + n)), ",")) }
        """
        let (whole, written) = try written(source)
        XCTAssertLessThan(written.exprs.count, whole.exprs.count)
        XCTAssertEqual(texts(LoomTestPage(document: written, trust: .app).root), texts(LoomTestPage(document: whole, trust: .app).root))
    }

    func testEveryKindOfActionIsWrittenAsIfTheUnusedPartsWereNeverThere() throws {
        let api = LoomLibrary(name: "api", summary: "Test library.", functions: [
            LoomFunction("fetch", ["id"], kind: .async, access: .public, summary: "Async fetch."),
            LoomFunction("feed", ["id"], kind: .source, access: .public, summary: "A source."),
        ])
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([api]))
        let start = """
        import api
        state n = 0
        state open = false
        state rows = [["id": 1, "title": "a"], ["id": 2, "title": "b"]]
        state live = null from api.feed(n + 40)
        state error = null

        """
        let unused = """
        func scaled(x) = x * 31 + 7
        func allScaled(list) = map(list, x => scaled(x) - 9)

        """
        let hidden = """
        if false { Text(str(n - 77)).onTap { n = n * 78 + 79 } }
        """
        func rest(_ hidden: String) -> String { """
        func twice(x) = x * 2
        on load(id) {
            try { let row = await api.fetch(id + 1); rows.append(row) } catch problem { error = problem }
        }
        on both() { live = await(timeout: n + 15) all(api.fetch(n + 2), api.fetch(n + 3)) }
        on opened(name) {
            let job = after(n + 4) { n = twice(n) }
            debounce("save" + name, 1) { rows[0].title = name }
            job.cancel()
            if n > 5 { withAnimation(0.2) { open = !open } } else { rows[n + 1] = ["id": n + 6, "title": name]; rows.remove(n) }
            for value in [3, 4] { n += value + 11 }
            emit("opened", name, n + 12)
        }
        VStack {
          \(hidden)
          Text(str(twice(n))).onTap { n += 13; open.toggle() }
          for row in rows { Text(row.title).id(str(row.id + 14)) }
        }
        """ }
        func compile(_ source: String) throws -> Document { try LoomCompiler.compile(source, libraries: libraries) }
        let whole = try compile(start + unused + rest(hidden)), expected = try compile(start + rest(""))
        let written = try LoomCompiler.compileForBuild(start + unused + rest(hidden), prelude: nil, libraries: libraries, resources: nil, modules: nil, sourceID: "")
        let other = try LoomCompiler.compileForBuild(start + rest(""), prelude: nil, libraries: libraries, resources: nil, modules: nil, sourceID: "")
        XCTAssertGreaterThan(whole.exprs.count, expected.exprs.count)
        XCTAssertGreaterThan(whole.actions.count, expected.actions.count)
        XCTAssertEqual(written.actions.count, expected.actions.count)
        XCTAssertEqual(written, other)
        XCTAssertEqual(written.encoded(), other.encoded())
        XCTAssertEqual(written.exprs.map(\.deps), other.exprs.map(\.deps))
        XCTAssertEqual(try Document(data: written.encoded()), written)
    }

    func testAScreenFileIsWrittenWithoutUnusedFunctions() throws {
        let folder = try temporaryFolder()
        let file = folder.appendingPathComponent("page.loom"), prelude = try LoomCompiler.PreparedPrelude("")
        func screen(_ source: String) throws -> Data {
            try source.write(to: file, atomically: true, encoding: .utf8)
            return try XCTUnwrap(LoomScreenBuild.compile(file: file, prelude: prelude, libraries: .standard).binary)
        }
        let page = "state n = 0\nVStack { Text(str(n + 1)) }"
        XCTAssertEqual(try screen("func unused(x) = x * 3 + 4\n" + page), try screen(page))
    }

    func testAContractSeesTheEventsOfAViewThatIsNotShown() throws {
        let (whole, written) = try written("""
        state n = 0
        component Row(name, shown = false) {
          VStack {
            if shown {
              Text(name).id("title").onTap { emit("opened", name) }
              Text(name).onTap { if n > 1 { withAnimation(0.2) { emit("closed") } } else { after(1) { emit("closed", name, n) } } }
              Text(name).onTap { n += 1 }
            }
          }
        }
        func unused(x) = x * 3 + 4
        Row("a")
        """)
        XCTAssertLessThan(written.exprs.count, whole.exprs.count)
        XCTAssertLessThan(written.actions.count, whole.actions.count)
        XCTAssertEqual(LoomScreenContract(written), LoomScreenContract(whole))
        XCTAssertEqual(LoomScreenContract(written).events, ["opened": [1], "closed": [0, 2]])
        XCTAssertEqual(LoomScreenContract(written).ids, ["title"])
    }
}
