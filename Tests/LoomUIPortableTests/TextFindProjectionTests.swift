import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class TextFindProjectionTests: XCTestCase {
    private final class Live: LoomEnvironment {
        let loomLocale = Locale(identifier: "ar_EG")
        let loomTimeZone = TimeZone(secondsFromGMT: 12_600)!
        var asked = 0

        func localized(_ key: String) -> String {
            asked += 1
            return "live \(key)"
        }

        func formatted(_ key: String, _ args: [Value]) -> String? {
            asked += 1
            return "live \(key)"
        }
    }

    private func environment(_ projection: LoomTextFindProjection, functions: [String] = [], live: LoomEnvironment? = nil) -> LoomFindProjectionEnvironment {
        LoomFindProjectionEnvironment(functions: functions, projection: projection, live: live)
    }

    private func texts(_ element: Element) -> [String] {
        (element.kind == .text ? [element.style.text] : []) + element.children.flatMap(texts)
    }

    private func texts(ofRow index: Int, in source: String, _ projection: LoomTextFindProjection) throws -> (texts: [String], unsupported: Bool, asked: Int) {
        let document = try LoomCompiler.compile(source)
        let live = Live()
        let runtime = LoomRuntime(document: document, environment: live, trust: .app)
        _ = runtime.flush()
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let asked = live.asked
        let environment = environment(projection, functions: document.functions, live: live)
        var reply = try XCTUnwrap(runtime.pageSession?.searchRow(list, index, width: nil, limit: 64, environment: environment, text: nil))
        XCTAssertEqual(reply.value(), .int(index))
        let row = try XCTUnwrap(reply.readTree(document))
        return (texts(row), environment.unsupported, live.asked - asked)
    }

    func testRowsAreReadWithTheWordsOfTheSearch() throws {
        let source = "ScrollView { List { for i in range(0, 5) key i { VStack { Text(l10n(\"title\")); Text(l10n(\"count\", i)) } } } }"
        var keys: [String] = []
        let row = try texts(ofRow: 3, in: source, LoomTextFindProjection(localize: { key, arguments in
            keys.append(key)
            return arguments.isEmpty ? "Title" : "\(arguments[0].text) items"
        }))
        XCTAssertEqual(row.texts, ["Title", "3 items"])
        XCTAssertEqual(Set(keys), ["title", "count"])
        XCTAssertFalse(row.unsupported)
        XCTAssertEqual(row.asked, 0)
    }

    func testWordsTheSearchDoesNotKnowMakeTheRowUnsupported() throws {
        let row = try texts(ofRow: 1, in: "ScrollView { List { for i in range(0, 5) key i { Text(l10n(\"title\")) } } }", LoomTextFindProjection())
        XCTAssertEqual(row.texts, ["title"])
        XCTAssertTrue(row.unsupported)
        XCTAssertEqual(row.asked, 0)

        let plain = try texts(ofRow: 1, in: "ScrollView { List { for i in range(0, 5) key i { Text(\"row \\(i)\") } } }", LoomTextFindProjection())
        XCTAssertEqual(plain.texts, ["row 1"])
        XCTAssertFalse(plain.unsupported)
    }

    func testTranslationsKeepTheirArguments() {
        var calls: [(String, [Value])] = []
        let known = environment(LoomTextFindProjection(localize: { key, arguments in
            calls.append((key, arguments))
            return key == "known" ? "word" : nil
        }))
        XCTAssertEqual(known.localized("known"), "word")
        XCTAssertEqual(known.formatted("known", [.int(2), .string("x")]), "word")
        XCTAssertFalse(known.unsupported)
        XCTAssertEqual(known.localized("other"), "other")
        XCTAssertTrue(known.unsupported)
        XCTAssertEqual(calls.map(\.0), ["known", "known", "other"])
        XCTAssertEqual(calls.map(\.1), [[], [.int(2), .string("x")], []])

        let formatted = environment(LoomTextFindProjection(localize: { _, _ in nil }))
        XCTAssertNil(formatted.formatted("other", [.int(1)]))
        XCTAssertTrue(formatted.unsupported)
    }

    func testFunctionsOfTheAppAnswerOnlyThroughTheSearch() {
        var calls: [(String, [Value])] = []
        let projection = LoomTextFindProjection(evaluate: { name, arguments in
            calls.append((name, arguments))
            return name == "probe.label" ? .string("label \(arguments.map(\.text).joined())") : nil
        })
        let allowed = environment(projection, functions: ["probe.feed", "probe.label"])
        XCTAssertEqual(allowed.host(1, [.int(4)]), .string("label 4"))
        XCTAssertFalse(allowed.unsupported)
        XCTAssertEqual(allowed.host(0, []), .null)
        XCTAssertTrue(allowed.unsupported)
        XCTAssertEqual(calls.map(\.0), ["probe.label", "probe.feed"])
        XCTAssertEqual(calls.first?.1, [.int(4)])

        for index in [Int32(-1), 2, .max] {
            let unknown = environment(projection, functions: ["probe.feed", "probe.label"])
            XCTAssertEqual(unknown.host(index, []), .null)
            XCTAssertTrue(unknown.unsupported)
        }
        XCTAssertEqual(calls.count, 2)

        let denied = environment(LoomTextFindProjection(), functions: ["probe.label"])
        XCTAssertEqual(denied.host(0, [.int(4)]), .null)
        XCTAssertTrue(denied.unsupported)
    }

    func testPictureSizesAreNotAskedFor() {
        let pictures = environment(LoomTextFindProjection(localize: { key, _ in key }))
        XCTAssertNil(pictures.imageSize("photo"))
        XCTAssertTrue(pictures.unsupported)
    }

    func testDatesAndNumbersFollowTheScreen() {
        let live = Live()
        let screen = environment(LoomTextFindProjection(), live: live)
        XCTAssertEqual(screen.loomLocale, live.loomLocale)
        XCTAssertEqual(screen.loomTimeZone, live.loomTimeZone)

        let alone = environment(LoomTextFindProjection())
        XCTAssertEqual(alone.loomLocale, LoomEnvironmentDefaults.locale)
        XCTAssertEqual(alone.loomTimeZone, LoomEnvironmentDefaults.timeZone)
    }
}
