import Foundation
@testable import LoomCompiler
@testable import LoomCore
import XCTest

final class HandedOverRowsTests: XCTestCase {
    private func rows(_ count: Int) -> [Value] {
        (0 ..< count).map { .record(["id": .int($0), "text": .spans(LoomParsedSpans(plain: "Message \($0)"))]) }
    }

    private func page(_ state: [String: Value]) throws -> LoomRustSession {
        LoomRustSession(document: try LoomCompiler.compile("""
        state rows = []
        state title = ""
        ScrollView { LazyVStack(spacing: 0) { for row in rows key row.id { Text(row.text) } } }
        """, trust: .app), initialState: state, trust: .app)
    }

    func testAPageKeepsTheRowsItWasOpenedWith() throws {
        for count in [0, 1, 255, 256, 3000] {
            let page = try page(["rows": .list(rows(count)), "title": .string("Chat")])
            XCTAssertEqual(page.slots, [.list((0 ..< count).map { .record(["id": .int($0), "text": .list([.record(["text": .string("Message \($0)")])])]) }), .string("Chat")], "\(count) rows")
        }
    }

    func testTheHostLetsGoOfTheRowsItHandedOver() throws {
        for count in [255, 256, 3000] {
            weak var text: LoomParsedSpans?
            let opened = try autoreleasepool {
                let rows = rows(count)
                if case let .record(last) = rows[count - 1], case let .spans(spans)? = last["text"] { text = spans }
                XCTAssertNotNil(text)
                return try page(["rows": .list(rows), "title": .string("")])
            }
            let deadline = Date().addingTimeInterval(20)
            while text != nil, Date() < deadline { Thread.sleep(forTimeInterval: 0.001) }
            XCTAssertNil(text, "\(count) rows")
            withExtendedLifetime(opened) {}
        }
    }
}
