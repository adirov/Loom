import LoomCore
import XCTest
@testable import LoomCompiler

final class CompletionCacheTests: XCTestCase {
    func testShortSignaturesKeepTheComponentLabelsAndViewHints() {
        let data = LoomCompletionData(prelude: "component ToggleRow(title: string, on: bool = false) { Text(title) }")
        for (source, expected) in [("ToggleRow(", "ToggleRow(title: on:)"), ("Image(", "Image(\"name\")")] {
            XCTAssertEqual(LoomCompletion.signature(source, cursor: source.utf16.count, data: data), expected)
        }
        XCTAssertNil(LoomCompletion.signature("Text(1) ", cursor: 8, data: data))
    }

    func testChangingPermissionsAndHostVocabularyRefreshesCompletions() {
        let session = LoomCompletionSession()
        defer { withExtendedLifetime(session) {} }
        let library = LoomLibrary(name: "desk", summary: "", functions: [
            LoomFunction("status", access: .user, permission: "read", summary: "Status")
        ])
        var data = LoomCompletionData(images: ["page"], libraries: [library], trust: .user, grantedPermissions: [])
        func labels(_ source: String) -> [String] {
            LoomCompletion.complete(source, cursor: source.utf16.count, data: data).items.map(\.label)
        }
        let call = "import desk\nText(str(desk.st"
        XCTAssertFalse(labels(call).contains("status"))
        data.grantedPermissions = ["read"]
        XCTAssertTrue(labels(call).contains("status"))
        data.grantedPermissions = []
        XCTAssertFalse(labels(call).contains("status"))
        XCTAssertEqual(labels("Image(\"pa"), ["page"])
        data.images = ["paper"]
        XCTAssertEqual(labels("Image(\"pa"), ["paper"])
        data.pluginExtensionPoints = [LoomDocEntry(name: "panel", category: "Panels", kind: .string, signature: "panel", summary: "Open a panel")]
        XCTAssertEqual(labels("context.point == \"pa"), ["panel"])
        data.pluginExtensionPoints = []
        XCTAssertEqual(labels("context.point == \"pa"), [])
    }

    func testSignatureHelpTracksDeclarationsAcrossEdits() throws {
        var data = LoomCompletionData()
        data.enableDocumentSymbolCaching()
        let call = "Text(\"new"
        let builtin = try XCTUnwrap(LoomCompletion.signatureHelp(call, cursor: call.utf16.count, data: data))
        let helper = "func /* note */ Text(label) = label\n"
        let component = "component\r\nText(caption) { Spacer() }\n"
        for (prefix, name) in [(helper, "label"), (helper + component, "caption"), (component, "caption")] {
            let source = prefix + call
            let help = try XCTUnwrap(LoomCompletion.signatureHelp(source, cursor: source.utf16.count, data: data))
            XCTAssertEqual(help.parameters.first?.name, name)
            XCTAssertEqual(help.activeParameter, 0)
            XCTAssertEqual(LoomCompletion.signatureHelp(call, cursor: call.utf16.count, data: data), builtin)
        }
    }

    func testCompletionInitialsKeepWordBreaksAndWholeCharacters() {
        let cases = [
            ("", ""),
            ("__Chat..Preview--Title_", "cpt"),
            ("URLRequest.image2D_Light-mode", "uilm"),
            ("userID9Next.File_name", "uifn"),
            ("9Patch.+Badge", "9+"),
            ("HTTPServer.fooBARBaz", "hfb"),
            ("plain.E\u{301}cran-Язык", "pe\u{301}я"),
            ("Chat.👩🏽‍💻-Title", "c👩🏽‍💻t"),
            ("Row.\r\nNext", "r\r\n")
        ]
        for (name, expected) in cases {
            let label = LoomCompletionIndex.SearchLabel(name)
            XCTAssertEqual(Array(label.initials.utf8), Array(expected.utf8), name)
        }
    }

    func testLocalizationInitialsKeepRankAndInsertionOrder() {
        let names = ["a_scpt_tail", "Settings.ChatPreview.Title", "SCPTBranch", "SCPT", "Settings_chat-Preview.Title", "scpt_extra"]
        let data = LoomCompletionData(localizationKeys: names)
        let source = "l10n(\"scpt"
        let completion = LoomCompletion.complete(source, cursor: source.utf16.count, data: data)
        XCTAssertEqual(completion.range, NSRange(location: 6, length: 4))
        XCTAssertEqual(completion.items.map(\.label), [names[3], names[5], names[2], names[1], names[4], names[0]])
        XCTAssertTrue(completion.items.allSatisfy { $0.insert == $0.label && $0.doc?.name == $0.label })
    }

    func testCompletionSymbolCacheUsesExactSourcePositionsAndRefreshesAfterEdits() throws {
        let session = LoomCompletionSession()
        let uncached = LoomCompletionData()
        var cached = LoomCompletionData()
        cached.enableDocumentSymbolCaching()

        func stateEntry(_ source: String, data: LoomCompletionData) throws -> LoomDocEntry {
            let entries = LoomCompletion.browserSections(source: source, data: data, query: "picked").flatMap(\.items)
            return try XCTUnwrap(entries.first { $0.name == "picked" && $0.kind == .state })
        }

        let suffix = "\r\nstate picked: int = 0\r\nText(picked)"
        let composed = "// Café 👩🏽‍💻" + suffix
        let decomposed = "// Cafe\u{301} 👩🏽‍💻" + suffix
        XCTAssertEqual(composed, decomposed)

        let original = try stateEntry(composed, data: cached)
        XCTAssertEqual(try stateEntry(composed, data: cached), original)
        let fresh = try stateEntry(decomposed, data: uncached)
        XCTAssertNotEqual(fresh.sourceLocation, original.sourceLocation)
        XCTAssertEqual(try stateEntry(decomposed, data: cached), fresh)

        let edited = decomposed.replacingOccurrences(of: "int = 0", with: "string = \"sample\"")
        let updated = try stateEntry(edited, data: cached)
        XCTAssertEqual(updated, try stateEntry(edited, data: uncached))
        XCTAssertEqual(updated.signature, "state picked: string")
        withExtendedLifetime(session) {}
    }

    func testCompletionRespectsBlockCommentsAndRawStrings() {
        let data = LoomCompletionData()
        let blockInline = "/* VSt"
        XCTAssertTrue(LoomCompletion.complete(blockInline, cursor: blockInline.utf16.count, data: data).items.isEmpty)
        let blockMultiline = "/*\nVSt"
        XCTAssertTrue(LoomCompletion.complete(blockMultiline, cursor: blockMultiline.utf16.count, data: data).items.isEmpty)
        let afterBlockWithQuote = "/* \" */ VSt"
        let afterBlockItems = LoomCompletion.complete(afterBlockWithQuote, cursor: afterBlockWithQuote.utf16.count, data: data).items
        XCTAssertTrue(afterBlockItems.contains { $0.label == "VStack" })
        let lineCommentAfterBlockQuote = "/* \" */ // VSt"
        XCTAssertTrue(LoomCompletion.complete(lineCommentAfterBlockQuote, cursor: lineCommentAfterBlockQuote.utf16.count, data: data).items.isEmpty)
        let insideRawString = "Text(\"\"\"\nVSt"
        XCTAssertTrue(LoomCompletion.isInString(insideRawString, at: insideRawString.utf16.count))
        XCTAssertTrue(LoomCompletion.complete(insideRawString, cursor: insideRawString.utf16.count, data: data).items.isEmpty)
        let afterRawString = "Text(\"\"\"\n\"\"\" )\nVSt"
        XCTAssertTrue(LoomCompletion.complete(afterRawString, cursor: afterRawString.utf16.count, data: data).items.contains { $0.label == "VStack" })
    }

    func testTheCursorIsFoundInTextOfEveryWidth() {
        let data = LoomCompletionData()
        for word in ["a", "é", "e\u{301}", "Привет", "你好", "👩🏽‍💻", "\\\"", "\\👩🏽‍💻"] {
            let comment = "/* \(word) VStack \" */", call = " Text(", string = "\"\(word)", rest = "\")\r\nVSt"
            let source = comment + call + string + rest
            let opened = comment.utf16.count + call.utf16.count
            for cursor in 0...source.utf16.count {
                XCTAssertEqual(LoomCompletion.isInString(source, at: cursor), cursor > opened && cursor <= opened + string.utf16.count, "\(word) \(cursor)")
            }
            XCTAssertNil(LoomCompletion.documentation(source, at: word.utf16.count + 6, data: data))
            XCTAssertNotNil(LoomCompletion.documentation(source + "ack", at: source.utf16.count, data: data))
            XCTAssertTrue(LoomCompletion.complete(source, cursor: comment.utf16.count - 2, data: data).items.isEmpty)
            XCTAssertTrue(LoomCompletion.complete(source, cursor: source.utf16.count, data: data).items.contains { $0.label == "VStack" })
        }
    }

    func testAStringGoesOnAfterItsInterpolation() {
        for (source, inString) in [(#"Text("a \(f("#, false), (#"Text("a \(f(b)"#, false), (#"Text("a \(f(b))"#, true), (#"Text("a \(f("b")) c"#, true), (#"Text("a \(f(b)) c")"#, false)] {
            XCTAssertEqual(LoomCompletion.isInString(source, at: source.utf16.count), inString, source)
        }
    }

    func testAPreludeThatOnlyLooksTheSameIsReadAgain() {
        let session = LoomCompletionSession()
        for name in ["Caf\u{e9}", "Cafe\u{301}", "Caf\u{e9}"] {
            let data = LoomCompletionData(prelude: "component \(name)() { Text(\"a\") }")
            let labels = LoomCompletion.complete("Caf", cursor: 3, data: data).items.map { Array($0.label.utf8) }
            XCTAssertTrue(labels.contains(Array(name.utf8)), name)
        }
        withExtendedLifetime(session) {}
    }

    func testCompletionWorksBelowAnUnclosedString() {
        let data = LoomCompletionData()
        for unclosed in [#"Text("Hello)"#, #"Text("Hello \(name)"#, #"Text("Hello \(name")"#] {
            for ending in ["\n", "\r\n"] {
                let source = "VStack {" + ending + unclosed + ending + "VSt"
                let items = LoomCompletion.complete(source, cursor: source.utf16.count, data: data).items
                XCTAssertTrue(items.contains { $0.label == "VStack" }, source)
                XCTAssertFalse(LoomCompletion.isInString(source, at: source.utf16.count), source)
            }
        }
        let typing = "Text(\"Hello\nText(\"VSt"
        XCTAssertTrue(LoomCompletion.isInString(typing, at: typing.utf16.count))
        let escaped = "Text(\"Hello\\\nVSt"
        XCTAssertFalse(LoomCompletion.isInString(escaped, at: escaped.utf16.count))
    }
}
