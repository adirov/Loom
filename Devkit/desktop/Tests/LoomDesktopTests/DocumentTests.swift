#if LOOM_CAPTURE
import Foundation
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class DocumentTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: folder)
    }

    private func write(_ file: String, _ contents: String) throws {
        try contents.write(to: folder.appendingPathComponent(file), atomically: true, encoding: .utf8)
    }

    private var recipeFolder: URL? {
        let root = (0..<5).reduce(URL(fileURLWithPath: #filePath)) { folder, _ in folder.deletingLastPathComponent() }
        let recipes = root.appendingPathComponent("Sources/LoomCompiler/Docs/recipes")
        return FileManager.default.fileExists(atPath: recipes.path) ? recipes : nil
    }

    func testModeRejectsConflictingOptions() throws {
        let path = folder.appendingPathComponent("compose.loom")
        let options = try Options(["--test", path.path, "--filter", "send"])
        XCTAssertEqual(options.tests, path)
        XCTAssertEqual(options.filter, "send")
        XCTAssertFalse(options.home)
        XCTAssertThrowsError(try Options(["--test", path.path, "--shot", "out.png"]))
        for option in ["--fixture", "--element"] {
            let flags = option == "--fixture" ? [option] : [option, "caption"]
            for arguments in [flags + ["--test", path.path], ["--test", path.path] + flags] {
                XCTAssertThrowsError(try Options(arguments)) {
                    XCTAssertEqual(String(describing: $0), "--test cannot be combined with \(option)")
                }
            }
        }
        XCTAssertThrowsError(try Options([path.path, "--filter", "send"]))
        XCTAssertThrowsError(try Options(["--test", path.path, path.path]))
        XCTAssertThrowsError(try Options(["--bench", "scene", "--test", path.path]))
    }

    private func runFixtures(_ args: [String] = []) throws -> String {
        let options = try Options(["--test", folder.path] + args)
        return try DesktopDocumentTests.run(folder, options: options).summary
    }

    func testDocumentedExampleAndIsolation() throws {
        try write("compose.loom", """
        state text = ""
        state sending = false
        state saving = false
        VStack(spacing: 8) {
            TextField("Message", text: $text).onTap { emit("send", text) }.id("input")
            Button("Send") { emit("send", text) }.disabled(text == "").busy(sending).id("send")
        }.busy(saving)
        """)
        try write("compose.test.loom", """
        test "send disables when empty" {
            set(text: "")
            expect(element("send").disabled)
            tap("send")
            expectEvent("send", count: 0)
            type("input", "Hello")
            expect(state("text") == "Hello")
            focus("send")
            key("return")
            expectEvent("send", args: ["Hello"])
        }
        test "a busy button or parent blocks the action" {
            set(text: "Ready", sending: true)
            tap("send")
            expectEvent("send", count: 0)
            set(sending: false, saving: true)
            tap("send")
            expectEvent("send", count: 0)
            set(saving: false)
            tap("send")
            expectEvent("send", args: ["Ready"])
        }
        test "separate state" {
            expect(state("text") == "")
            expectEvent("send", count: 0)
            set(text: "new")
            tap("send")
            expectEvent("send", args: ["new"])
        }
        """)
        XCTAssertEqual(try runFixtures(), "3 passed, 0 failed")
        XCTAssertEqual(try runFixtures(["--filter", "send"]), "1 passed, 0 failed")
        for file in ["compose.loom", "compose.test.loom"] {
            let path = folder.appendingPathComponent(file)
            let report = try DesktopDocumentTests.run(path, options: Options(["--test", path.path]))
            XCTAssertEqual(report.passed, 3)
            XCTAssertEqual(report.failed, 0)
        }
    }

    func testVirtualTimeAndLibraryCalls() throws {
        try write("timed.loom", """
        import haptic
        state ticks = 0
        state status = "idle"
        on ready(label) { status = status + label }
        on start() {
            haptic.tap("levelChange")
            after(0.2) { status = status + " timer" }
            every(0.1) { ticks += 1 }
        }
        Text(status)
        """)
        try write("timed.mock.json", """
        {"libraries":{"haptic.tap":{"replies":[
          {"handler":"ready","args":[" late"],"delayMs":480},
          {"handler":"ready","args":[" first"],"delayMs":200}
        ]}}}
        """)
        try write("timed.test.loom", """
        test "timers" {
            handle("start")
            expectCall("haptic.tap", args: ["levelChange"], count: 1)
            expect(ticks == 0)
            advance(199)
            expect(ticks == 1 && status == "idle")
            advance(1)
            expect(ticks == 2 && status == "idle first timer")
            advance(800)
            expect(ticks == 10 && status == "idle first timer late")
        }
        """)
        XCTAssertEqual(try runFixtures(), "1 passed, 0 failed")
    }

    func testMockFormatsSetupAndSelection() throws {
        try write("first.loom", """
        state title = "base"
        Text(title).fillWidth().id("caption")
        """)
        try write("first.mock.json", """
        {"width":330,"scenarios":{"offline":{"state":{"title":"offline"},"direction":"rtl","theme":"dark"}}}
        """)
        try write("first.test.loom", """
        test "direct" { scenario("offline"); expect(title == "offline" && element("caption").frame.width == 330) }
        test "from cli" { expect(title == "offline") }
        """)
        try write("second.loom", """
        state value = 1
        Text("item").fillWidth().id("item")
        """)
        try write("second.mock.loom", """
        scenario "offline" { state(value: 3) }
        """)
        try write("second.test.loom", """
        test "other mock" { fixture("offline"); expect(value == 3 && element("item").frame.width == 400) }
        """)
        XCTAssertEqual(try runFixtures(["--scenario", "offline"]), "3 passed, 0 failed")
        XCTAssertThrowsError(try runFixtures(["--filter", "absent"])) {
            XCTAssertEqual(String(describing: $0), "no tests matched absent")
        }
    }

    func testEachNestedScreenUsesItsOwnLibraryAndMock() throws {
        for name in ["inbox", "archive"] {
            try FileManager.default.createDirectory(at: folder.appendingPathComponent(name), withIntermediateDirectories: false)
            try write("\(name)/chat.libraries.json", """
            {"name":"fixture","summary":"Test","functions":[
                {"name":"fixture.\(name)","parameters":[],"optional":0,"kind":"source","access":"public","summary":"Label"}
            ]}
            """)
            try write("\(name)/chat.loom", """
            import fixture
            state label = "Loading" from fixture.\(name)()
            Text(label).id("label")
            """)
            try write("\(name)/chat.mock.json", """
            {"scenarios":{"offline":{"libraries":{"fixture.\(name)":{"value":"\(name)","publish":[{"value":"Ready","delayMs":10}]}}}}}
            """)
            try write("\(name)/chat.test.loom", """
            test "loads the label" {
                expect(element("label").text == "\(name)")
                expectCall("fixture.\(name)")
                advance(10)
                expect(label == "Ready")
            }
            """)
        }
        XCTAssertEqual(try runFixtures(["--scenario", "offline"]), "2 passed, 0 failed")
    }

    func testFixtureBesideAViewlessModuleCallsItsFunctions() throws {
        try write("math.loom", "func twice(n) = n * 2")
        try write("math.test.loom", #"test "module" { expect(twice(4) == 8) }"#)
        XCTAssertEqual(try runFixtures(), "1 passed, 0 failed")
    }

    func testExplicitPreludeIsUsedInNestedScreen() throws {
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("nested screens"), withIntermediateDirectories: false)
        try write("host prelude.loom", #"component FixtureTitle(text) { Text(text).id("title") }"#)
        try write("nested screens/profile.loom", #"FixtureTitle(text: "Profile")"#)
        try write("nested screens/profile.test.loom", #"test "title" { expect(element("title").text == "Profile") }"#)

        let prelude = folder.appendingPathComponent("host prelude.loom")
        XCTAssertEqual(try runFixtures(["--prelude", prelude.path]), "1 passed, 0 failed")
    }

    func testMenuAndSegmentSelection() throws {
        try write("actions.loom", """
        state selected = 0
        state opened = false
        VStack {
            Segments(titles: ["One", "Two"], binding: $selected).id("tabs")
            Text("menu").onMenu { opened = true }.id("other")
        }
        """)
        try write("actions.test.loom", """
        test "other actions" {
            select("tabs", 1)
            expect(selected == 1)
            menu("other", x: 2, y: 4)
            expect(opened)
        }
        """)
        XCTAssertEqual(try runFixtures(), "1 passed, 0 failed")
    }

    func testAFrameUsesLayoutCoordinatesWhenItsListScrolls() throws {
        try write("links.loom", #"""
        ScrollView {
            List(spacing: 0) {
                for i in range(0, 60) key i {
                    ZStack { Text("Link").frame(width: 100, height: 40).scale(0.5).id("link-\(i)") }
                        .fillWidth().frame(height: 40).sticky(i == 0).id("row-\(i)")
                }
            }
        }.fillWidth().fillHeight().id("scroll")
        """#)
        try write("links.test.loom", """
        test "a scaled row keeps its frame" {
            expect(element("link-2").frame.width == 100 && element("link-2").frame.height == 40)
            scroll(40, id: "scroll")
            expect(element("link-2").visible && element("link-2").frame.y == element("scroll").frame.y + 40)
            expect(element("row-0").visible && element("row-0").frame.y == element("scroll").frame.y)
        }
        """)
        XCTAssertEqual(try runFixtures(), "1 passed, 0 failed")
    }

    func testLazyRowsAndReordering() throws {
        try write("rows.loom", #"""
        import scroll
        state items = []
        state archived = 0
        on jump() { scroll.to("list", "bottom") }
        ScrollView {
            List {
                for it in items key it {
                    Text("Row \(it)").frame(height: 30).fillWidth().id("row-\(it)")
                        .reveal(leading: [["id": "archive", "title": "Archive"]]) { archived = it }
                }.onMove { emit("moved", from, to) }
            }
        }.id("list").grow()
        """#)
        try write("rows.mock.json", #"{"state":{"items":[\#((1...300).map(String.init).joined(separator: ","))]}}"#)
        try write("rows.test.loom", """
        test "row 280 of 300 exists only near the end" {
            expect(element("row-1").exists && !element("row-280").exists)
            scroll(100000, id: "list")
            expect(element("row-300").visible && element("row-280").exists && !element("row-1").exists)
            scroll(to: 0, id: "list")
            expect(element("row-1").visible && !element("row-280").exists)
        }
        test "scroll actions finish without advancing timers" {
            handle("jump")
            expectCall("scroll.to", args: ["list", "bottom"])
            expect(element("row-300").visible)
        }
        test "gestures" {
            swipe("row-1", "archive")
            expect(archived == 1)
            move("row-2", to: 0)
            expectEvent("moved", args: [1, 0])
        }
        """)
        XCTAssertEqual(try runFixtures(), "3 passed, 0 failed")
    }

    func testADisabledRowStillTellsWhyAndADisabledButtonOrSwitchStaysStill() throws {
        try write("rows.loom", """
        state on = false
        VStack {
            HStack { Text("Row") }.onTap { emit("why") }.disabled(true).id("row")
            Button("Button") { emit("pressed") }.disabled(true).id("button")
            Toggle(isOn: $on).disabled(true).id("switch")
            Text("Plain").disabled(true).id("plain")
        }
        """)
        try write("rows.test.loom", """
        test "taps" {
            tap("row")
            expectEvent("why", count: 1)
            tap("button")
            expectEvent("pressed", count: 0)
            tap("switch")
            expect(!on)
            tap("plain")
            expectEvent("why", count: 1)
        }
        """)
        let summary = try runFixtures()
        XCTAssertTrue(summary.contains("1 passed, 0 failed"), summary)
    }

    func testStringsFileGivesEveryScreenItsTexts() throws {
        for name in ["inbox", "archive"] {
            try FileManager.default.createDirectory(at: folder.appendingPathComponent(name), withIntermediateDirectories: false)
            try write("\(name)/title.loom", #"Text(l10n("Title.\#(name)")).id("title")"#)
        }
        try write("inbox/title.test.loom", #"test "inbox" { expect(element("title").text == "Входящие") }"#)
        try write("archive/title.mock.json", #"{"strings":{"Title.archive":"Old chats"}}"#)
        try write("archive/title.test.loom", #"test "archive" { expect(element("title").text == "Old chats") }"#)
        let strings = folder.appendingPathComponent("en.strings")
        let text = "\"Title.inbox\" = \"Входящие\";\n\"Title.archive\" = \"Archive\";\n"
        try (Data([0xFF, 0xFE]) + XCTUnwrap(text.data(using: .utf16LittleEndian))).write(to: strings)
        XCTAssertEqual(try runFixtures(["--strings", strings.path]), "2 passed, 0 failed")
        XCTAssertTrue(try runFixtures().hasPrefix("1 passed, 1 failed"))
    }

    func testAnEmbeddedDocumentHasTheTextsAndOpeningAnotherScreenIsOnlyRecorded() throws {
        try write("part.loom", #"export component Part() { Text(l10n("Part")).id("part") }"#)
        try write("details.loom", #"Text(l10n("Details")).id("details")"#)
        try write("list.loom", """
        import "./part.loom"
        VStack {
            Part()
            Button(l10n("Open")) { emit("open", "details", ["n": 1]) }.id("open")
        }
        """)
        try write("list.test.loom", """
        test "opens the details" {
            expect(element("part").text == "First" && element("open").text == "Show")
            tap("open")
            expectEvent("open", args: ["details", ["n": 1]])
            expect(!element("details").exists)
            expect(element("part").text == "First")
        }
        """)
        try write("en.strings", #""Part" = "First";"# + "\n" + #""Open" = "Show";"# + "\n" + #""Details" = "More";"#)
        XCTAssertEqual(try runFixtures(["--strings", folder.appendingPathComponent("en.strings").path]), "1 passed, 0 failed")
    }

    func testActionsOfTheHostAreRecordedAndNotRun() throws {
        try write("prelude.loom", "")
        try write("TelegramLibraries.json", """
        [{"name":"ui","summary":"Dialogs","functions":[
            {"name":"menu","parameters":["event","items","hover","options"],"optional":2,"kind":"action","access":"user","summary":"Menu"},
            {"name":"confirm","parameters":["event","title","text"],"optional":0,"kind":"action","access":"user","summary":"Question"},
            {"name":"focus","parameters":["id"],"optional":0,"kind":"action","access":"user","summary":"Focus"},
            {"name":"pass","parameters":[],"optional":0,"kind":"action","access":"user","summary":"Pass"}
        ]}]
        """)
        try write("chat.loom", """
        import ui
        state text = ""
        state menus = 0
        state focuses = 0
        state closed = false
        state chosen = ""
        on menu() { ui.menu("picked", [["id": "copy", "title": "Copy"]], "", ["open": "menuOpened"]) }
        on menuOpened() { menus += 1 }
        on ask() { ui.confirm("confirmed", "Delete", "Delete this chat?") }
        on search() { ui.focus("field") }
        on key(name) { if name == "escape" { closed = true } else { ui.pass() } }
        VStack {
            TextField("Search", text: $text).onFocus { if focused { focuses += 1 } }.id("field")
            Text("One").onTap { chosen = "one" }.focusable().id("one")
            Text("Two").onTap { chosen = "two" }.focusable().id("two")
        }
        """)
        try write("chat.test.loom", """
        test "a menu opens when the test says so" {
            handle("menu")
            expectCall("ui.menu")
            expect(menus == 0)
            handle("menuOpened")
            expect(menus == 1)
        }
        test "a question does not take the keys" {
            handle("ask")
            expectCall("ui.confirm", args: ["confirmed", "Delete", "Delete this chat?"])
            key("escape")
            expect(closed)
        }
        test "a call for focus is recorded, a focus step moves it" {
            handle("search")
            expectCall("ui.focus", args: ["field"])
            expect(focuses == 0)
            focus("field")
            expect(focuses == 1)
        }
        test "a key the screen passes on still works" {
            focus("one")
            key("tab")
            expectCall("ui.pass")
            key("return")
            expect(chosen == "two")
        }
        """)
        XCTAssertEqual(try runFixtures(), "4 passed, 0 failed")
    }

    func testSizeSlotsKeepTheirValuesUntilTheSizeChanges() throws {
        try write("card.loom", """
        meta widthState = "width"
        meta heightState = "height"
        state width = 600
        state height = 640
        VStack { Rect().frame(width: width / 2, height: 10).id("bar") }
        """)
        try write("card.mock.json", #"{"width":360,"height":500}"#)
        try write("card.test.loom", """
        test "opens with the document's own values" {
            expect(width == 600 && height == 640)
            expect(element("bar").frame.width == 300)
        }
        """)
        XCTAssertEqual(try runFixtures(), "1 passed, 0 failed")

        let file = folder.appendingPathComponent("card.loom")
        var options = try Options([file.path])
        options.size = CGSize(width: 360, height: 500)
        let document = try Screen.compile(file, prelude: Prelude(nil))
        for keeps in [true, false] {
            let screen = try Screen(options, fixture: Screen.Fixture(document: document, scenario: Scenario(), registry: .standard, libraries: { $0 }, prepare: { _ in }, keepsSizeSlots: keeps))
            func slots(at size: CGSize) -> [Value?] {
                screen.frame(size, scale: 1, time: 0)
                return ["width", "height"].map { screen.runtime.value(of: $0) }
            }
            XCTAssertEqual(slots(at: CGSize(width: 360, height: 500)), keeps ? [.int(600), .int(640)] : [.int(360), .int(500)])
            XCTAssertEqual(slots(at: CGSize(width: 320, height: 500)), [.int(320), .int(500)])
        }
    }

    func testFailureLocationsAndContinuationAfterCompilationFails() throws {
        try write("bad.loom", "VStack {")
        try write("bad.test.loom", #"test "compile" { expect(true) }"#)
        try write("good.loom", """
        state n = 7
        Button("Offscreen") { n = 1 }.offset(y: 900).id("button")
        """)
        try write("good.test.loom", """
        test "wrong" {
            expect(n == 8)
        }
        test "unsupported" { wobble("button") }
        test "missing" { tap("absent") }
        test "outside" { tap("button") }
        test "valid" { expect(n == 7) }
        """)
        let summary = try runFixtures()
        for fragment in ["1 passed, 5 failed", "bad.test.loom did not run, the screen does not compile",
                         "good.test.loom:2 wrong: expectation failed: n == 8: n is 7, expected 8", "unknown test command wobble",
                         "cannot tap #absent: no element has this id", "cannot tap #button:", "scroll to it"] {
            XCTAssertTrue(summary.contains(fragment), summary)
        }
    }

    func testQueryValidateAndJournalOptionRules() throws {
        let screen = folder.appendingPathComponent("sample.loom").path
        let out = folder.appendingPathComponent("journal.json").path

        let query = try Options([screen, "--query", "kind=text", "--width", "320", "--tokens", "500", "--scenario", "dark"])
        XCTAssertEqual(query.screen?.path, screen)
        XCTAssertEqual(query.query, "kind=text")
        XCTAssertEqual(query.width, 320)
        XCTAssertEqual(query.tokens, 500)
        XCTAssertEqual(query.scenario, "dark")
        XCTAssertFalse(query.followsSystem)

        let validate = try Options([screen, "--validate", "--width", "360", "--inset", "16"])
        XCTAssertTrue(validate.validate)
        XCTAssertEqual(validate.width, 360)
        XCTAssertEqual(validate.inset, 16)
        XCTAssertFalse(validate.followsSystem)

        let journal = try Options([screen, "--journal", out, "--scenario", "reply"])
        XCTAssertEqual(journal.journal?.path, out)
        XCTAssertEqual(journal.scenario, "reply")
        XCTAssertFalse(journal.followsSystem)

        XCTAssertThrowsError(try Options(["--query", "kind=text"]))
        XCTAssertThrowsError(try Options(["--validate"]))
        XCTAssertThrowsError(try Options(["--journal", out]))
        XCTAssertThrowsError(try Options([screen, "--query", "kind=text", "--validate"]))
        XCTAssertThrowsError(try Options([screen, "--query", "kind=text", "--journal", out]))
        XCTAssertThrowsError(try Options([screen, "--validate", "--journal", out]))
        XCTAssertThrowsError(try Options([screen, "--query", "kind=text", "--inset", "8"]))
        XCTAssertThrowsError(try Options([screen, "--validate", "--tokens", "500"]))
        XCTAssertThrowsError(try Options([screen, "--journal", out, "--width", "320"]))
        XCTAssertThrowsError(try Options([screen, "--tokens", "500"]))
        XCTAssertThrowsError(try Options([screen, "--inset", "8"]))
        XCTAssertThrowsError(try Options([screen, "--width", "320"]))
        XCTAssertThrowsError(try Options([screen, "--validate", "--width", "0"]))
        XCTAssertThrowsError(try Options([screen, "--validate", "--inset", "-1"]))
        XCTAssertThrowsError(try Options([screen, "--query", "kind=text", "--tokens", "0"]))
    }

    func testQueryAndValidateUseRealDesktopFontMetrics() throws {
        try write("metrics.loom", """
        VStack(spacing: 8) {
            Text("Illinois hill lilt till it fills").font(size: 15).lineLimit(1).frame(width: 220).id("narrow")
            Text("WWWWWWWWWWWWWWWWWW").font(size: 15).lineLimit(1).frame(width: 220).id("wide")
        }.padding(8)
        """)
        let screen = folder.appendingPathComponent("metrics.loom")

        let queryOptions = try Options([screen.path, "--query", "kind=text and truncated"])
        let queryResult = try DesktopDocumentTests.query(screen, predicate: "kind=text and truncated", options: queryOptions)
        let matches = try XCTUnwrap(queryResult["matches"] as? [[String: Any]])
        let matchedIDs = matches.compactMap { $0["id"] as? String }
        XCTAssertEqual(matchedIDs, ["wide"])

        let validateOptions = try Options([screen.path, "--validate"])
        let findings = try DesktopDocumentTests.validate(screen, options: validateOptions)
        let truncations = findings.filter { $0["rule"] as? String == "truncation" }
        XCTAssertEqual(Set(truncations.compactMap { $0["element"] as? String }), ["wide"])
        XCTAssertEqual(Set(truncations.compactMap { $0["theme"] as? String }), ["light", "dark"])
    }

    func testQueryAndValidateHonorScenarioWidthAndInset() throws {
        try write("check.loom", """
        state title = "Initial"
        VStack(spacing: 8) {
            Text(title).color("#FFFFFF").background("#FFFFFF").id("low-contrast")
            Button("Tap") { title = "Tapped" }.frame(width: 16, height: 16).id("tiny")
        }.padding(4)
        """)
        try write("check.mock.json", """
        {"scenarios":{"tapped":{"actions":[{"tap":"tiny"}]}}}
        """)
        let screen = folder.appendingPathComponent("check.loom")

        let queryOptions = try Options([screen.path, "--query", "id=low-contrast", "--scenario", "tapped", "--width", "320"])
        let queryPayload = try DesktopDocumentTests.query(screen, predicate: "id=low-contrast", options: queryOptions)
        let matches = try XCTUnwrap(queryPayload["matches"] as? [[String: Any]])
        XCTAssertEqual(matches.first?["text"] as? String, "Tapped")

        let validateOptions = try Options([screen.path, "--validate", "--width", "320", "--inset", "8"])
        let findings = try DesktopDocumentTests.validate(screen, options: validateOptions)
        let rules = Set(findings.compactMap { $0["rule"] as? String })
        XCTAssertTrue(rules.contains("contrast"), "\(findings)")
        XCTAssertTrue(rules.contains("target"), "\(findings)")
        XCTAssertTrue(rules.contains("overflow"), "\(findings)")
        XCTAssertEqual(Set(findings.compactMap { $0["theme"] as? String }), ["light", "dark"])
    }

    func testJournalRecordsScenarioAndWritesVersionOneJSON() throws {
        try write("counter.loom", """
        import text
        state digits = ""
        VStack(spacing: 8) {
            Text(digits).id("digits")
            Button("Go") {
                digits = text.digits("a42")
                emit("done", digits)
            }.id("go")
        }.padding(12)
        """)
        try write("counter.mock.json", """
        {"scenarios":{"increment":{"actions":[{"tap":"go"}]}}}
        """)
        let screen = folder.appendingPathComponent("counter.loom")
        let output = folder.appendingPathComponent("counter.journal.json")
        let options = try Options([screen.path, "--journal", output.path, "--scenario", "increment"])

        let journal = try DesktopDocumentTests.journal(screen, writing: output, options: options)
        XCTAssertEqual(journal.entries.map(\.kind), ["call", "state", "event"])
        let data = try Data(contentsOf: output)
        let payload = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(payload["version"] as? Int, 1)
        let entries = try XCTUnwrap(payload["entries"] as? [[String: Any]])
        XCTAssertEqual(entries.count, journal.entries.count)
        XCTAssertTrue(entries.contains { $0["kind"] as? String == "event" && $0["name"] as? String == "done" }, "\(entries)")
    }

    func testJournalWritesErrorEntryWhenScenarioFails() throws {
        try write("broken.loom", #"Text("Hello").id("label")"#)
        try write("broken.mock.json", #"{"scenarios":{"bad":{"actions":[{"tap":"missing"}]}}}"#)
        let screen = folder.appendingPathComponent("broken.loom")
        let output = folder.appendingPathComponent("broken.journal.json")
        let options = try Options([screen.path, "--journal", output.path, "--scenario", "bad"])

        XCTAssertThrowsError(try DesktopDocumentTests.journal(screen, writing: output, options: options))
        let data = try Data(contentsOf: output)
        let payload = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let entries = try XCTUnwrap(payload["entries"] as? [[String: Any]])
        XCTAssertTrue(entries.contains { $0["kind"] as? String == "error" }, "\(entries)")
    }

    func testRecipesRunThroughQueryValidateAndJournal() throws {
        guard let recipes = recipeFolder else { return }

        let cases: [(screen: String, scenario: String)] = [
            ("chat.recipe.loom", "reply"),
            ("media.recipe.loom", "selecting"),
            ("profile.recipe.loom", "edit"),
        ]
        for entry in cases {
            let screen = recipes.appendingPathComponent(entry.screen)
            let queryOptions = try Options([screen.path, "--query", "kind=text"])
            let queryPayload = try DesktopDocumentTests.query(screen, predicate: "kind=text", options: queryOptions)
            XCTAssertGreaterThan(queryPayload["count"] as? Int ?? 0, 0, entry.screen)

            let validateOptions = try Options([screen.path, "--validate"])
            let findings = try DesktopDocumentTests.validate(screen, options: validateOptions)
            XCTAssertTrue(findings.allSatisfy { ["light", "dark"].contains($0["theme"] as? String ?? "") }, entry.screen)

            let output = folder.appendingPathComponent(entry.screen + ".journal.json")
            let journalOptions = try Options([screen.path, "--journal", output.path, "--scenario", entry.scenario])
            let journal = try DesktopDocumentTests.journal(screen, writing: output, options: journalOptions)
            XCTAssertFalse(journal.entries.isEmpty, entry.screen)
            XCTAssertTrue(FileManager.default.fileExists(atPath: output.path), entry.screen)
        }
    }

    func testInspectProfileAndBudgetOptionRules() throws {
        let screen = folder.appendingPathComponent("sample.loom").path

        let inspect = try Options([screen, "--inspect", "--element", "title", "--question", "color", "--width", "320", "--tokens", "600", "--scenario", "dark"])
        XCTAssertTrue(inspect.inspect)
        XCTAssertEqual(inspect.element, "title")
        XCTAssertEqual(inspect.question, "color")
        XCTAssertEqual(inspect.width, 320)
        XCTAssertEqual(inspect.tokens, 600)
        XCTAssertEqual(inspect.scenario, "dark")
        XCTAssertFalse(inspect.followsSystem)

        let profile = try Options([screen, "--profile", "--top", "10", "--scenario", "scroll"])
        XCTAssertTrue(profile.profile)
        XCTAssertEqual(profile.top, 10)
        XCTAssertEqual(profile.scenario, "scroll")
        XCTAssertFalse(profile.followsSystem)

        let budget = try Options([screen, "--budget", "--scenario", "default"])
        XCTAssertTrue(budget.budget)
        XCTAssertEqual(budget.scenario, "default")
        XCTAssertFalse(budget.followsSystem)

        XCTAssertThrowsError(try Options(["--inspect"]))
        XCTAssertThrowsError(try Options(["--profile"]))
        XCTAssertThrowsError(try Options(["--budget"]))
        XCTAssertThrowsError(try Options([screen, "--inspect", "--validate"]))
        XCTAssertThrowsError(try Options([screen, "--inspect", "--profile"]))
        XCTAssertThrowsError(try Options([screen, "--profile", "--budget"]))
        XCTAssertThrowsError(try Options([screen, "--profile", "--top", "0"]))
        XCTAssertThrowsError(try Options([screen, "--profile", "--width", "320"]))
        XCTAssertThrowsError(try Options([screen, "--budget", "--width", "320"]))
        XCTAssertThrowsError(try Options([screen, "--question", "color"]))
        XCTAssertThrowsError(try Options([screen, "--top", "5"]))
    }

    func testInspectFormatsTreeAnswersQuestionsAndRejectsMissingElement() throws {
        try write("inspect.loom", """
        VStack(spacing: 8) {
            Text("Illinois hill lilt till it fills").font(size: 15).lineLimit(1).frame(width: 220).id("narrow")
            Text("WWWWWWWWWWWWWWWWWW").font(size: 15).lineLimit(1).frame(width: 220).id("wide")
            Button("Go") { emit("go") }.id("go")
        }.padding(8)
        """)
        let screen = folder.appendingPathComponent("inspect.loom")

        let treeOptions = try Options([screen.path, "--inspect", "--width", "320"])
        let rows = try DesktopDocumentTests.inspect(screen, options: treeOptions)
        let text = LoomElementInspector.describeTree(rows)
        XCTAssertTrue(text.contains("#narrow"), text)
        XCTAssertTrue(text.contains("#wide"), text)
        XCTAssertTrue(text.contains("#go"), text)
        XCTAssertTrue(text.contains("tappable"), text)

        let wideOptions = try Options([screen.path, "--inspect", "--element", "wide", "--question", "truncated?"])
        let wideRows = try DesktopDocumentTests.inspect(screen, options: wideOptions)
        XCTAssertEqual(wideRows.count, 1)
        XCTAssertEqual((wideRows.first?["measurement"] as? [String: Any])?["truncated"] as? Bool, true)
        XCTAssertEqual(wideRows.first?["why"] as? String, "Text exceeds the available width at the configured line limit.")

        let narrowOptions = try Options([screen.path, "--inspect", "--element", "narrow", "--question", "truncated?"])
        let narrowRows = try DesktopDocumentTests.inspect(screen, options: narrowOptions)
        XCTAssertEqual((narrowRows.first?["measurement"] as? [String: Any])?["truncated"] as? Bool, false)

        let colorOptions = try Options([screen.path, "--inspect", "--element", "narrow", "--question", "color?"])
        let colorRows = try DesktopDocumentTests.inspect(screen, options: colorOptions)
        XCTAssertTrue((colorRows.first?["why"] as? String ?? "").contains("foreground"), "\(colorRows)")

        let missingOptions = try Options([screen.path, "--inspect", "--element", "absent"])
        XCTAssertThrowsError(try DesktopDocumentTests.inspect(screen, options: missingOptions))
    }

    func testProfileReportsOpenUpdateAndScrollPhases() throws {
        try write("feed.loom", #"""
        state count = 0
        VStack(spacing: 8) {
            Text("Count: \(count)").id("counter")
            ScrollView {
                VStack(spacing: 4) {
                    for i in range(0, 40) key i {
                        Text("Item \(i)").frame(height: 36).fillWidth().id("row-\(i)")
                    }
                }
            }.fillWidth().fillHeight().id("feed")
        }
        """#)
        let screen = folder.appendingPathComponent("feed.loom")
        let options = try Options([screen.path, "--profile", "--top", "5"])
        let report = try DesktopDocumentTests.profile(screen, options: options)

        XCTAssertEqual(report.scenario, "default")
        XCTAssertEqual(report.phases.map(\.name), ["open", "update", "scroll"])
        XCTAssertEqual(report.updateSlots, ["count"])
        XCTAssertGreaterThan(report.phases[0].evaluations, 0)
        XCTAssertGreaterThan(report.phases[0].layers, 0)
        XCTAssertGreaterThan(report.phases[2].scrollDistance, 0)
        XCTAssertEqual(report.functions.count, 3)
        let summary = report.summary(top: 5, unavailableReason: "n/a")
        XCTAssertTrue(summary.contains("open"), summary)
        XCTAssertTrue(summary.contains("update"), summary)
        XCTAssertTrue(summary.contains("scroll"), summary)
    }

    func testBudgetMeasuresScreenAndHonorsSidecarLimits() throws {
        try write("budget.loom", #"""
        state title = "Hello"
        VStack(spacing: 8) {
            Text(title).id("title")
            ScrollView {
                VStack(spacing: 4) {
                    for i in range(0, 30) key i {
                        Text("Row \(i)").frame(height: 36).fillWidth()
                    }
                }
            }.fillWidth().fillHeight()
        }
        """#)
        try write("budget.mock.json", #"{"update":{"title":"Updated"}}"#)
        try write("budget.budget.json", #"{"memoryMB":512,"cpuMs":10000,"firstFrameMs":10000,"prepareMs":10000,"frameMs":10000,"hitches":100}"#)
        let screen = folder.appendingPathComponent("budget.loom")
        let options = try Options([screen.path, "--budget"])

        let passing = try DesktopDocumentTests.budget(screen, options: options, repetitions: 1)
        XCTAssertEqual(passing["passed"] as? Bool, true, "\(passing)")
        XCTAssertEqual(passing["scroll"] as? Bool, true)
        XCTAssertEqual(passing["switch"] as? String, "mock update")
        let measured = try XCTUnwrap(passing["measured"] as? [String: Double])
        for key in ["cpuMs", "firstFrameMs", "prepareMs", "frameMs", "hitches", "memoryMB"] {
            XCTAssertNotNil(measured[key], "missing \(key) in \(measured)")
        }

        try write("budget.budget.json", #"{"firstFrameMs":0}"#)
        let failing = try DesktopDocumentTests.budget(screen, options: options, repetitions: 1)
        XCTAssertEqual(failing["passed"] as? Bool, false, "\(failing)")
        let regressions = try XCTUnwrap(failing["regressions"] as? [String])
        XCTAssertTrue(regressions.contains { $0.hasPrefix("firstFrameMs") }, "\(regressions)")
    }

    func testRecipesRunThroughInspectProfileAndBudget() throws {
        guard let recipes = recipeFolder else { return }

        for name in ["chat.recipe.loom", "media.recipe.loom", "profile.recipe.loom"] {
            let screen = recipes.appendingPathComponent(name)

            let inspectOptions = try Options([screen.path, "--inspect"])
            let rows = try DesktopDocumentTests.inspect(screen, options: inspectOptions)
            XCTAssertFalse(rows.isEmpty, name)
            XCTAssertFalse(LoomElementInspector.describeTree(rows).isEmpty, name)

            let profileOptions = try Options([screen.path, "--profile"])
            let profile = try DesktopDocumentTests.profile(screen, options: profileOptions)
            XCTAssertEqual(profile.phases.map(\.name), ["open", "update", "scroll"], name)

            let budgetOptions = try Options([screen.path, "--budget"])
            let budget = try DesktopDocumentTests.budget(screen, options: budgetOptions, repetitions: 1)
            XCTAssertNotNil(budget["measured"] as? [String: Double], name)
        }
    }

    func testContractTestAndRecordOptionRules() throws {
        let screen = folder.appendingPathComponent("sample.loom").path
        let contracts = folder.appendingPathComponent("contracts.json").path
        let prelude = folder.appendingPathComponent("prelude.loom").path
        let reference = folder.appendingPathComponent("ref.loom").path

        let contractOptions = try Options(["--contract-test", contracts, "--component", "Probe", "--prelude", prelude, "--reference", reference])
        XCTAssertEqual(contractOptions.contractTest?.path, contracts)
        XCTAssertEqual(contractOptions.component, "Probe")
        XCTAssertEqual(contractOptions.prelude?.path, prelude)
        XCTAssertEqual(contractOptions.reference?.path, reference)
        XCTAssertNil(contractOptions.screen)
        XCTAssertFalse(contractOptions.followsSystem)

        let recordOptions = try Options([screen, "--record", "--scenario", "demo", "--width", "320", "--step", "0", "--element", "title", "--anonymize"])
        XCTAssertTrue(recordOptions.record)
        XCTAssertEqual(recordOptions.scenario, "demo")
        XCTAssertEqual(recordOptions.width, 320)
        XCTAssertEqual(recordOptions.step, 0)
        XCTAssertEqual(recordOptions.element, "title")
        XCTAssertTrue(recordOptions.anonymize)
        XCTAssertFalse(recordOptions.followsSystem)

        XCTAssertThrowsError(try Options(["--contract-test", contracts, screen]))
        XCTAssertThrowsError(try Options(["--contract-test", contracts, "--scenario", "dark"]))
        XCTAssertThrowsError(try Options([screen, "--component", "Probe"]))
        XCTAssertThrowsError(try Options([screen, "--reference", reference]))
        XCTAssertThrowsError(try Options(["--record"]))
        XCTAssertThrowsError(try Options([screen, "--record", "--validate"]))
        XCTAssertThrowsError(try Options([screen, "--record", "--step", "bad"]))
        XCTAssertThrowsError(try Options([screen, "--step", "0"]))
        XCTAssertThrowsError(try Options([screen, "--anonymize"]))
    }

    func testContractTestVerifiesValidBrokenAndReferenceContractsOnDesktop() throws {
        let contractsJSON = """
        {
          "Probe": {
            "name": "Probe",
            "family": "test",
            "version": 1,
            "summary": "probe",
            "parameters": ["h = 32"],
            "events": {"open": [0]},
            "ids": ["press"],
            "roles": ["button"],
            "sizes": {"press": {"height": "h"}},
            "sample": ""
          },
          "Opt": {
            "family": "test",
            "version": 1,
            "summary": "opt",
            "parameters": [],
            "events": {"open": [0]},
            "ids": ["label"],
            "roles": [],
            "sample": ""
          }
        }
        """
        try write("contracts.json", contractsJSON)
        try write("valid.loom", #"""
        component Probe(h = 32) {
            Text("Open").frame(height: h).id("press").accessibility(role: "button").onTap { emit("open") }
        }
        component Opt() {
            Text("Hi").id("label")
        }
        """#)
        try write("broken.loom", #"""
        component Probe(h = 32) {
            Text("Open").frame(height: 10).id("press")
        }
        """#)
        let contractsFile = folder.appendingPathComponent("contracts.json")
        let validPrelude = folder.appendingPathComponent("valid.loom")
        let brokenPrelude = folder.appendingPathComponent("broken.loom")

        let validOptions = try Options(["--contract-test", contractsFile.path, "--component", "Probe", "--prelude", validPrelude.path])
        let valid = try DesktopDocumentTests.contractTest(contractsFile, options: validOptions)
        XCTAssertEqual(valid["passed"] as? Bool, true, "\(valid)")
        XCTAssertEqual(valid["checked"] as? Int, 1)
        XCTAssertEqual(valid["events"] as? Int, 1)

        let brokenOptions = try Options(["--contract-test", contractsFile.path, "--component", "Probe", "--prelude", brokenPrelude.path])
        let broken = try DesktopDocumentTests.contractTest(contractsFile, options: brokenOptions)
        XCTAssertEqual(broken["passed"] as? Bool, false, "\(broken)")
        let failureText = String(describing: broken["failures"])
        XCTAssertTrue(failureText.contains("event missing"), failureText)
        XCTAssertTrue(failureText.contains("missing role"), failureText)
        XCTAssertTrue(failureText.contains("measured"), failureText)

        let refOptions = try Options(["--contract-test", contractsFile.path, "--component", "Opt", "--prelude", validPrelude.path, "--reference", validPrelude.path])
        let compared = try DesktopDocumentTests.contractTest(contractsFile, options: refOptions)
        XCTAssertEqual(compared["passed"] as? Bool, true, "\(compared)")
        let conditional = try XCTUnwrap(compared["conditional"] as? [String: [String]])
        XCTAssertEqual(conditional["Opt"], ["event missing open"])

        let unknownOptions = try Options(["--contract-test", contractsFile.path, "--component", "Missing", "--prelude", validPrelude.path])
        XCTAssertThrowsError(try DesktopDocumentTests.contractTest(contractsFile, options: unknownOptions))
    }

    func testRecordCapturesReplaysAnonymizesAndRejectsSensitiveScreens() throws {
        try write("counter.loom", #"""
        state count = 0
        state label = "Start"
        VStack(spacing: 8) {
            Text(label).id("label")
            Text("Count: \(count)").id("count")
            Button("Increment") {
                count = count + 1
                label = "Done"
            }.id("inc")
        }.padding(12)
        """#)
        try write("counter.mock.json", #"{"scenarios":{"tap":{"actions":[{"tap":"inc"}]}}}"#)
        let screen = folder.appendingPathComponent("counter.loom")

        let lastOptions = try Options([screen.path, "--record", "--scenario", "tap", "--width", "320"])
        let last = try DesktopDocumentTests.record(screen, options: lastOptions)
        XCTAssertGreaterThanOrEqual(last["frames"] as? Int ?? 0, 2)
        XCTAssertEqual(last["matched"] as? Bool, true, "\(last)")
        XCTAssertEqual(last["geometryMatched"] as? Bool, true)
        XCTAssertEqual(last["complete"] as? Bool, true)
        XCTAssertEqual((last["state"] as? [String: Any])?["count"] as? Int, 1)
        XCTAssertEqual((last["state"] as? [String: Any])?["label"] as? String, "Done")
        XCTAssertEqual((last["size"] as? [Double])?.first, 320)

        let firstOptions = try Options([screen.path, "--record", "--scenario", "tap", "--step", "0", "--element", "label"])
        let first = try DesktopDocumentTests.record(screen, options: firstOptions)
        XCTAssertEqual(first["step"] as? Int, 0)
        XCTAssertEqual((first["state"] as? [String: Any])?["count"] as? Int, 0)
        XCTAssertEqual((first["state"] as? [String: Any])?["label"] as? String, "Start")
        let firstTree = try XCTUnwrap(first["tree"] as? [[String: Any]])
        XCTAssertEqual(firstTree.count, 1)
        XCTAssertEqual(firstTree.first?["id"] as? String, "label")

        let anonOptions = try Options([screen.path, "--record", "--scenario", "tap", "--anonymize"])
        let anon = try DesktopDocumentTests.record(screen, options: anonOptions)
        XCTAssertEqual(anon["anonymized"] as? Bool, true)
        XCTAssertEqual((anon["state"] as? [String: Any])?["label"] as? String, "xxxx")
        let anonTree = try XCTUnwrap(anon["tree"] as? [[String: Any]])
        XCTAssertTrue(anonTree.allSatisfy { Set($0.keys).isSubset(of: ["kind", "frame", "depth"]) })

        try write("secret.loom", """
        meta sensitive = true
        Text("Secret")
        """)
        let secret = folder.appendingPathComponent("secret.loom")
        let secretOptions = try Options([secret.path, "--record"])
        XCTAssertThrowsError(try DesktopDocumentTests.record(secret, options: secretOptions)) { error in
            XCTAssertTrue(String(describing: error).contains("non-sensitive"), "\(error)")
        }
    }

    func testRecipesRunThroughRecordAndProfileReportsElements() throws {
        guard let recipes = recipeFolder else { return }

        for name in ["chat.recipe.loom", "media.recipe.loom", "profile.recipe.loom"] {
            let screen = recipes.appendingPathComponent(name)
            let baseline = try DesktopDocumentTests.record(screen, options: try Options([screen.path, "--record"]))
            XCTAssertEqual(baseline["frames"] as? Int, 1, name)
            XCTAssertEqual(baseline["complete"] as? Bool, true, name)
            XCTAssertEqual(baseline["geometryMatched"] as? Bool, true, name)
            XCTAssertEqual(baseline["matched"] as? Bool, true, name)
        }

        let cases: [(screen: String, scenario: String)] = [
            ("chat.recipe.loom", "reply"),
            ("media.recipe.loom", "selecting"),
            ("profile.recipe.loom", "edit"),
        ]
        for entry in cases {
            let screen = recipes.appendingPathComponent(entry.screen)
            let recordOptions = try Options([screen.path, "--record", "--scenario", entry.scenario])
            let report = try DesktopDocumentTests.record(screen, options: recordOptions)
            XCTAssertGreaterThanOrEqual(report["frames"] as? Int ?? 0, 3, entry.screen)
            XCTAssertEqual(report["complete"] as? Bool, true, entry.screen)
            XCTAssertFalse((report["tree"] as? [[String: Any]] ?? []).isEmpty, entry.screen)
            if entry.screen == "profile.recipe.loom" {
                XCTAssertEqual(report["geometryMatched"] as? Bool, true, entry.screen)
                XCTAssertEqual(report["matched"] as? Bool, true, entry.screen)
            }
        }

        let chat = recipes.appendingPathComponent("chat.recipe.loom")
        let profile = try DesktopDocumentTests.profile(chat, options: try Options([chat.path, "--profile"]))
        let summary = profile.summary(top: 5, unavailableReason: "n/a", countUnit: "elements")
        XCTAssertTrue(summary.contains(" elements ("), summary)
    }

    func testPreviewsOptionRules() throws {
        let screen = folder.appendingPathComponent("sample.loom").path
        let out = folder.appendingPathComponent("sheet.png").path
        let contracts = folder.appendingPathComponent("contracts.json").path
        let prelude = folder.appendingPathComponent("prelude.loom").path

        let screenMode = try Options([screen, "--previews", #"[{"theme":"both"}]"#, "--out", out, "--prelude", prelude])
        XCTAssertEqual(screenMode.screen?.path, screen)
        XCTAssertEqual(screenMode.previews, #"[{"theme":"both"}]"#)
        XCTAssertEqual(screenMode.out?.path, out)
        XCTAssertEqual(screenMode.prelude?.path, prelude)
        XCTAssertFalse(screenMode.followsSystem)

        let contractMode = try Options(["--previews", #"[{"theme":"light"}]"#, "--component", "Badge", "--contracts", contracts, "--out", out])
        XCTAssertNil(contractMode.screen)
        XCTAssertEqual(contractMode.component, "Badge")
        XCTAssertEqual(contractMode.contracts?.path, contracts)

        XCTAssertThrowsError(try Options(["--previews", #"[{"theme":"light"}]"#]))
        XCTAssertThrowsError(try Options([screen, "--previews", #"[{"theme":"light"}]"#, "--shot", out]))
        XCTAssertThrowsError(try Options([screen, "--previews", #"[{"theme":"light"}]"#, "--component", "Badge", "--contracts", contracts]))
        XCTAssertThrowsError(try Options(["--previews", #"[{"theme":"light"}]"#, "--component", "Badge"]))
        XCTAssertThrowsError(try Options(["--previews", #"[{"theme":"light"}]"#, "--contracts", contracts]))
        XCTAssertThrowsError(try Options([screen, "--out", out]))
        XCTAssertThrowsError(try Options([screen, "--contracts", contracts]))
    }

    private func pngDimensions(_ data: Data) -> (width: Int, height: Int)? {
        guard data.count >= 24, data.prefix(8) == Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) else { return nil }
        func u32(_ offset: Int) -> Int {
            (Int(data[offset]) << 24) | (Int(data[offset + 1]) << 16) | (Int(data[offset + 2]) << 8) | Int(data[offset + 3])
        }
        return (u32(16), u32(20))
    }

    func testPreviewsRendersContactSheetVariantsEditsAndComponentContract() throws {
        try write("card.loom", """
        VStack(spacing: 8) {
            Text("Primary Title").id("title")
            Text("Subtitle body").id("subtitle")
        }.padding(12)
        """)
        let screen = folder.appendingPathComponent("card.loom")
        let out = folder.appendingPathComponent("sheet.png")
        let variants = #"[{"label":"Base","theme":"both","width":300,"height":180},{"label":"Edited","theme":"light","width":300,"height":180,"edits":[{"old":"Primary Title","new":"Updated Title"}]}]"#

        let options = try Options([screen.path, "--previews", variants, "--out", out.path])
        let report = try DesktopDocumentTests.previews(screen, variantsText: variants, options: options)
        XCTAssertEqual(report["png"] as? String, out.path)
        let width = try XCTUnwrap(report["width"] as? Int)
        let height = try XCTUnwrap(report["height"] as? Int)
        let png = try Data(contentsOf: out)
        let dims = try XCTUnwrap(pngDimensions(png))
        XCTAssertEqual(dims.width, width)
        XCTAssertEqual(dims.height, height)

        let entries = try XCTUnwrap(report["variants"] as? [[String: Any]])
        XCTAssertEqual(entries.count, 3)
        XCTAssertEqual((entries[0]["changes"] as? [[String: Any]])?.count, 0)
        XCTAssertFalse((entries[2]["changes"] as? [[String: Any]] ?? []).isEmpty)

        let inlineOptions = try Options([screen.path, "--previews", #"[{"theme":"light","width":240,"height":140}]"#])
        let inline = try DesktopDocumentTests.previews(screen, variantsText: #"[{"theme":"light","width":240,"height":140}]"#, options: inlineOptions)
        let images = try XCTUnwrap(inline["images"] as? [[String: Any]])
        let decoded = try XCTUnwrap(Data(base64Encoded: try XCTUnwrap(images.first?["base64"] as? String)))
        XCTAssertNotNil(pngDimensions(decoded))

        try write("prelude.loom", """
        component Badge(label = "New") {
            Text(label).padding(6).id("badge-label")
        }
        """)
        try write("contracts.json", """
        {
          "Badge": {
            "name": "Badge",
            "family": "test",
            "version": 1,
            "summary": "A badge label",
            "parameters": ["label"],
            "ids": ["badge-label"],
            "sample": "label: \\"Live\\""
          }
        }
        """)
        let prelude = folder.appendingPathComponent("prelude.loom")
        let contracts = folder.appendingPathComponent("contracts.json")
        let contractOut = folder.appendingPathComponent("contract-sheet.png")
        let contractOptions = try Options([
            "--previews", #"[{"theme":"both","width":260,"height":120}]"#,
            "--component", "Badge",
            "--contracts", contracts.path,
            "--prelude", prelude.path,
            "--out", contractOut.path,
        ])
        let contractReport = try DesktopDocumentTests.previews(nil, variantsText: #"[{"theme":"both","width":260,"height":120}]"#, options: contractOptions)
        XCTAssertEqual((contractReport["variants"] as? [[String: Any]])?.count, 2)
        XCTAssertNotNil(pngDimensions(try Data(contentsOf: contractOut)))
    }

    func testPreviewsEnforcesPixelBudgetAndSupportsRecipes() throws {
        try write("tiny.loom", #"Text("Budget")"#)
        let tiny = folder.appendingPathComponent("tiny.loom")
        let hugeVariants = #"[{"width":2000,"height":2000,"scale":3}]"#
        let hugeOptions = try Options([tiny.path, "--previews", hugeVariants])
        XCTAssertThrowsError(try DesktopDocumentTests.previews(tiny, variantsText: hugeVariants, options: hugeOptions))

        guard let recipes = recipeFolder else { return }
        let chat = recipes.appendingPathComponent("chat.recipe.loom")
        let out = folder.appendingPathComponent("chat-sheet.png")
        let variants = #"[{"label":"Default","scenario":"default","theme":"light","width":340,"height":420},{"label":"Reply","scenario":"reply","theme":"dark","width":340,"height":420}]"#
        let options = try Options([chat.path, "--previews", variants, "--out", out.path])
        let report = try DesktopDocumentTests.previews(chat, variantsText: variants, options: options)
        XCTAssertEqual((report["variants"] as? [[String: Any]])?.count, 2)
        let dims = try XCTUnwrap(pngDimensions(try Data(contentsOf: out)))
        XCTAssertEqual(dims.width, report["width"] as? Int)
        XCTAssertEqual(dims.height, report["height"] as? Int)
    }
}
#endif
