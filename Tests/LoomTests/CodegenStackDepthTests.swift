import Dispatch
import XCTest
@testable import LoomCompiler
import LoomCore

final class CodegenStackDepthTests: XCTestCase {
    private static func parenthesized(_ depth: Int) -> String {
        "Text(str(" + String(repeating: "(1 + ", count: depth) + "1" + String(repeating: ")", count: depth) + "))"
    }

    private static func calls(_ depth: Int) -> String {
        "Text(str(" + String(repeating: "abs(1 - ", count: depth) + "2" + String(repeating: ")", count: depth) + "))"
    }

    private static func userCalls(_ depth: Int) -> String {
        "func step(x) = x * 2 - 1\nText(str(" + String(repeating: "step(", count: depth) + "1" + String(repeating: ")", count: depth) + "))"
    }

    private static func chain(_ operators: Int) -> String {
        "Text(str(1" + (0..<operators).map { [" + ", " * ", " - "][$0 % 3] + "2" }.joined() + "))"
    }

    private static func deepest(_ make: (Int) -> String) -> (depth: Int, source: String) {
        for depth in stride(from: 128, through: 1, by: -1) {
            let source = make(depth)
            if (try? CompilerReply.request(["operation": "compile", "source": source, "trust": "app"]).document) != nil { return (depth, source) }
        }
        return (0, make(0))
    }

    func testDeeplyNestedArithmeticCompilesOnDispatchWorkers() throws {
        let cases = [Self.deepest(Self.parenthesized), Self.deepest(Self.calls), Self.deepest(Self.userCalls), Self.deepest(Self.chain)]
        XCTAssertEqual(cases.map(\.depth), [128 / 2 - 3, 128 / 2 - 3, 128 / 2 - 3, 128])
        let expected = try cases.map { try LoomCompiler.compile($0.source).encoded() }
        DispatchQueue.concurrentPerform(iterations: 12) { index in
            let variant = index % cases.count
            let compiled = try? LoomCompiler.compile(cases[variant].source).encoded()
            XCTAssertEqual(compiled, expected[variant])
        }
    }

    private static func nested(_ opening: String, _ depth: Int, _ inside: String = "Text(\"a\")") -> String {
        String(repeating: opening + " { ", count: depth) + inside + String(repeating: " }", count: depth)
    }

    func testDeeplyNestedViewsAndActionsCompileOnTheMainThreadOfWindows() throws {
        let deepest = [
            Self.deepest { Self.nested("VStack", $0) },
            Self.deepest { "state on = true\n" + Self.nested("if on", $0) },
            Self.deepest { "state list = [1, 2]\n" + Self.nested("for item in list", $0) },
            Self.deepest { "state on = true\nButton(\"a\") { " + Self.nested("if on", $0, "on = false") + " }" },
        ]
        XCTAssertEqual(deepest.map(\.depth), [128 - 3, 128 - 3, 128 - 3, 128 - 4])
        let sources = deepest.map(\.source) + [
            "component Card() { VStack { content } }\n" + Self.nested("Card", 31),
            (0..<31).map { "component Card\($0)() { VStack { Card\($0 + 1)() } }\n" }.joined() + "component Card31() { Text(\"a\") }\nCard0()",
        ]
        for source in sources {
            var compiled: Data?
            let done = DispatchSemaphore(value: 0)
            let thread = Thread {
                compiled = try? CompilerReply.request(["operation": "compile", "source": source, "trust": "app"]).document
                done.signal()
            }
            thread.stackSize = 1 << 20
            thread.start()
            done.wait()
            XCTAssertNotNil(compiled, String(source.prefix(60)))
        }
    }

    func testNestingPastTheParserLimitIsRejected() {
        XCTAssertThrowsError(try LoomCompiler.compile(Self.parenthesized(128 + 1)))
    }
}
