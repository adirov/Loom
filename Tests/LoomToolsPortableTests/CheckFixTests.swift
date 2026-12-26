import Foundation
import LoomCore
@testable import LoomTools
import XCTest

final class CheckFixTests: XCTestCase {
    private var directory = URL(fileURLWithPath: "/")

    override func setUpWithError() throws {
        directory = FileManager.default.temporaryDirectory.appendingPathComponent("loom-fix-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: directory.path)
        try FileManager.default.removeItem(at: directory)
    }

    private func write(_ text: String, _ name: String = "screen.loom") throws -> URL {
        let file = directory.appendingPathComponent(name)
        try Data(text.utf8).write(to: file)
        return file
    }

    private func text(_ file: URL) throws -> String { String(decoding: try Data(contentsOf: file), as: UTF8.self) }

    private func check(_ file: URL, _ options: String...) -> LoomPortableCommandLine.Result {
        LoomPortableCommandLine.run(["loomc", "check", file.path] + options, currentDirectory: directory)
    }

    private let fade = "// é 🙂 日本\nVStack {\n    Text(\"Saved\")\n        .keyframes(opacity: [1, 0], duration: 0.2)\n}\n"
    private var repaired: String { fade.replacingOccurrences(of: ".keyframes", with: ".opacity(0).keyframes") }

    func testOnlyMatchingEditsThatDoNotOverlapAreApplied() {
        let one = LoomSourceFix([.init(offset: 3, old: "keyframes", new: "X.keyframes")])
        let stale = LoomSourceFix([.init(offset: 0, old: "zz", new: "X")]), outside = LoomSourceFix([.init(offset: 40, old: "a", new: "X")])
        let overlapping = LoomSourceFix([.init(offset: 0, old: "a", new: "X"), .init(offset: 5, old: "yfram", new: "Y")])
        let result = LoomSourceFix.apply([one, one, overlapping, stale, outside, LoomSourceFix([.init(offset: 0, old: "", new: "X")])], to: "ab keyframes cd")
        XCTAssertEqual(result.text, "ab X.keyframes cd")
        XCTAssertEqual(result.applied, [one])
    }

    func testKeyframesAreRepairedAndEveryOtherByteStays() throws {
        for (source, expected) in [(fade, repaired), (fade.replacingOccurrences(of: "\n", with: "\r\n"), repaired.replacingOccurrences(of: "\n", with: "\r\n")), ("\u{FEFF}" + fade, "\u{FEFF}" + repaired)] {
            let file = try write(source)
            let before = check(file)
            XCTAssertTrue(before.stdout.contains("--fix can repair 1, 0 need a person"), before.stdout)
            let preview = check(file, "--fix", "--dry-run")
            XCTAssertTrue(preview.stdout.contains("+        .opacity(0).keyframes"), preview.stdout)
            XCTAssertEqual(try text(file), source)
            let fixed = check(file, "--fix")
            XCTAssertEqual(fixed.exitCode, 0, fixed.stdout)
            XCTAssertTrue(fixed.stdout.contains("Repaired 1 findings in 1 files"), fixed.stdout)
            XCTAssertTrue(fixed.stdout.contains("0 errors, 0 warnings"), fixed.stdout)
            XCTAssertEqual(Array(try text(file).utf8), Array(expected.utf8))
        }
    }

    func testADocumentThatIsRightIsNotWritten() throws {
        let file = try write(repaired), old = Date(timeIntervalSince1970: 1_000_000_000)
        try FileManager.default.setAttributes([.modificationDate: old], ofItemAtPath: file.path)
        XCTAssertTrue(check(file, "--fix").stdout.contains("Repaired 0 findings"))
        XCTAssertEqual(try FileManager.default.attributesOfItem(atPath: file.path)[.modificationDate] as? Date, old)
    }

    func testCertainRepairs() throws {
        let state = "state items = [[\"id\": 1, \"size\": 2]]\nstate open = false\n"
        let cases = [
            "HStack { Text(\"a\").keyframes(opacity: [1, 0], duration: 0.2); Text(\"b\").keyframes(opacity: [1, 0], scale: [1, 0.5], duration: 0.2) }\n":
                "HStack { Text(\"a\").opacity(0).keyframes(opacity: [1, 0], duration: 0.2); Text(\"b\").opacity(0).scale(0.5).keyframes(opacity: [1, 0], scale: [1, 0.5], duration: 0.2) }\n",
            "ScrollView {\n    List {\n        for row in items key row.id {\n            Text(\"\\(row.size / sum(items, x => x.size))\")\n            Text(str(sum(items, x => x.size)))\n        }\n    }\n}\n":
                "ScrollView {\n    List {\n        let sharedSum = sum(items, x => x.size)\n        for row in items key row.id {\n            Text(\"\\(row.size / sharedSum)\")\n            Text(str(sharedSum))\n        }\n    }\n}\n",
            "func total() = sum(items, x => x.size)\nScrollView {\n    List {\n        for row in items key row.id {\n            let items = [row]\n            Text(str(total())).id(\"\\(count(items))\")\n        }\n    }\n}\n":
                "func total() = sum(items, x => x.size)\nScrollView {\n    List {\n        let sharedTotal = total()\n        for row in items key row.id {\n            let items = [row]\n            Text(str(sharedTotal)).id(\"\\(count(items))\")\n        }\n    }\n}\n",
            "func own() = any(items, x => x.id == 1) ? 1 : 0\nfunc rest() {\n    let first = filter(items, x => x.id == own()) + filter(items, x => x.id != own())\n    return map(first, x => x.id)\n}\nVStack {\n    let mine = find(items, x => x.id == own())\n    Text(str(count(rest())) + str(mine.id))\n}\n":
                "func own() = any(items, x => x.id == 1) ? 1 : 0\nfunc rest() {\n    let sharedOwn = own()\n    let first = filter(items, x => x.id == sharedOwn) + filter(items, x => x.id != sharedOwn)\n    return map(first, x => x.id)\n}\nVStack {\n    let sharedOwn2 = own()\n    let mine = find(items, x => x.id == sharedOwn2)\n    Text(str(count(rest())) + str(mine.id))\n}\n",
            "func shown() = filter(items, x => x.id != 0)\nScrollView { List {\n    for row, i in shown() key row.id {\n        Text(row.id)\n        if i < count(shown()) - 1 { Divider() }\n    }\n} }\n":
                "func shown() = filter(items, x => x.id != 0)\nScrollView { List {\n    let sharedShown = shown()\n    for row, i in sharedShown key row.id {\n        Text(row.id)\n        if i < count(sharedShown) - 1 { Divider() }\n    }\n} }\n",
            "import time\nstate now = 0 from time.tick(1)\nText(\"a\")\n": "import time\nText(\"a\")\n",
        ]
        for (source, expected) in cases {
            let file = try write(state + source)
            let result = check(file, "--fix")
            XCTAssertEqual(try text(file), state + expected, result.stdout)
            XCTAssertTrue(result.stdout.contains("0 errors, 0 warnings"), result.stdout)
        }
    }

    func testFindingsWithoutACertainRepairAreOnlyShown() throws {
        let state = "import time\nstate items = [[\"id\": 1, \"size\": 2]]\nstate on = false\n"
        for source in [
            "VStack { Text(\"a\").opacity(0.5).keyframes(opacity: [1, 0], duration: 0.2) }",
            "VStack { Text(\"a\").keyframes(opacity: on ? [1, 0] : [], duration: 0.2) }",
            "component Ghost(t) { Text(t).keyframes(opacity: [1, 0], duration: 0.2) }\nVStack { Ghost(t: \"a\") }",
            "ScrollView { List { for row in items key row.id { Text(str(count(items, x => x.size == row.id))) } } }",
            "ScrollView { List { for row in items key row.id {\nlet all = items\nText(str(sum(all, x => x.size))) } } }",
            "func own(id) = any(items, x => x.id == id) ? id : 0\nVStack {\n    let rows = map([1, 2], n => count(filter(items, x => x.id == own(n))))\n    Text(str(rows[0]))\n}",
            "func own() = any(items, x => x.id == 1) ? 1 : 0\nfunc rest() = filter(items, x => x.id == own())\nVStack { Text(str(count(rest()))) }",
            "state now = 0 from time.tick(1)\nText(\"a\").id(\"now\")",
        ] {
            let file = try write(state + source)
            let result = check(file, "--fix")
            XCTAssertTrue(result.stdout.contains("0 errors, 1 warnings"), "\(source)\n\(result.stdout)")
            XCTAssertEqual(try text(file), state + source)
        }
    }

    func testAnErrorStopsTheRepairsOfItsFileOnly() throws {
        let broken = try write(fade + "Text(missing)\n", "a.loom"), other = try write(fade, "b.loom")
        let mocked = try write(fade, "c.loom"), mock = try write("{\"state\": {\"missing\": 1}}", "c.mock.json")
        XCTAssertEqual(check(directory, "--fix").exitCode, 1)
        XCTAssertEqual(try text(broken), fade + "Text(missing)\n")
        XCTAssertEqual(try text(other), repaired)
        XCTAssertEqual(try text(mocked), fade)
        try FileManager.default.removeItem(at: mock)
    }

    func testARepairThatBringsAnErrorOrChangesNothingIsNotTaken() {
        let good = LoomCheckIssue(file: "a", severity: "warning", message: "m", fix: LoomSourceFix([.init(offset: 0, old: "a", new: "x")]))
        let bad = LoomCheckIssue(file: "a", severity: "warning", message: "n", fix: LoomSourceFix([.init(offset: 1, old: "b", new: "y")]))
        let result = LoomCheckFix.run("ab", [good, bad], issues: { $0 }) { text in
            (text.contains("a") ? [good] : []) + [text.contains("y") ? LoomCheckIssue(file: "a", severity: "error", message: "e") : bad]
        }
        XCTAssertEqual(result.text, "xb")
        XCTAssertEqual(result.repaired, [good])
        XCTAssertEqual(result.report, [bad])
    }

    func testNothingIsWrittenThroughALinkOutOfTheFolderOrIntoAFolderThatIsReadOnly() throws {
        let outside = try write(fade, "outside.loom"), project = directory.appendingPathComponent("project", isDirectory: true)
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try FileManager.default.createSymbolicLink(at: project.appendingPathComponent("link.loom"), withDestinationURL: outside)
        let result = check(project, "--fix")
        XCTAssertEqual(result.exitCode, 1)
        XCTAssertTrue(result.stdout.contains("leads out of"), result.stdout)
        XCTAssertEqual(try text(outside), fade)
        try FileManager.default.removeItem(at: project)
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: directory.path)
        guard !FileManager.default.isWritableFile(atPath: directory.path) else { return }
        XCTAssertEqual(check(outside, "--fix").exitCode, 1)
        XCTAssertEqual(try text(outside), fade)
    }

    func testJSONNamesWhatWasRepaired() throws {
        let file = try write(fade), result = check(file, "--fix", "--json")
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(result.stdout.utf8)) as? [String: Any])
        XCTAssertEqual((object["repaired"] as? [[String: Any]])?.first?["line"] as? Int, 4)
        XCTAssertEqual((object["diff"] as? String)?.contains(".opacity(0)"), true)
        XCTAssertEqual(object["ok"] as? Bool, true)
    }
}
