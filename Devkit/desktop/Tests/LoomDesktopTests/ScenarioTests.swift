import Foundation
import LoomCompiler
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class ScenarioTests: XCTestCase {
    private func withMock(_ json: String, _ body: (URL) throws -> Void) throws {
        let folder = try temporaryFolder()
        let file = folder.appendingPathComponent("my.mock.json")
        try Data(json.utf8).write(to: file)
        try body(file)
    }

    func testDefaultScenarioIsTheBaseForBothImplicitAndNamedScenarios() throws {
        let source = """
        state text = "none"
        state status = "none"
        VStack {
            Text("text \\(text)")
            Text("status \\(status)")
        }
        """
        let document = try LoomCompiler.compile(source)
        let json = """
        {"state": {"text": "Hi"},
         "scenarios": {
           "default": {"state": {"status": "ready"}, "width": 500, "height": 300},
           "dark": {"theme": "dark"}}}
        """
        try withMock(json) { file in
            for name: String? in [nil, "default", "dark"] {
                let scenario = try Scenario(file, name: name)
                XCTAssertEqual(scenario.width, 500)
                XCTAssertEqual(scenario.height, 300)
                XCTAssertEqual(scenario.theme, name == "dark" ? "dark" : nil)
                let runtime = LoomRuntime(document: document, initialState: scenario.state)
                _ = runtime.flush()
                XCTAssertEqual(texts(runtime.root), ["text Hi", "status ready"])
            }
        }
    }

    func testEachNamedScenarioStartsFromMergedDefaultStateAndScripts() throws {
        let json = """
        {"state": {"nested": {"base": 1, "mode": "base"}},
         "update": {"nested": {"base": 10}},
         "strings": {"a": "base", "keep": "kept"},
         "libraries": {"example.call": {"value": "base", "delayMs": 20}, "base.call": 3},
         "theme": "light", "width": 420, "height": 700,
         "scenarios": {
           "default": {"state": {"nested": {"preset": 2, "mode": "default"}},
                       "update": {"nested": {"preset": 20}},
                       "strings": {"a": "default"}, "libraries": {"example.call": {"value": "default"}},
                       "theme": "dark", "direction": "rtl", "width": 500},
           "named": {"state": {"nested": {"mode": "named"}},
                     "update": {"nested": {"named": 30}},
                     "libraries": {"example.call": "named"},
                     "theme": "light", "direction": "ltr", "height": 300}}}
        """
        try withMock(json) { file in
            let named = try Scenario(file, name: "named")
            XCTAssertEqual(named.state["nested"]?.fields, ["base": .int(1), "preset": .int(2), "mode": .string("named")])
            XCTAssertEqual(named.update["nested"]?.fields, ["base": .int(10), "preset": .int(20), "named": .int(30)])
            XCTAssertEqual(named.strings, ["a": .string("default"), "keep": .string("kept")])
            XCTAssertEqual(named.libraries["base.call"], .int(3))
            XCTAssertEqual(named.libraries["example.call"], .string("named"))
            XCTAssertEqual(named.theme, "light")
            XCTAssertFalse(named.rightToLeft)
            XCTAssertEqual(named.width, 500)
            XCTAssertEqual(named.height, 300)

            let base = try Scenario(file, name: "default")
            XCTAssertEqual(base.state["nested"]?.fields, ["base": .int(1), "preset": .int(2), "mode": .string("default")])
            XCTAssertEqual(base.libraries["example.call"]?.fields, ["value": .string("default")])
            XCTAssertEqual(base.theme, "dark")
            XCTAssertTrue(base.rightToLeft)
            XCTAssertEqual(base.width, 500)
            XCTAssertEqual(base.height, 700)
        }
    }

    func testMalformedDefaultIsRejectedRatherThanIgnored() throws {
        try withMock(#"{"scenarios":{"default":null,"dark":{"theme":"dark"}}}"#) { file in
            for name: String? in [nil, "default", "dark"] {
                XCTAssertThrowsError(try Scenario(file, name: name)) {
                    XCTAssertEqual(($0 as? Failure)?.description, "default scenario in my.mock.json must be an object")
                }
            }
        }
    }

    func testExplicitDefaultWorksWithoutNamedDefaultAndUnknownStillFails() throws {
        try withMock(#"{"state":{"text":"Hi"},"scenarios":{"dark":{"theme":"dark"}}}"#) { file in
            XCTAssertEqual(try Scenario(file, name: "default").state, ["text": .string("Hi")])
            XCTAssertEqual(try Scenario(file, name: nil).state, ["text": .string("Hi")])
            XCTAssertThrowsError(try Scenario(file, name: "missing")) {
                XCTAssertEqual(($0 as? Failure)?.description, "no scenario missing in my.mock.json; available: default, dark")
            }
        }
    }
}
