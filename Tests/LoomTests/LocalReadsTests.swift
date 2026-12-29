import XCTest
import LoomCompiler
@testable import LoomCore

final class LocalReadsTests: XCTestCase {
    func testARowPassedToAnActionStaysWhole() throws {
        let document = try LoomCompiler.compile("state rows = []\nstate kept = null\nVStack { for r in rows key r.id { Button(\"Keep\") { kept = r } } }")
        let row: Value = .record(["id": 1, "a": 1, "b": 2])
        let page = LoomTestPage(document: document, initialState: ["rows": .list([row])])
        var button: Element?
        try XCTUnwrap(page.root).forEachDescendant { if $0.kind == .button { button = $0 } }
        page.perform(action: try XCTUnwrap(button?.style.onTap), on: button)
        XCTAssertEqual(page.value(of: "kept"), row)
    }

    func testARowIsBuiltWithoutHandingOverTheListsAroundIt() throws {
        let document = try LoomCompiler.compile("state big = []\nVStack { for r in [\"one\"] key r { let a = big\nlet b = big\nlet c = big\nText(r).opacity(count(a) + count(b) + count(c)) } }")
        let big = Value.list((0..<6).map { .string(String(repeating: "\($0)", count: 1_000_000)) })
        let runtime = LoomRustSession(document: document, initialState: ["big": big], trust: .app)
        func texts(_ e: Element) -> [String] { [e.style.rawText] + e.children.flatMap(texts) }
        XCTAssertTrue(texts(runtime.root).contains("one"), "a packet over 16 MB is refused and the text stays empty")
    }
}
