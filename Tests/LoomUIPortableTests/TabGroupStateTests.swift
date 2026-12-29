import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class TabGroupStateTests: XCTestCase {
    private func root(_ source: String) throws -> Element {
        LoomTestPage(document: try LoomCompiler.compile(source), trust: .app).root
    }

    func testExposedTabsSkipHiddenAndIgnoredBranches() throws {
        let source = """
        VStack {
            HStack {
                VStack { Text("a").id("a"); Text("inner").id("skip") }
                Text("hidden").hidden(true).id("hidden")
                VStack { Text("ignored").id("ignored") }.accessibility("", role: "none")
                VStack { VStack { Text("nested").id("nested") } .id("b") }
                Segments(items: ["1", "2"], selected: 0).id("segments")
            }.id("tabs")
        }
        """
        let group = try XCTUnwrap(root(source).descendant(id: "tabs"))
        let exposed = LoomTabGroupElements.exposed(in: group, hasPagers: false) { ["a", "b", "nested", "hidden", "ignored", "segments"].contains($0.style.id) }
        XCTAssertEqual(exposed.map(\.style.id), ["a", "b", "segments"])
    }
}
