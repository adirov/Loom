import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LocalPruningTests: XCTestCase {
    private func row(_ title: String, _ secret: String) -> Value {
        .record(["id": .int(1), "title": .string(title), "secret": .string(secret), "tags": .list([.string("one"), .string("two")])])
    }

    private func tapAll(_ session: LoomLayoutSession) -> String {
        let runtime = session.runtime
        var targets: [Element] = []
        runtime.root.forEachDescendant { if $0.style.id.hasPrefix("tap") { targets.append($0) } }
        var seen: [String] = []
        for target in targets {
            if let action = target.style.onTap { runtime.perform(action: action, on: target) }
            _ = runtime.flush()
            seen.append(runtime.value(of: "got").map { String(describing: $0) } ?? "nil")
        }
        return seen.joined(separator: ",")
    }

    func testActionsInNestedRowsSeeAFieldNoTextReads() throws {
        let bodies = [
            "for tag in row.tags { Text(tag).id(\"tap-\" + tag).onTap { got = row.secret + tag } }",
            "for tag in tags { Text(tag).id(\"tap-\" + tag).onTap { got = row.secret + tag } }",
            "VStack { let shown = suffix\n Text(shown).id(\"tap\").onTap { got = row.secret + shown } }",
            "VStack { let shown = suffix\n for tag in tags { Text(tag + shown).id(\"tap-\" + tag).onTap { got = row.secret + tag } } }",
            "if on { Text(\"x\").id(\"tap\").onTap { got = row.secret } }",
        ]
        for body in bodies {
            for lazy in [false, true] {
                let list = "for row in rows key row.id { VStack { Text(row.title)\n \(body) } }"
                let document = try LoomCompiler.compile("""
                state rows = []
                state tags = ["one", "two"]
                state suffix = "!"
                state on = true
                state got = ""
                \(lazy ? "ScrollView { List { \(list) } }" : "VStack { \(list) }")
                """)
                for trust in [LoomTrust.app, LoomTrust.untrusted] {
                    for whole in [false, true] {
                        let session = LoomLayoutSession(document: document, state: ["rows": .list([row("Alpha", "old")])], measurer: FixedMeasurer(), trust: trust, visibleRowsOnly: true)
                        let runtime = session.runtime
                        _ = session.layout(in: CGSize(width: 500, height: 1000))
                        XCTAssertTrue(tapAll(session).contains("old"), body)
                        if whole {
                            runtime.set("rows", .list([row("Alpha", "new")]))
                        } else {
                            XCTAssertTrue(runtime.applyListOps("rows", [.patch(key: .int(1), fields: ["secret": .string("new")], at: 0)]))
                        }
                        _ = session.layout(in: CGSize(width: 500, height: 1000))
                        let after = tapAll(session)
                        XCTAssertFalse(after.contains("old"), "\(body) lazy \(lazy) whole \(whole): \(after)")
                        XCTAssertTrue(after.contains("new"), "\(body) lazy \(lazy) whole \(whole): \(after)")
                    }
                }
            }
        }
    }
}
