import Foundation
import LoomCompiler
import LoomCore
@testable import LoomTools
import LoomUI
import XCTest

final class PortableDeveloperCommandsTests: XCTestCase {
    func testHelpListsGraphDiffFindAndAST() {
        let result = LoomPortableCommandLine.run(["loomc", "help"])
        XCTAssertEqual(result.exitCode, 0)
        for command in ["check", "graph", "diff", "find", "ast"] {
            XCTAssertTrue(result.stdout.contains("loomc \(command) "), result.stdout)
        }
    }

    func testGraphInspectsScreenEdgesReverseUsersPaginationAndErrors() throws {
        let repo = try temporaryFolder()
        let shopManifest = """
        {"name": "shop", "summary": "Shop helpers", "functions": [
          {"name": "shop.items", "parameters": [], "optional": 0, "kind": "source", "access": "public", "summary": "Items"},
          {"name": "shop.buy", "parameters": ["id"], "optional": 0, "kind": "action", "access": "public", "summary": "Buy"}
        ]}
        """
        _ = try write("shop.json", shopManifest, in: repo)
        _ = try write("prelude.loom", "component PriceTag(label) { Text(label) }\ncomponent ContractCard(label) { Text(label) }\n", in: repo)

        let alphaSource = """
        import shop
        state count = 0
        state items = [] from shop.items()
        on reset() { count = 0 }
        VStack {
            PriceTag(label: "Tea")
            ContractCard(label: "Featured")
            Button("Buy") {
                count = count + 1
                shop.buy("tea")
            }
        }
        """
        let betaSource = """
        import shop
        VStack {
            PriceTag(label: "Coffee")
            Button("Order") { shop.buy("coffee") }
        }
        """
        _ = try write("packages/Shop/Sources/Shop/Loom/alpha.loom", alphaSource, in: repo)
        _ = try write("packages/Shop/Sources/Shop/Loom/beta.loom", betaSource, in: repo)
        _ = try write("packages/Shop/Sources/Shop/Loom/broken.loom", "VStack { Text( }\n", in: repo)

        var host = LoomHostProfile.engine
        host.contractNames = ["ContractCard"]
        let common = ["--repo", repo.path, "--prelude", "prelude.loom", "--library", "shop.json"]

        let screenResult = LoomPortableCommandLine.run(["loomc", "graph", "alpha", "--json"] + common, host: host, currentDirectory: repo)
        XCTAssertEqual(screenResult.exitCode, 0, screenResult.stdout + screenResult.stderr)
        let screenPayload = try parseJSON(screenResult.stdout)
        XCTAssertEqual(screenPayload["ok"] as? Bool, true)
        XCTAssertEqual(screenPayload["screen"] as? String, "alpha")
        XCTAssertEqual(screenPayload["symbols"] as? Bool, true)
        XCTAssertEqual(screenPayload["components"] as? [String], ["ContractCard", "PriceTag"])
        XCTAssertEqual(screenPayload["contracts"] as? [String], ["ContractCard"])
        XCTAssertEqual(screenPayload["sources"] as? [String], ["shop.items"])
        XCTAssertEqual(screenPayload["actions"] as? [String], ["shop.buy"])
        XCTAssertEqual(screenPayload["writes"] as? [String], ["count"])
        XCTAssertEqual(screenPayload["state"] as? [String], ["count", "items"])
        XCTAssertEqual(screenPayload["libraries"] as? [String], ["shop"])
        XCTAssertEqual(screenPayload["handlers"] as? [String], ["reset"])

        let reverseResult = LoomPortableCommandLine.run(["loomc", "graph", "PriceTag"] + common, host: host, currentDirectory: repo)
        XCTAssertEqual(reverseResult.exitCode, 0, reverseResult.stdout + reverseResult.stderr)
        let reversePayload = try parseJSON(reverseResult.stdout)
        XCTAssertEqual(reversePayload["query"] as? String, "PriceTag")
        XCTAssertEqual(reversePayload["scanned"] as? Int, 3)
        XCTAssertEqual(reversePayload["errors"] as? Int, 1)
        XCTAssertEqual(reversePayload["unavailable"] as? [String], ["broken"])
        let users = try XCTUnwrap(reversePayload["users"] as? [[String: Any]])
        XCTAssertEqual(users.compactMap { $0["screen"] as? String }, ["alpha", "beta"])
        XCTAssertEqual(users.first?["edges"] as? [String], ["components"])

        let paged = LoomPortableCommandLine.run(["loomc", "graph", "shop.buy", "--offset", "0", "--limit", "1", "--json"] + common, host: host, currentDirectory: repo)
        XCTAssertEqual(paged.exitCode, 0, paged.stdout + paged.stderr)
        let pagedPayload = try parseJSON(paged.stdout)
        XCTAssertEqual((pagedPayload["users"] as? [[String: Any]])?.count, 1)
        XCTAssertEqual(pagedPayload["next"] as? Int, 1)

        for option in ["--limit", "--offset"] {
            for value in ["1.5", String(Int.max) + "0"] {
                let bad = LoomPortableCommandLine.run(["loomc", "graph", "PriceTag", option, value, "--json"] + common, host: host, currentDirectory: repo)
                XCTAssertEqual(bad.exitCode, 1)
                let errorPayload = try parseJSON(bad.stdout)
                XCTAssertEqual(errorPayload["ok"] as? Bool, false)
                XCTAssertEqual(errorPayload["error"] as? String, "\(option) takes an integer")
            }
        }

        let negativeOffset = LoomPortableCommandLine.run(["loomc", "graph", "PriceTag", "--offset", "-1"] + common, host: host, currentDirectory: repo)
        XCTAssertEqual(negativeOffset.exitCode, 1)
        XCTAssertTrue(negativeOffset.stderr.contains("nonnegative offset"), negativeOffset.stderr)

        let noRepo = LoomPortableCommandLine.run(["loomc", "graph", "PriceTag"], host: host, currentDirectory: repo)
        XCTAssertEqual(noRepo.exitCode, 1)
        XCTAssertTrue(noRepo.stderr.contains("A project root is required"), noRepo.stderr)
    }

    func testGraphPagesAreTheSameWithAnyNumberOfWorkers() throws {
        let screens = (100..<240).map { "screen\($0)" }
        let sources = Dictionary(uniqueKeysWithValues: screens.enumerated().map { index, id in
            (id, index % 7 == 0 ? "VStack { Text( }" : index % 3 == 0 ? "component Tag(label) { Text(label) }\nTag(label: \"a\")" : "Text(\"b\")")
        })
        func pages(workers: Int, limit: Int) throws -> [String] {
            var offset = 0, texts: [String] = []
            while true {
                let page = try LoomProjectGraph.slice("Tag", screens: screens.shuffled(), contracts: [], offset: offset, limit: limit, batch: 90, workers: workers) { id in
                    try LoomCompiler.compile(sources[id] ?? "")
                }
                texts.append(String(decoding: try JSONSerialization.data(withJSONObject: page, options: [.sortedKeys]), as: UTF8.self))
                guard let next = page["next"] as? Int else { return texts }
                offset = next
            }
        }
        for limit in [1, 5, 200] {
            let expected = try pages(workers: 1, limit: limit)
            XCTAssertGreaterThan(expected.count, 1)
            for workers in [2, 6] { XCTAssertEqual(try pages(workers: workers, limit: limit), expected) }
        }
        XCTAssertThrowsError(try LoomProjectGraph.slice("Tag", screens: screens, contracts: [], offset: -1, limit: 1, batch: 1, workers: 6) { _ in throw LoomToolError("unused") })
        let past = try LoomProjectGraph.slice("Tag", screens: screens, contracts: [], offset: 500, limit: 1, batch: 1, workers: 6) { _ in throw LoomToolError("unused") }
        XCTAssertEqual(past["scanned"] as? Int, 0)
    }

    func testDiffComparesRawAndWrappedTreesWithTolerancesAndValidation() throws {
        let folder = try temporaryFolder()
        _ = try write("before.json", ##"[{"id":"title","kind":"text","frame":[0,0,80,20],"text":"Old","style":{"foreground":"#101010"}}]"##, in: folder)
        _ = try write("after.json", ##"{"elements":[{"id":"title","kind":"text","frame":[0.5,0,80,20],"text":"Old","style":{"foreground":"#121010"}}]}"##, in: folder)
        _ = try write("changed.json", ##"[{"id":"title","kind":"text","frame":[5,0,90,20],"text":"New","style":{"foreground":"#FF0000"}}]"##, in: folder)
        _ = try write("invalid.json", #"{"notTrees":123}"#, in: folder)

        let tight = LoomPortableCommandLine.run(["loomc", "diff", "before.json", "after.json", "--json"], currentDirectory: folder)
        XCTAssertEqual(tight.exitCode, 0, tight.stdout + tight.stderr)
        let tightPayload = try parseJSON(tight.stdout)
        XCTAssertEqual(tightPayload["ok"] as? Bool, true)
        XCTAssertEqual((tightPayload["changes"] as? [[String: Any]])?.count, 1)

        let tolerant = LoomPortableCommandLine.run(["loomc", "diff", "before.json", "after.json", "--points", "0.5", "--color", "2", "--json"], currentDirectory: folder)
        XCTAssertEqual(tolerant.exitCode, 0, tolerant.stdout + tolerant.stderr)
        let tolerantPayload = try parseJSON(tolerant.stdout)
        XCTAssertEqual((tolerantPayload["changes"] as? [[String: Any]])?.count, 0)

        let plain = LoomPortableCommandLine.run(["loomc", "diff", "before.json", "changed.json"], currentDirectory: folder)
        XCTAssertEqual(plain.exitCode, 0, plain.stdout + plain.stderr)
        let rawArray = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(plain.stdout.utf8)) as? [[String: Any]])
        XCTAssertEqual(rawArray.count, 1)
        XCTAssertEqual(rawArray[0]["element"] as? String, "title")

        for value in ["nan", "inf", "-1", "abc"] {
            let bad = LoomPortableCommandLine.run(["loomc", "diff", "before.json", "after.json", "--points", value], currentDirectory: folder)
            XCTAssertEqual(bad.exitCode, 1)
            XCTAssertTrue(bad.stderr.contains("--points"), bad.stderr)
        }
        for value in ["-1", "0.5"] {
            let bad = LoomPortableCommandLine.run(["loomc", "diff", "before.json", "after.json", "--color", value], currentDirectory: folder)
            XCTAssertEqual(bad.exitCode, 1)
            XCTAssertTrue(bad.stderr.contains("--color"), bad.stderr)
        }
        let nonTree = LoomPortableCommandLine.run(["loomc", "diff", "invalid.json", "after.json"], currentDirectory: folder)
        XCTAssertEqual(nonTree.exitCode, 1)
        XCTAssertTrue(nonTree.stderr.contains("Expected an element tree"), nonTree.stderr)
    }

    func testStringSearchKeepsRankLengthAndKeyOrder() {
        let table = ["CHAT": "root", "chat.b": "second", "chat.a": "first",
                     "zchat": "inside", "a": "Chat", "b": "CHAT", "x": "none"]
        let keys = ["CHAT", "chat.a", "chat.b", "zchat", "a", "b"]
        let values = ["root", "first", "second", "inside", "Chat", "CHAT"]
        for limit in [Int.min, -1, 0, 1, 2, 3, 4, 5, 6, 7, Int.max] {
            let hits = LoomPortableFind.matchingStrings("cHaT", in: table, limit: limit)
            XCTAssertEqual(hits.map(\.key), Array(keys.prefix(max(0, limit))))
            XCTAssertEqual(hits.map(\.value), Array(values.prefix(max(0, limit))))
        }
        XCTAssertTrue(LoomPortableFind.matchingStrings(" ... ", in: table).isEmpty)
    }

    func testStringSearchKeepsUnicodeAndSplitWordMatches() {
        let table = ["É.chat": "first", "x.chat.e\u{301}": "second", "a": "é chat", "é": "Chat", "chat": "missing"]
        let hits = LoomPortableFind.matchingStrings("e\u{301}.CHAT", in: table, limit: 4)
        XCTAssertEqual(hits.map(\.key), ["É.chat", "x.chat.e\u{301}", "a", "é"])
        XCTAssertEqual(hits.map(\.value), ["first", "second", "é chat", "Chat"])
        XCTAssertEqual(LoomPortableFind.matchingStrings("É.Chat", in: table, limit: 2).map(\.key), ["É.chat", "x.chat.e\u{301}"])
    }

    func testFindLocatesLocalizedScreensHostAndLibraryReferences() throws {
        let repo = try temporaryFolder()
        let pkg = "packages/Sample/Sources/Sample"
        let screenSource = "import sample\nText(l10n(\"Sample.Title\"))\n"
        for name in ["alpha", "beta", "gamma", "delta"] {
            _ = try write("\(pkg)/Loom/\(name).loom", screenSource, in: repo)
        }
        _ = try write("\(pkg)/Local.swift", #"let id = "alpha"; bridge.implement("sample.load")"#, in: repo)
        _ = try write("App/A.swift", #"let ids = ["alpha", "beta", "gamma", "delta"]"#, in: repo)
        _ = try write("App/NonASCII.swift", #"let label = "Привет"; let id = "beta""#, in: repo)
        _ = try write("App/SampleLoomLibrary.swift", #"let fn = "sample.load""#, in: repo)
        try Data([0xFF]).write(to: repo.appendingPathComponent("App/Unreadable.swift"))
        _ = try write("Host/en.lproj/Localizable.strings", #""Sample.Title" = "Shared heading";"#, in: repo)

        let host = LoomHostProfile.engine.with(
            tooling: LoomHostTooling(stringsPath: "Host/en.lproj/Localizable.strings", hostSourceDirectories: ["App"])
        )

        let found = LoomPortableCommandLine.run(["loomc", "find", "Shared", "heading", "--repo", repo.path, "--json"], host: host, currentDirectory: repo)
        XCTAssertEqual(found.exitCode, 0, found.stdout + found.stderr)
        let payload = try parseJSON(found.stdout)
        XCTAssertEqual(payload["ok"] as? Bool, true)
        let matches = try XCTUnwrap(payload["matches"] as? [[String: Any]])
        XCTAssertEqual(matches.count, 1)
        XCTAssertEqual(matches[0]["key"] as? String, "Sample.Title")
        let screens = try XCTUnwrap(matches[0]["screens"] as? [[String: Any]])
        XCTAssertEqual(screens.compactMap { $0["id"] as? String }, ["alpha", "beta", "delta", "gamma"])
        XCTAssertEqual(screens[0]["file"] as? String, "\(pkg)/Loom/alpha.loom")
        XCTAssertEqual(screens[0]["hosts"] as? [String], ["\(pkg)/Local.swift", "App/A.swift"])
        XCTAssertEqual(screens[0]["libraries"] as? [String], ["\(pkg)/Local.swift", "App/SampleLoomLibrary.swift"])
        XCTAssertEqual(screens[0]["imports"] as? [String], ["sample"])
        XCTAssertEqual(screens[1]["hosts"] as? [String], ["App/A.swift", "App/NonASCII.swift"])

        let plain = LoomPortableCommandLine.run(["loomc", "find", "Shared heading", "--repo", repo.path], host: host, currentDirectory: repo)
        XCTAssertEqual(plain.exitCode, 0, plain.stdout + plain.stderr)
        XCTAssertTrue(plain.stdout.contains("Sample.Title — Shared heading"), plain.stdout)
        XCTAssertTrue(plain.stdout.contains("  \(pkg)/Loom/alpha.loom"), plain.stdout)

        let miss = LoomPortableCommandLine.run(["loomc", "find", "Unmatched title", "--repo", repo.path], host: host, currentDirectory: repo)
        XCTAssertEqual(miss.exitCode, 1)
        XCTAssertEqual(miss.stdout, "No localization matches\n")

        let noRepo = LoomPortableCommandLine.run(["loomc", "find", "Shared heading"], host: host, currentDirectory: repo)
        XCTAssertEqual(noRepo.exitCode, 1)
        XCTAssertTrue(noRepo.stderr.contains("requires visible text and a repository"), noRepo.stderr)
    }

    func testFindListsTheScreensOfPluralTexts() throws {
        let repo = try temporaryFolder()
        let folder = "packages/Sample/Sources/Sample/Loom"
        _ = try write("\(folder)/plural.loom", "Text(l10nPlural(\"Chat.Members\", 3))\n", in: repo)
        _ = try write("\(folder)/spaced.loom", "Text(\"\\(l10nPlural( \"Chat.Members\", 3)) online\")\n", in: repo)
        _ = try write("\(folder)/full.loom", "Text(l10nPlural(\"Chat.Members_other\", 3))\n", in: repo)
        _ = try write("\(folder)/title.loom", "Text(l10n(\"Chat.Members\"))\n", in: repo)
        _ = try write("\(folder)/longer.loom", "Text(l10nPlural(\"Chat.MembersOnline\", 3))\n", in: repo)
        _ = try write("en.lproj/Localizable.strings", "\"Chat.Members_one\" = \"%d member\";\n\"Chat.Members_other\" = \"%d members\";\n", in: repo)
        let host = LoomHostProfile.engine.with(tooling: LoomHostTooling(stringsPath: "en.lproj/Localizable.strings", hostSourceDirectories: []))

        let found = LoomPortableCommandLine.run(["loomc", "find", "member", "--repo", repo.path, "--json"], host: host, currentDirectory: repo)
        XCTAssertEqual(found.exitCode, 0, found.stdout + found.stderr)
        let matches = try XCTUnwrap(parseJSON(found.stdout)["matches"] as? [[String: Any]])
        let screens = Dictionary(uniqueKeysWithValues: matches.map { match in
            (match["key"] as? String ?? "", (match["screens"] as? [[String: Any]] ?? []).compactMap { $0["id"] as? String })
        })
        XCTAssertEqual(screens, ["Chat.Members_one": ["plural", "spaced"], "Chat.Members_other": ["full", "plural", "spaced"]])
    }

    func testASTEditsCompilesWritesOutputAndRejectsInvalidOperations() throws {
        let folder = try temporaryFolder()
        let original = "VStack {\n    Text(\"Hello\").id(\"title\")\n}\n"
        let screen = try write("card.loom", original, in: folder)
        _ = try write("other.loom", "Text(\"Other\")\n", in: folder)

        let dryRun = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"addModifier","element":"title","value":"padding(8)"}]"#, "--json"],
            currentDirectory: folder
        )
        XCTAssertEqual(dryRun.exitCode, 0, dryRun.stdout + dryRun.stderr)
        let dryPayload = try parseJSON(dryRun.stdout)
        XCTAssertEqual(dryPayload["ok"] as? Bool, true)
        XCTAssertTrue((dryPayload["diff"] as? String)?.contains("padding(8)") == true)
        XCTAssertTrue((dryPayload["source"] as? String)?.contains(".padding(8)") == true)
        XCTAssertEqual(try String(contentsOf: screen, encoding: .utf8), original)

        let written = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"addModifier","element":"title","value":"padding(12)"}]"#, "--output", "edited.loom"],
            currentDirectory: folder
        )
        XCTAssertEqual(written.exitCode, 0, written.stdout + written.stderr)
        XCTAssertTrue(written.stdout.contains("padding(12)"), written.stdout)
        let editedText = try String(contentsOf: folder.appendingPathComponent("edited.loom"), encoding: .utf8)
        XCTAssertTrue(editedText.contains(".padding(12)"), editedText)

        let overwriteOther = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"addModifier","element":"title","value":"padding(4)"}]"#, "--output", "other.loom"],
            currentDirectory: folder
        )
        XCTAssertEqual(overwriteOther.exitCode, 1)
        XCTAssertTrue(overwriteOther.stderr.contains("Choose a new .loom file or the original screen"), overwriteOther.stderr)

        let nonLoomOut = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"addModifier","element":"title","value":"padding(4)"}]"#, "--output", "out.txt"],
            currentDirectory: folder
        )
        XCTAssertEqual(nonLoomOut.exitCode, 1)
        XCTAssertTrue(nonLoomOut.stderr.contains("Choose a new .loom file or the original screen"), nonLoomOut.stderr)

        let invalidCompile = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"replace","element":"title","value":"MissingView()"}]"#, "--output", "never.loom"],
            currentDirectory: folder
        )
        XCTAssertEqual(invalidCompile.exitCode, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.appendingPathComponent("never.loom").path))

        let restoreRejected = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"restore","element":"title","prior":"Text(\"Hi\")"}]"#],
            currentDirectory: folder
        )
        XCTAssertEqual(restoreRejected.exitCode, 1)
        XCTAssertTrue(restoreRejected.stderr.contains("Invalid structural edit"), restoreRejected.stderr)

        let emptyEdits = LoomPortableCommandLine.run(["loomc", "ast", "card.loom", "[]"], currentDirectory: folder)
        XCTAssertEqual(emptyEdits.exitCode, 1)
        XCTAssertTrue(emptyEdits.stderr.contains("Expected structural operations"), emptyEdits.stderr)

        let inPlace = LoomPortableCommandLine.run(
            ["loomc", "ast", "card.loom", #"[{"op":"addModifier","element":"title","value":"padding(6)"}]"#, "--output", "card.loom"],
            currentDirectory: folder
        )
        XCTAssertEqual(inPlace.exitCode, 0, inPlace.stdout + inPlace.stderr)
        XCTAssertTrue(try String(contentsOf: screen, encoding: .utf8).contains(".padding(6)"))
    }

    func testALongDiffOfWindowsSourcesIsCutAtTheLineLimit() {
        let old = (1 ... 200).map { "Text(\"\($0)\")\r\n" }.joined()
        let new = old.replacingOccurrences(of: "Text", with: "Label")
        let diff = LoomPortableAST.shortDiff(from: old, to: new, name: "screen")
        XCTAssertTrue(diff.hasSuffix("more diff lines"), String(diff.suffix(80)))
        XCTAssertEqual(LoomTextMerge.lines(diff).count, LoomPortableAST.maxDiffLines + 1)
    }
}
