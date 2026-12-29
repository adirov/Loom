@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class StringsTests: XCTestCase {
    func testRuntimePluralUsesCanonicalOtherKeyForBothForms() throws {
        let environment = try Environment(nil)
        environment.strings = ["Files_one": "%d file", "Files_other": "%d files"]
        let source = """
        state n = 1
        VStack {
            Text(l10n("Files_other", n))
            Text(l10nPlural("Files", n))
            Text(l10nPlural("Files_other", n))
        }
        """
        let runtime = LoomRuntime(document: try LoomCompiler.compile(source), environment: environment)
        _ = runtime.flush()
        XCTAssertEqual(texts(runtime.root), ["1 file", "1 file", "1 file"])
        for (count, expected) in [(2, "2 files"), (0, "0 files"), (-1, "-1 file")] {
            runtime.set("n", .int(count))
            _ = runtime.flush()
            XCTAssertEqual(texts(runtime.root), [expected, expected, expected])
        }
    }

    func testPluralFallbackAndOrdinaryKeysKeepTheirExistingMeaning() throws {
        let environment = try Environment(nil)
        environment.strings = [
            "Only_other": "%d items",
            "Count_countable": "%d total",
            "Legacy_one": "%d entry",
            "Legacy_other": "%d entries",
            "Label": "Value %@",
            "Ordinary_other": "Hello %@",
        ]
        XCTAssertEqual(environment.formatted("Only_other", [.int(1)]), "1 items")
        XCTAssertEqual(environment.formatted("Count_other", [.int(1)]), "1 total")
        XCTAssertEqual(environment.formatted("Legacy", [.int(1)]), "1 entry")
        XCTAssertEqual(environment.formatted("Legacy", [.int(2)]), "2 entries")
        XCTAssertEqual(environment.formatted("Label", [.string("x")]), "Value x")
        XCTAssertEqual(environment.formatted("Ordinary_other", [.string("Ada")]), "Hello Ada")
        XCTAssertNil(environment.formatted("Missing_other", [.int(1)]))
    }

    func testAKeyWithItsOwnSentenceIsNotReplacedByAPluralForm() throws {
        let environment = try Environment(nil)
        environment.strings = [
            "Features": "%1$d %2$@ models", "Features_other": "%d unique models",
            "Boosts": "Give boosts?", "Boosts_one": "%d boost", "Boosts_other": "%d boosts",
            "Votes": "Votes: %d", "Votes_countable": "%d votes",
        ]
        let source = """
        VStack {
            Text(l10n("Features", 4, "primary"))
            Text(l10n("Features_other", 4))
            Text(l10n("Boosts", 1))
            Text(l10nPlural("Boosts", 1))
            Text(l10nPlural("Boosts", 2))
            Text(l10n("Votes", 3))
        }
        """
        let runtime = LoomRuntime(document: try LoomCompiler.compile(source), environment: environment)
        _ = runtime.flush()
        XCTAssertEqual(runtime.root.children.map(\.style.text), ["4 primary models", "4 unique models", "Give boosts?", "1 boost", "2 boosts", "Votes: 3"])
    }

    func testLocalizedStringsWithWindowsLineEndings() throws {
        let lines = [#""First" = "One\nTwo";"#, #""Last" = "東京";"#]
        let expected = ["First": "One\nTwo", "Last": "東京"]
        for ending in ["\n", "\r\n"] {
            let text = lines.joined(separator: ending)
            XCTAssertEqual(try Environment.parse(text), expected)
            XCTAssertEqual(try Environment.parse(text + ending), expected)
        }
        XCTAssertThrowsError(try Environment.parse(lines.joined(separator: "\r\n\"invalid\"\r\n")))
    }

    func testIndentedRecordsKeepWhitespaceInsideQuotes() throws {
        let lines = ["  // Section", "  \"Greeting\" = \" Привет \";  ", "\t\"Empty\" = \"\";\t"]
        for ending in ["\n", "\r\n"] {
            XCTAssertEqual(try Environment.parse(lines.joined(separator: ending)), ["Greeting": " Привет ", "Empty": ""])
        }
    }

    func testValuesMayBeginWithACombiningMark() throws {
        let strings = try Environment.parse("\"Marks\" = \"\u{301}\u{200d}a\";\n\"\u{94d}Key\" = \"b\u{600}\";\n\u{a0}\"Spaces\" = \"c\";\u{3000}\n")
        XCTAssertEqual(strings, ["Marks": "\u{301}\u{200d}a", "\u{94d}Key": "b\u{600}", "Spaces": "c"])
    }

    func testCarriageReturnsBelongToTheirLineOnlyBeforeANewline() throws {
        XCTAssertEqual(try Environment.parse("\r\n\r\n\"A\" = \"1\rx\";\r\n\n\"B\" = \" = \";\r\n\"A\" = \"2\\\\n\";"), ["A": "2\\n", "B": " = "])
        for text in ["\"A\" = \"1\";\r", "\"A\" = \"1\";\r\r\n", "\"A\" = \"1\"\r\n;", "\"A\"=\"1\";", "\"A\" = \"1\" ;", "\"", "\";", "\"A\" = \";"] {
            XCTAssertThrowsError(try Environment.parse("\"First\" = \"1\";\n" + text), text) { XCTAssertTrue("\($0)".hasPrefix("bad string line: \""), "\($0)") }
        }
    }

    func testAFileIsReadOnceUntilItChanges() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let files = ["en", "de"].map { folder.appendingPathComponent($0 + ".strings") }, link = folder.appendingPathComponent("link.strings")
        func write(_ text: String, to file: URL, at seconds: Double) throws {
            try Data("\"Title\" = \"\(text)\";".utf8).write(to: file)
            try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: seconds)], ofItemAtPath: file.path)
        }
        func titles(_ files: [URL]) throws -> [String?] { try files.map { try Environment($0).strings["Title"] } }
        try write("Title", to: files[0], at: 1000)
        try write("Titel", to: files[1], at: 1000)
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: files[0])

        let before = StringsFiles.readings
        for _ in 0..<3 { XCTAssertEqual(try titles(files + [link]), ["Title", "Titel", "Title"]) }
        XCTAssertEqual(StringsFiles.readings - before, 3)
        let own = try Environment(files[0])
        own.strings["Title"] = "Own"
        XCTAssertEqual(try titles(files), ["Title", "Titel"])

        try write("Later", to: files[0], at: 2000)
        XCTAssertEqual(try titles(files + [link]), ["Later", "Titel", "Later"])
        try write("Longer title", to: files[0], at: 2000)
        XCTAssertEqual(try titles(files + [link]), ["Longer title", "Titel", "Longer title"])
        XCTAssertEqual(StringsFiles.readings - before, 7)
        try FileManager.default.removeItem(at: files[0])
        XCTAssertThrowsError(try Environment(files[0]))
    }

    func testOnlyAFewFilesAreKept() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let files = (0...StringsFiles.limit).map { folder.appendingPathComponent("\($0).strings") }, before = StringsFiles.readings
        for file in files {
            try Data("\"Name\" = \"\(file.lastPathComponent)\";".utf8).write(to: file)
            XCTAssertEqual(try Environment(file).strings["Name"], file.lastPathComponent)
        }
        _ = try Environment(files[StringsFiles.limit])
        XCTAssertEqual(StringsFiles.readings - before, files.count)
        XCTAssertEqual(try Environment(files[0]).strings["Name"], "0.strings")
        XCTAssertEqual(StringsFiles.readings - before, files.count + 1)
    }

    func testAFileInUTF16ReadsLikeOneInUTF8() throws {
        let file = temporaryFile(".strings")
        let text = "/* Chats */\r\n\"Greeting\" = \"Привет 👋\";\r\n\"Files_other\" = \"%d files\";\r\n"
        let little = Data([0xFF, 0xFE]) + (try XCTUnwrap(text.data(using: .utf16LittleEndian)))
        let big = Data([0xFE, 0xFF]) + (try XCTUnwrap(text.data(using: .utf16BigEndian)))
        for data in [Data(text.utf8), little, big] {
            try data.write(to: file)
            XCTAssertEqual(try Environment(file).strings, ["Greeting": "Привет 👋", "Files_other": "%d files"])
        }
        try Data([0xC3, 0x28]).write(to: file)
        XCTAssertThrowsError(try Environment(file)) {
            XCTAssertEqual("\($0)", "\(file.lastPathComponent) is neither UTF-8 nor UTF-16 text")
        }
    }

    func testMissingClosingQuoteDoesNotTruncateTheValue() {
        for line in [#""Name" = "Alice;"#, #""Empty" = ";"#, #"  "Name" = "Alice;"#] {
            XCTAssertThrowsError(try Environment.parse(line), line)
        }
    }

    func testEscapedBackslashesDoNotBecomeNewlines() throws {
        let lines = [
            #""Directory" = "C:\\new";"#,
            #""\\name" = "say \"hello\"\nagain";"#,
            #""Unknown" = "\q";"#,
            #""Ending" = "C:\\";"#,
            #""Single" = "C:\";"#,
            #""Unicode" = "\\n東京";"#,
        ]
        let expected = [
            "Directory": #"C:\new"#,
            #"\name"#: "say \"hello\"\nagain",
            "Unknown": #"\q"#,
            "Ending": "C:\\",
            "Single": "C:\\",
            "Unicode": #"\n東京"#,
        ]
        for ending in ["\n", "\r\n"] {
            let text = lines.joined(separator: ending)
            XCTAssertEqual(try Environment.parse(text), expected)
            XCTAssertEqual(try Environment.parse(text + ending), expected)
        }
    }

    func testNumberedBracesTakeTheirArgument() throws {
        let environment = try Environment(nil)
        environment.strings = ["Reply": "{0} replied to {1}", "Range": "{0}-{1} of %@", "Text": "{2} {x} {} {0", "Files_one": "{0} file in {1}", "Files_other": "{0} files in {1}"]
        XCTAssertEqual(environment.formatted("Reply", [.string("Ada"), .string("{0}")]), "Ada replied to {0}")
        XCTAssertEqual(environment.formatted("Range", [.int(1), .int(9)]), "1-9 of 1")
        XCTAssertEqual(environment.formatted("Text", [.string("a"), .string("b")]), "{2} {x} {} {0")
        XCTAssertEqual(environment.formatted("Files_other", [.int(1), .string("Docs")]), "1 file in Docs")
        XCTAssertEqual(environment.formatted("Files_other", [.int(3), .string("Docs")]), "3 files in Docs")
    }

    func testPlainPercentSignsStayAndLongIntegersAreFilled() throws {
        let environment = try Environment(nil)
        environment.strings = ["Used": "100% of %@", "Left": "%lld%% of %2$@"]
        XCTAssertEqual(environment.formatted("Used", [.string("disk")]), "100% of disk")
        XCTAssertEqual(environment.formatted("Left", [.int(5), .string("disk")]), "5% of disk")
    }
}
