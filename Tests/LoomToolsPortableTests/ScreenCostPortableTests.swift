import Foundation
import LoomCore
@testable import LoomTools
import XCTest

final class ScreenCostPortableTests: XCTestCase {
    private func directory() throws -> URL {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory
    }

    private func badScreen() -> String {
        "List { Text(\"message\").blur(8).shadow(radius: 4) }\n"
    }

    private func goodScreen() -> String {
        "VStack { Text(\"message\").blur(8); List { Text(\"message\") } }\n"
    }

    func testCompiledBadScreenReportsCostBudgetAndCLIJSON() throws {
        let directory = try directory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = try write("bad.loom", badScreen(), in: directory)
        _ = try write("bad.budget.json", "{\"cost\":{\"views\":1,\"layers\":1,\"blurs\":0,\"workPerRow\":0,\"workPerFrame\":0}}", in: directory)
        let report = try LoomPortableCheck.check(path: file, root: nil, currentDirectory: directory)
        XCTAssertTrue(report.ok)
        XCTAssertTrue(report.issues.contains { $0.message.hasPrefix("screen cost budget: ") })
        XCTAssertTrue(report.message.contains("bad.loom:"))
        XCTAssertTrue(report.message.contains("rowMultiplier="))
        XCTAssertTrue(report.message.contains("frameMultiplier="))
        XCTAssertTrue(report.message.contains("reason="))
        XCTAssertTrue(report.payload["cost"] is [String: Any])
        XCTAssertTrue(report.payload["costLimit"] is [String: Double])
        XCTAssertEqual(report.payload["costLimitSource"] as? String, "bad.budget.json")
        XCTAssertTrue(report.payload["costRegressions"] is [String])
        let command = LoomPortableCommandLine.run(["loomc", "check", file.path, "--json"], currentDirectory: directory)
        XCTAssertEqual(command.exitCode, 0, command.stderr)
        XCTAssertTrue(command.stdout.contains("costRegressions"))
    }

    func testCompiledGoodScreenStaysWithinCostBudget() throws {
        let directory = try directory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let file = try write("good.loom", goodScreen(), in: directory)
        _ = try write("good.budget.json", "{\"cost\":{\"views\":20,\"layers\":20,\"blurs\":20,\"workPerRow\":20,\"workPerFrame\":20}}", in: directory)
        let report = try LoomPortableCheck.check(path: file, root: nil, currentDirectory: directory)
        XCTAssertTrue(report.ok)
        XCTAssertTrue(report.issues.isEmpty, report.message)
        XCTAssertTrue(report.payload["costLimit"] is [String: Double])
        XCTAssertEqual(report.payload["costLimitSource"] as? String, "good.budget.json")
        XCTAssertNil(report.payload["costRegressions"])
    }

    func testMultiScreenCostPayloadUsesFileKeysWhenOnlyOneBudgetExists() throws {
        let directory = try directory()
        defer { try? FileManager.default.removeItem(at: directory) }
        _ = try write("first.loom", badScreen(), in: directory)
        _ = try write("second.loom", goodScreen(), in: directory)
        _ = try write("first.budget.json", "{\"cost\":{\"views\":1}}", in: directory)
        let report = try LoomPortableCheck.check(path: directory, root: nil, currentDirectory: directory)
        XCTAssertEqual(report.files, 2)
        XCTAssertEqual(report.checked, 2)
        XCTAssertTrue(report.ok)
        XCTAssertTrue(report.issues.contains { $0.message.hasPrefix("screen cost budget: ") })
        XCTAssertTrue(report.payload["cost"] is [String: [String: Any]])
        XCTAssertTrue(report.payload["costLimit"] is [String: [String: Double]])
        XCTAssertTrue(report.payload["costLimitSource"] is [String: String])
        XCTAssertTrue(report.payload["costRegressions"] is [String: [String]])
        let costs = try XCTUnwrap(report.payload["cost"] as? [String: [String: Any]])
        XCTAssertEqual(costs.filter { $0.value["top"] != nil }.keys.map { URL(fileURLWithPath: $0).lastPathComponent }, ["first.loom"])
        XCTAssertTrue(report.message.contains("first.loom: views="), report.message)
        XCTAssertFalse(report.message.contains("second.loom: views="), report.message)
        XCTAssertTrue(report.payload["files"] is Int)
        XCTAssertTrue(report.payload["nodes"] is Int)
        XCTAssertTrue(report.payload["issues"] is [[String: Any]])
        let json = try JSONSerialization.jsonObject(with: report.json) as? [String: Any]
        XCTAssertEqual(json?["ok"] as? Bool, true)
    }
}
