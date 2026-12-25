import LoomCore
import XCTest

final class UnimplementedFunctionsTests: XCTestCase {
    private let kinds: [(suffix: String, kind: LoomFunction.Kind)] = [("pure", .pure), ("action", .action), ("source", .source), ("async", .async)]

    private func library(_ name: String, extra: [LoomFunction] = []) -> LoomLibrary {
        LoomLibrary(name: name, summary: "Test library.", functions: kinds.map { LoomFunction($0.suffix, kind: $0.kind, summary: "Test function.") } + extra)
    }

    private func implement(_ name: String, _ kind: LoomFunction.Kind, in libraries: LoomLibraries) {
        switch kind {
        case .pure: libraries.implement(name) { _ in .null }
        case .action: libraries.implementAction(name) { _, _ in }
        case .source: libraries.implementSource(name) { _, _, _ in {} }
        case .async: libraries.implementAsync(name) { _, _ in }
        }
    }

    func testEveryKindIsUnimplementedUntilItGetsABody() {
        let libraries = LoomLibraries([library("host")])
        var left = kinds.map { "host." + $0.suffix }
        XCTAssertEqual(libraries.unimplemented, left.sorted())
        for (suffix, kind) in kinds {
            let name = "host." + suffix
            XCTAssertTrue(libraries.isUnimplemented(name), name)
            implement(name, kind, in: libraries)
            XCTAssertFalse(libraries.isUnimplemented(name), name)
            left.removeAll { $0 == name }
            XCTAssertEqual(libraries.unimplemented, left.sorted())
        }
        XCTAssertFalse(libraries.isUnimplemented("host.other"))
        XCTAssertFalse(libraries.isUnimplemented(""))
    }

    func testANameWithAnActionAndAnAsyncFunctionNeedsBoth() {
        for order in [[LoomFunction.Kind.action, .async], [.async, .action]] {
            let both = order.map { LoomFunction("both", kind: $0, summary: "Test function.") }
            for first in order {
                let libraries = LoomLibraries([library("host", extra: both)])
                XCTAssertTrue(libraries.isUnimplemented("host.both"))
                implement("host.both", first, in: libraries)
                XCTAssertTrue(libraries.isUnimplemented("host.both"))
                XCTAssertEqual(libraries.unimplemented.filter { $0 == "host.both" }, ["host.both"])
                implement("host.both", first == .async ? .action : .async, in: libraries)
                XCTAssertFalse(libraries.isUnimplemented("host.both"))
                XCTAssertFalse(libraries.unimplemented.contains("host.both"))
            }
        }
    }

    func testMergedLibrariesKeepWhatEachSideImplements() {
        let one = LoomLibraries([library("one")]), two = LoomLibraries([library("two")])
        implement("one.pure", .pure, in: one)
        implement("two.async", .async, in: two)
        let merged = one.merged(with: two), copy = LoomLibraries().merged(with: merged)
        for libraries in [merged, copy] {
            XCTAssertEqual(libraries.unimplemented, ["one.action", "one.async", "one.source", "two.action", "two.pure", "two.source"])
            for library in ["one", "two"] {
                for (suffix, _) in kinds {
                    let name = library + "." + suffix
                    XCTAssertEqual(libraries.isUnimplemented(name), libraries.unimplemented.contains(name), name)
                }
            }
        }
        implement("one.action", .action, in: copy)
        XCTAssertFalse(copy.isUnimplemented("one.action"))
        XCTAssertTrue(merged.isUnimplemented("one.action"))
    }
}
