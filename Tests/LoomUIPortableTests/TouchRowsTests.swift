import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class TouchRowsTests: XCTestCase {
    private func elements(_ source: String) throws -> (session: LoomLayoutSession, named: [String: Element]) {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), trust: .app, visibleRowsOnly: true)
        for list in session.runtime.lazyForEaches { for index in 0..<list.rowCount { session.runtime.realize(list, row: index) } }
        _ = session.runtime.flush()
        var named: [String: Element] = [:]
        session.runtime.root.forEachDescendant { if !$0.style.id.isEmpty { named[$0.style.id] = $0 } }
        return (session, named)
    }

    func testTheRowsOfAShiftedListAreTouchedDownToTheirLayersOrTheFirstUndrawnView() throws {
        let row = "VStack { Rect().id(\"NAME\\(r)\") }.id(\"NAMEbox\\(r)\")"
        func rows(_ name: String) -> String { "List { for r in range(3) key r { \(row.replacingOccurrences(of: "NAME", with: name)) } }.id(\"\(name)list\")" }
        let (session, named) = try elements("""
        VStack {
            ScrollView { VStack { Rect().id("head") \(rows("a")) \(rows("b")) }.id("column") }.id("scroll")
            ScrollView { \(rows("c")) }.id("other")
        }
        """)
        let scroll = try XCTUnwrap(named["scroll"])
        func touched() -> [String] { named.filter { $0.value.touched }.keys.sorted() }
        func clear() {
            session.runtime.root.touched = false
            session.runtime.root.forEachDescendant { $0.touched = false }
        }
        clear()
        for name in named.keys where name.hasPrefix("a") { named[name]?.rendered = true }
        named["abox1"]?.renderObject = NSObject()
        named["column"]?.renderObject = NSObject()
        scroll.touchRows(of: session.runtime.lazyForEaches)
        XCTAssertEqual(touched(), ["a0", "a2", "abox0", "abox1", "abox2", "alist", "bbox0", "bbox1", "bbox2", "blist", "column"])
        XCTAssertEqual(session.runtime.lazyForEaches.map(\.touched), [true, true, false])
        XCTAssertFalse(session.runtime.root.touched)
        clear()
        try XCTUnwrap(named["other"]).touchRows(of: session.runtime.lazyForEaches)
        XCTAssertEqual(touched(), ["cbox0", "cbox1", "cbox2", "clist"])
    }
}
