import LoomCompiler
import LoomCore
import XCTest

final class LateImplementationTests: XCTestCase {
    func testImplementingAfterADocumentTookItsLibrariesIsReported() throws {
        let library = LoomLibrary(name: "api", summary: "Test API", functions: [
            LoomFunction("api.early", kind: .action, summary: "Implemented in time"),
            LoomFunction("api.late", kind: .action, summary: "Implemented too late"),
            LoomFunction("api.unused", kind: .action, summary: "Never called"),
        ])
        let libraries = LoomLibraries([library])
        var reported: [String] = [], calls = 0
        let saved = LoomLibraries.onLateImplementation
        LoomLibraries.onLateImplementation = { reported.append($0) }
        defer { LoomLibraries.onLateImplementation = saved }
        libraries.implementAction("api.early") { _, _ in }
        let document = try LoomCompiler.compile("""
        import api
        Text("a").onTap { api.early(); api.late() }
        """, libraries: libraries, trust: .app)
        XCTAssertEqual(reported, [])
        let runtime = LoomTestPage(document: document, libraries: libraries, trust: .app)
        libraries.implementAction("api.unused") { _, _ in }
        libraries.implementAction("api.early") { _, _ in }
        XCTAssertEqual(reported, [])
        libraries.implementAction("api.late") { _, _ in calls += 1 }
        XCTAssertEqual(reported, ["api.late"])
        libraries.implementAction("api.late") { _, _ in calls += 1 }
        XCTAssertEqual(reported, ["api.late"], "once")
        _ = runtime
    }
}
