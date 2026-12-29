@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
@testable import LoomNavigation
import XCTest

final class LiveReloadTests: DocumentsCase {
    private var live: LiveReload?
    private var holdsCompiles = false
    private var held: [() -> Void] = []

    override func setUpWithError() throws {
        try super.setUpWithError()
        folder = folder.resolvingSymlinksInPath()
        (LoomStandardLibrary.reduceMotionOverride, PressFades.areInstant) = (false, true)
        prepareDesktopText()
    }

    override func tearDownWithError() throws {
        (live, Desktop.live, Desktop.layersChanged) = (nil, nil, nil)
        try super.tearDownWithError()
    }

    override func path(_ name: String) -> String { folder.appendingPathComponent(name).path }

    override func write(_ name: String, _ text: String) throws { try write(name, text, atomically: true) }

    private func write(_ name: String, _ text: String, atomically: Bool) throws {
        try FileManager.default.createDirectory(at: folder.appendingPathComponent(name).deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(toFile: path(name), atomically: atomically, encoding: .utf8)
    }

    override func start(_ name: String = "page.loom", _ options: [String] = []) throws {
        try super.start(name, ["--watch"] + options)
        live = LiveReload(compile: { [unowned self] work in if holdsCompiles { held.append(work) } else { work() } }, deliver: { $0() })
        let opened = page
        live?.look()
        XCTAssertTrue(page === opened, "nothing has changed yet")
    }

    override func draw(after seconds: Double = 0) { super.draw(after: seconds + 0.02) }

    private func reload() {
        live?.look()
        live?.look()
        draw()
    }

    private func save(_ name: String, _ text: String) throws {
        try write(name, text)
        reload()
    }

    override var page: Screen? { Desktop.layers.first?.screen ?? Desktop.screen }

    override func element(_ id: String) throws -> Element { try element(id, in: page) }

    private func element(_ id: String, in screen: Screen?) throws -> Element { try XCTUnwrap(screen?.element(withId: id), id) }

    private func text(_ id: String) throws -> String { try element(id).style.text }

    private static func counter(_ label: String, _ more: String = "") -> String {
        """
        state count = 0
        \(more)
        VStack { Text("\(label) \\(count)").id("label"); Rect().frame(width: 60, height: 30).onTap { count = count + 1 }.id("add") }
        """
    }

    func testASavedEditShowsAndKeepsTheState() throws {
        try write("page.loom", Self.counter("Old"))
        try start()
        try tap("add")
        try tap("add")
        let old = page
        try save("page.loom", Self.counter("New"))
        XCTAssertEqual(try text("label"), "New 2")
        XCTAssertFalse(page === old)
        try tap("add")
        XCTAssertEqual(try text("label"), "New 3")
        XCTAssertEqual(notes, [])
    }

    func testTheOwnVersionOfAScreenAndItsComponentsAreFollowed() throws {
        try write("prelude.loom", "let word = \"Bundled\"")
        try write("page.loom", Self.counter("\\(word)"))
        try write("mine/components.loom", "let word = \"Mine\"")
        try start("page.loom", ["--prelude", path("prelude.loom"), "--overrides", path("mine")])
        XCTAssertEqual(try text("label"), "Mine 0")
        try tap("add")
        try save("mine/components.loom", "let word = \"Changed\"")
        XCTAssertEqual(try text("label"), "Changed 1")
        try save("mine/page.loom", Self.counter("Own"))
        XCTAssertEqual(try text("label"), "Own 1")
        try FileManager.default.removeItem(atPath: path("mine/page.loom"))
        reload()
        XCTAssertEqual(try text("label"), "Changed 1")
        XCTAssertEqual(notes, [])
    }

    func testABrokenEditPrintsItsPlaceOnceAndTheScreenKeepsWorking() throws {
        try write("page.loom", Self.counter("Old"))
        try start()
        let old = page
        try save("page.loom", Self.counter("Broken", "let ="))
        XCTAssertTrue(page === old)
        XCTAssertEqual(notes.count, 1)
        XCTAssertTrue(notes[0].hasPrefix(path("page.loom") + ":2:"), notes[0])
        try tap("add")
        XCTAssertEqual(try text("label"), "Old 1")
        try save("page.loom", Self.counter("Still broken", "let ="))
        XCTAssertEqual(notes.count, 1)
        try save("page.loom", Self.counter("New"))
        XCTAssertEqual(try text("label"), "New 1")
        try save("page.loom", Self.counter("Broken", "let ="))
        XCTAssertEqual(notes.count, 2)
        try save("page.loom", Self.counter("New"))
        XCTAssertEqual(try text("label"), "New 1")
    }

    func testAFileIsReadWhenItIsWrittenToTheEnd() throws {
        try write("page.loom", Self.counter("Old"))
        try start()
        try write("page.loom", "state count = 0\nVStack {", atomically: false)
        live?.look()
        try write("page.loom", Self.counter("New"), atomically: false)
        live?.look()
        XCTAssertEqual(try text("label"), "Old 0")
        reload()
        XCTAssertEqual(try text("label"), "New 0")
        XCTAssertEqual(notes, [])
    }

    func testAFileThatIsReplacedOrAwayForAWhileIsFollowed() throws {
        try write("page.loom", Self.counter("Old"))
        try start()
        try tap("add")
        try FileManager.default.moveItem(atPath: path("page.loom"), toPath: path("page.loom~"))
        live?.look()
        try write("page.loom", Self.counter("Second"))
        reload()
        XCTAssertEqual(try text("label"), "Second 1")
        XCTAssertEqual(notes, [])

        try FileManager.default.removeItem(atPath: path("page.loom"))
        reload()
        XCTAssertEqual(try text("label"), "Second 1")
        XCTAssertEqual(notes.count, 1)
        try save("page.loom", Self.counter("Third"))
        XCTAssertEqual(try text("label"), "Third 1")
    }

    func testALinkedFileIsFollowed() throws {
        try write("real/page.loom", Self.counter("Old"))
        try FileManager.default.createSymbolicLink(atPath: path("page.loom"), withDestinationPath: path("real/page.loom"))
        try start()
        try save("real/page.loom", Self.counter("New"))
        XCTAssertEqual(try text("label"), "New 0")
    }

    private func link(_ name: String, to target: String) throws {
        try? FileManager.default.removeItem(atPath: path(name))
        try FileManager.default.createSymbolicLink(atPath: path(name), withDestinationPath: target)
    }

    func testALinkedFileThatIsAwayWhileACardOpensIsStillFollowed() throws {
        let open = #"on show() { emit("open", "card") }"#
        try write("card.loom", "meta presentation = \"modal\"\n" + Self.counter("Card"))
        try write("real/page.loom", Self.counter("Old", open))
        try link("page.loom", to: "real/page.loom")
        try start()
        try FileManager.default.removeItem(atPath: path("real/page.loom"))
        reload()
        XCTAssertEqual(notes.count, 1)
        XCTAssertTrue(notes[0].hasPrefix(path("")) && !notes[0].contains("Error Domain"), notes[0])
        XCTAssertEqual(page?.send("show"), true)
        reload()
        try save("real/page.loom", Self.counter("New", open))
        XCTAssertEqual(try text("label"), "New 0")
        try save("real/page.loom", Self.counter("Next", open))
        XCTAssertEqual(try text("label"), "Next 0")
        XCTAssertEqual(notes.count, 1)
    }

    func testEveryLinkOnTheWayToTheFileIsFollowed() throws {
        try write("project/first.loom", Self.counter("First"))
        try write("shared/second.loom", Self.counter("Second"))
        try write("shared/third.loom", Self.counter("Third"))
        try link("way", to: "project")
        try link("project/middle.loom", to: "first.loom")
        try link("page.loom", to: "way/middle.loom")
        try start()
        XCTAssertEqual(try text("label"), "First 0")
        try link("project/middle.loom", to: "../shared/second.loom")
        reload()
        XCTAssertEqual(try text("label"), "Second 0")
        try save("shared/second.loom", Self.counter("Edited"))
        XCTAssertEqual(try text("label"), "Edited 0")
        try link("page.loom", to: "shared/third.loom")
        reload()
        XCTAssertEqual(try text("label"), "Third 0")
        XCTAssertEqual(notes, [])
    }

    func testEveryInputOfTheScreenIsFollowed() throws {
        func square(_ side: Int) -> String { "<svg viewBox=\"0 0 9 9\"><path d=\"M0 0H\(side)V\(side)Z\"/></svg>" }
        func theme(_ color: String) -> String { "{\"Day\": {\"colors\": {\"accent\": \"\(color)\"}, \"fonts\": {}, \"isDark\": false}}" }
        try write("page.loom", """
        import parts from "./parts.loom"
        state name = ""
        VStack { parts.Tile(); Svg("icon.svg").id("icon"); Header(); Bar(); Text(l10n("greeting")).id("greeting"); Text(name).id("name") }
        """)
        try write("parts.loom", #"component Tile() { Text("Old tile").id("tile") }"#)
        try write("icon.svg", square(4))
        try write("prelude.loom", #"component Header() { Text("Old header").id("header") }"#)
        try write("families/bars.loom", #"component Bar() { Text("Old bar").id("bar") }"#)
        try write("themes.json", theme("#ff0000"))
        try write("Localizable.strings", #""greeting" = "Old greeting";"#)
        try write("page.mock.json", #"{"state": {"name": "Old name"}}"#)
        try start("page.loom", ["--prelude", path("prelude.loom"), "--theme", path("themes.json")])
        XCTAssertEqual(try ["tile", "header", "bar", "greeting", "name"].map(text), ["Old tile", "Old header", "Old bar", "Old greeting", "Old name"])

        try save("parts.loom", #"component Tile() { Text("New tile").id("tile") }"#)
        try save("prelude.loom", #"component Header() { Text("New header").id("header") }"#)
        try save("families/bars.loom", #"component Bar() { Text("New bar").id("bar") }"#)
        try save("Localizable.strings", #""greeting" = "New greeting";"#)
        try save("page.mock.json", #"{"state": {"name": "New name"}}"#)
        XCTAssertEqual(try ["tile", "header", "bar", "greeting", "name"].map(text), ["New tile", "New header", "New bar", "New greeting", "New name"])

        XCTAssertEqual(page?.ink("accent"), Ink(rgb: 0xff0000))
        try save("themes.json", theme("#00ff00"))
        XCTAssertEqual(page?.ink("accent"), Ink(rgb: 0x00ff00))

        let vectors = page?.document.vectors
        try save("icon.svg", square(8))
        XCTAssertNotEqual(page?.document.vectors, vectors)
        XCTAssertEqual(notes, [])
    }

    func testAModuleThatIsMissingOrBrokenIsWaitedFor() throws {
        try write("page.loom", #"VStack { Text("Old").id("tile") }"#)
        try start()
        try save("page.loom", "import parts from \"./parts.loom\"\nVStack { parts.Tile() }")
        XCTAssertEqual(notes.count, 1)
        try save("parts.loom", "component Tile() {\n  Text(\n}")
        XCTAssertEqual(notes.count, 2)
        XCTAssertTrue(notes[1].hasPrefix(path("parts.loom") + ":"), notes[1])
        XCTAssertEqual(try text("tile"), "Old")
        try save("parts.loom", #"component Tile() { Text("New").id("tile") }"#)
        XCTAssertEqual(try text("tile"), "New")
        XCTAssertEqual(notes.count, 2)
    }

    func testTheModulesAreStillFollowedAfterABrokenEditIsUndone() throws {
        let source = "import parts from \"./parts.loom\"\nVStack { parts.Tile() }"
        try write("page.loom", source)
        try write("parts.loom", #"component Tile() { Text("Old").id("tile") }"#)
        try start()
        let old = page
        try save("page.loom", "VStack {")
        XCTAssertEqual(notes.count, 1)
        try save("page.loom", source)
        XCTAssertTrue(page === old)
        try save("parts.loom", #"component Tile() { Text("New").id("tile") }"#)
        XCTAssertEqual(try text("tile"), "New")
        XCTAssertEqual(notes.count, 1)
    }

    func testTheScreenWorksWhileAnEditIsCompiledAndALaterEditIsNotLost() throws {
        try write("page.loom", Self.counter("Old"))
        try start()
        holdsCompiles = true
        try save("page.loom", Self.counter("Second"))
        XCTAssertEqual(held.count, 1)
        try tap("add")
        XCTAssertEqual(try text("label"), "Old 1")
        try save("page.loom", Self.counter("Third"))
        XCTAssertEqual(held.count, 1, "one compile at a time")
        holdsCompiles = false
        held[0]()
        draw()
        XCTAssertEqual(try text("label"), "Third 1")
    }

    func testACompileDoesNotKeepAScreenThatWasClosed() throws {
        try write("page.loom", Self.counter("Page", #"on show() { emit("open", "card") }"#))
        try write("card.loom", "meta presentation = \"modal\"\n" + Self.counter("Card"))
        try start()
        XCTAssertEqual(page?.send("show"), true)
        draw()
        weak var card = top
        holdsCompiles = true
        try save("card.loom", "meta presentation = \"modal\"\n" + Self.counter("New card"))
        XCTAssertEqual(held.count, 1)
        XCTAssertTrue(Desktop.close())
        draw()
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        draw()
        XCTAssertNil(card, "the thread that compiles must not be the last to let go of a screen")
        held[0]()
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(notes, [])
    }

    func testAnErrorIsPrintedOnceForEachDocument() throws {
        try write("page.loom", Self.counter("Page", #"on show() { emit("open", "card") }"#))
        try write("card.loom", "meta presentation = \"modal\"\n" + Self.counter("Card"))
        try write("prelude.loom", #"component Header() { Text("Header") }"#)
        try start("page.loom", ["--prelude", path("prelude.loom")])
        XCTAssertEqual(page?.send("show"), true)
        draw()
        try save("card.loom", "VStack {")
        XCTAssertEqual(notes.count, 1)
        for title in ["One", "Two"] { try save("prelude.loom", "component Header() { Text(\"\(title)\") }") }
        XCTAssertEqual(notes.count, 1, "the page compiles, the card has the same error")
        XCTAssertEqual(try element("label", in: top).style.text, "Card 0")
    }

    func testAFamilyAddedToThePreludeIsRead() throws {
        try write("page.loom", "VStack { Bar() }")
        try write("prelude.loom", "")
        try write("families/bars.loom", #"component Bar() { Text("Bar").id("bar") }"#)
        try start("page.loom", ["--prelude", path("prelude.loom")])
        try write("families/tiles.loom", #"component Tile() { Text("Tile").id("tile") }"#)
        try save("page.loom", "VStack { Bar(); Tile() }")
        XCTAssertEqual(try text("tile"), "Tile")
        XCTAssertEqual(notes, [])
    }

    func testAddedRemovedAndSecretSlots() throws {
        try write("page.loom", """
        state name = "Ann"
        state gone = 1
        state password = ""
        VStack {
            Text(name).id("name")
            TextField("Password", text: $password).secure().id("password")
            Rect().frame(width: 60, height: 30).onTap { name = "Bob"; gone = 7; password = "secret" }.id("set")
        }
        """)
        try start()
        try tap("set")
        XCTAssertEqual(page?.runtime.value(of: "password"), "secret")
        try save("page.loom", """
        state name = "Ann"
        state added = "fresh"
        state password = ""
        VStack { Text(name).id("name"); Text(added).id("added"); TextField("Password", text: $password).secure().id("password") }
        """)
        XCTAssertEqual(try [text("name"), text("added")], ["Bob", "fresh"])
        XCTAssertNil(page?.runtime.value(of: "gone"))
        XCTAssertEqual(page?.runtime.value(of: "password"), "")
        XCTAssertEqual(notes, [])
    }

    func testAMockEditChangesOnlyTheSlotsItNames() throws {
        try write("page.loom", """
        state first = ""
        state second = ""
        state third = ""
        state fourth = ""
        VStack { Text("\\(first) \\(second) \\(third) \\(fourth)").id("label"); Rect().frame(width: 60, height: 30).onTap { first = "tapped"; second = "tapped"; third = "tapped"; fourth = "tapped" }.id("set") }
        """)
        try write("page.mock.json", #"{"state": {"first": "a", "second": "b"}, "update": {"third": "c", "fourth": "d"}}"#)
        try start()
        draw()
        XCTAssertEqual(try text("label"), "a b c d")
        try tap("set")
        try save("page.mock.json", #"{"state": {"first": "a", "second": "B"}, "update": {"third": "c", "fourth": "D"}}"#)
        draw()
        XCTAssertEqual(try text("label"), "tapped B tapped D")
        try save("page.mock.json", #"{"state": {"first": "#)
        XCTAssertEqual(notes.count, 1)
        XCTAssertEqual(try text("label"), "tapped B tapped D")
    }

    func testAListKeepsItsFirstRowAndOtherScrollsTheirOffset() throws {
        func source(_ header: Int, _ row: Int) -> String {
            """
            VStack(spacing: 0) {
                ScrollView { VStack(spacing: 0) {
                    Rect().frame(height: \(header))
                    List(spacing: 0) { for i in range(200) key i { Rect().frame(height: \(row) + i % 3).id("row-\\(i)") } }
                } }.frame(height: 300).fillWidth()
                ScrollView { Rect().frame(height: 900) }.id("side").frame(height: 100).fillWidth()
                ScrollView(.horizontal) { HStack { Rect().frame(width: 2000, height: 30) } }.id("strip").fillWidth()
                Spacer()
            }.fillWidth().fillHeight()
            """
        }
        func rowOffset(_ id: String) throws -> CGFloat { try XCTUnwrap(page).absoluteFrame(element(id)).minY }
        try write("page.loom", source(50, 40))
        try start()
        for (y, dx, dy) in [(100, 0, -4000), (350, 0, -250), (410, -300, 0)] as [(Float, Float, Float)] {
            scroll(200, y, dx, dy, true)
            for _ in 0..<40 { draw() }
        }
        let list = try XCTUnwrap(page?.runtime.root.children.first), shown = list.scrollOffset.y
        XCTAssertGreaterThan(shown, 1000)
        var first = ""
        list.forEachDescendant { if first.isEmpty, $0.style.id.hasPrefix("row-"), let y = try? rowOffset($0.style.id), y + $0.frame.height > 1 { first = $0.style.id } }
        let place = try rowOffset(first), side = try element("side").scrollOffset, strip = try element("strip").scrollOffset
        XCTAssertGreaterThan(side.y, 0)
        XCTAssertGreaterThan(strip.x, 0)

        try save("page.loom", source(90, 52))
        XCTAssertEqual(try rowOffset(first), place, accuracy: 0.6)
        XCTAssertNotEqual(page?.runtime.root.children.first?.scrollOffset.y, shown)
        XCTAssertEqual(try element("side").scrollOffset, side)
        XCTAssertEqual(try element("strip").scrollOffset, strip)
    }

    func testTheFocusedFieldKeepsItsFocusAndSelection() throws {
        func source(_ title: String, _ field: String) -> String {
            """
            state query = ""
            VStack { Text("\(title) \\(focusedField)").id("title"); TextField("Search", text: $query).id("\(field)") }
            """
        }
        try write("page.loom", source("Old", "query"))
        try start()
        try tap("query")
        try XCTUnwrap(page).type("hello world")
        draw()
        page?.fieldSelection = 2..<7
        try save("page.loom", source("New", "query"))
        XCTAssertEqual(try text("title"), "New query")
        XCTAssertEqual(page.flatMap { $0.drawsRustPage ? $0.activeEditor?.text : $0.painter.field?.edit.text }, "hello world")
        XCTAssertEqual(page?.fieldSelection, 2..<7)
        try XCTUnwrap(page).type("y")
        draw()
        XCTAssertEqual(page?.runtime.value(of: "query"), "heyorld")

        try save("page.loom", source("Other", "renamed"))
        XCTAssertEqual(try text("title"), "Other ")
        XCTAssertNil(page?.editorSession)
        XCTAssertEqual(page?.runtime.value(of: "query"), "heyorld")
    }

    func testAnOpenCardStaysOverAReloadedPageAndReloadsItself() throws {
        func card(_ label: String) -> String { "meta presentation = \"modal\"\nmeta title = \"\(label)\"\n" + Self.counter(label) }
        let open = #"on show() { emit("open", "card") }"#
        try write("page.loom", Self.counter("Page", open))
        try write("card.loom", card("Card"))
        try start()
        XCTAssertEqual(page?.send("show"), true)
        draw()
        try tap("add")
        let opened = top
        XCTAssertEqual(try element("label", in: top).style.text, "Card 1")

        try save("page.loom", Self.counter("New page", open))
        XCTAssertEqual(Desktop.layers.count, 2)
        XCTAssertTrue(top === opened)
        XCTAssertEqual(try text("label"), "New page 0")
        XCTAssertTrue(Desktop.stage?.embeddedScreens.contains { $0 === page } == true, "the new page is drawn under the card")

        let under = page
        try save("card.loom", card("New card"))
        XCTAssertTrue(page === under)
        XCTAssertFalse(top === opened)
        XCTAssertEqual(try element("label", in: top).style.text, "New card 1")
        XCTAssertEqual(top?.send("missing"), false)
        XCTAssertTrue(Desktop.close())
        draw()
        XCTAssertEqual(page?.send("show"), true)
        draw()
        XCTAssertEqual(try element("label", in: top).style.text, "New card 0")
        XCTAssertEqual(notes, [])
    }

    private func openMovingCard() throws -> String {
        PressFades.areInstant = false
        let open = #"on show() { emit("open", "card") }"#
        try write("page.loom", Self.counter("Page", open))
        try write("card.loom", "meta presentation = \"modal\"\n" + Self.counter("Card"))
        try start()
        XCTAssertEqual(page?.send("show"), true)
        draw()
        return open
    }

    func testAnOpenPageShowsItsEditUnderTheSameBar() throws {
        let open = #"on show() { emit("open", "next") }"#
        func source(_ title: String, _ label: String) -> String { "title \"\(title)\"\nmeta done = \"Save\"\n" + Self.counter(label) }
        try write("page.loom", "title \"Chats\"\n" + Self.counter("Page", open))
        try write("next.loom", source("Next", "Next"))
        try start()
        XCTAssertEqual(page?.send("show"), true)
        for _ in 0..<40 { draw() }
        try tap("add")
        func bar(_ id: String) -> Element? { Desktop.holder(of: id)?.element(withId: id) }
        XCTAssertEqual(bar("navigation.title")?.style.text, "Next")

        try save("next.loom", source("New title", "New next"))
        draw()
        XCTAssertEqual(try element("label", in: top).style.text, "New next 1")
        XCTAssertEqual(bar("navigation.title")?.style.text, "New title")
        XCTAssertNotNil(bar("navigation.back"))
        XCTAssertNotNil(bar("navigation.action.done"))
        XCTAssertTrue(Desktop.stage?.embeddedScreens.contains { $0 === top } == true, "the window of the page draws the new document")
        XCTAssertEqual(top?.placement.apply(.zero).x, 0, "the page does not slide in again")

        try save("page.loom", "title \"Chats\"\n" + Self.counter("New page", open))
        XCTAssertEqual(try element("label", in: top).style.text, "New next 1")
        XCTAssertTrue(Desktop.close())
        for _ in 0..<40 { draw() }
        XCTAssertEqual(try text("label"), "New page 0")
        XCTAssertEqual(notes, [])
    }

    private var rise: CGFloat? { Desktop.card?.rise }

    func testAnOpenCardDoesNotOpenAgainWhenItIsReloaded() throws {
        _ = try openMovingCard()
        for _ in 0..<5 { draw() }
        let moving = try XCTUnwrap(rise)
        XCTAssertGreaterThan(moving, 0)
        try save("card.loom", "meta presentation = \"modal\"\n" + Self.counter("New card"))
        XCTAssertEqual(try element("label", in: top).style.text, "New card 0")
        XCTAssertLessThan(try XCTUnwrap(rise), moving, "the card goes on from where it was")
        for _ in 0..<60 { draw() }
        XCTAssertEqual(rise, 0)
        try save("card.loom", "meta presentation = \"modal\"\n" + Self.counter("Last card"))
        XCTAssertEqual(try element("label", in: top).style.text, "Last card 0")
        XCTAssertEqual(rise, 0, "a card at rest stays at rest")
    }

    func testAClosingCardGoesOnClosingOverAReloadedPage() throws {
        let open = try openMovingCard()
        for _ in 0..<60 { draw() }
        XCTAssertTrue(Desktop.close())
        draw()
        XCTAssertEqual(Desktop.leaving, 1)
        let old = page
        try save("page.loom", Self.counter("New page", open))
        XCTAssertFalse(page === old)
        XCTAssertEqual(Desktop.leaving, 1)
        for _ in 0..<60 { draw() }
        XCTAssertEqual(Desktop.leaving, 0)
        XCTAssertEqual(try text("label"), "New page 0")
    }

    func testAPopoverStaysAtItsControlOfTheReloadedPage() throws {
        func source(_ gap: Int, _ id: String) -> String {
            "VStack(spacing: 0, alignment: .leading) { Rect().frame(width: 10, height: \(gap)); Rect().frame(width: 60, height: 30).onTap { emit(\"open\", \"tip\") }\(id); Spacer() }.fillWidth().fillHeight()"
        }
        try write("tip.loom", "meta presentation = \"popover\"\nmeta width = 200\nmeta height = 100\nText(\"Tip\").id(\"tip\")")
        try write("page.loom", source(20, ".id(\"anchor\")"))
        try start()
        try tap("anchor")
        let before = try XCTUnwrap(Desktop.card?.box)
        try save("page.loom", source(70, ".id(\"anchor\")"))
        draw()
        XCTAssertEqual(Desktop.card?.box, before.offsetBy(dx: 0, dy: 50))
        try save("page.loom", source(20, ""))
        XCTAssertNil(Desktop.card, "its control is gone")

        try write("page.loom", source(20, ""))
        mouse(0, 5, 35, 0, 1, 0)
        for kind: UInt32 in 1...2 { mouse(kind, 5, 35, 0, 1, 0) }
        draw()
        let nameless = try XCTUnwrap(Desktop.card?.box)
        try save("page.loom", source(70, ""))
        draw()
        XCTAssertEqual(Desktop.card?.box, nameless, "a control without an id can't be found again")
    }

    func testACardFollowsTheThemeOfItsPage() throws {
        try write("page.loom", Self.counter("Page", #"on show() { emit("open", "card") }"#))
        try write("page.mock.json", #"{"theme": "dark"}"#)
        try write("card.loom", "meta presentation = \"modal\"\n" + Self.counter("Card"))
        try start()
        XCTAssertEqual(page?.send("show"), true)
        draw()
        let ink = top?.ink("background")
        try save("card.loom", "meta presentation = \"modal\"\n" + Self.counter("New card"))
        XCTAssertEqual(top?.ink("background"), ink)
        XCTAssertEqual(try element("label", in: top).style.text, "New card 0")
    }

    func testEveryWindowShowsItsOwnEdits() throws {
        try write("page.loom", Self.counter("Page", #"on show() { emit("openWindow", "second") }"#))
        try write("page.mock.json", #"{"theme": "dark"}"#)
        try write("second.loom", Self.counter("Second"))
        try start()
        try tap("add")
        XCTAssertEqual(page?.send("show"), true)
        let other = try XCTUnwrap(Desktop.windows.values.first { $0.id != 0 })
        func label() throws -> String { try element("label", in: other.layers.first?.screen).style.text }
        other.perform { draw() }
        try other.perform { try tap("add") }
        let ink = other.layers.first?.screen.ink("background"), first = page, opened = other.layers.first?.screen
        XCTAssertEqual(ink, first?.ink("background"))
        try write("second.loom", Self.counter("New second"))
        reload()
        other.perform { draw() }
        XCTAssertEqual(try label(), "New second 1")
        XCTAssertEqual(other.layers.first?.screen.ink("background"), ink)
        XCTAssertTrue(page === first)
        XCTAssertFalse(other.layers.first?.screen === opened)
        XCTAssertTrue(Desktop.window === Desktop.main)
        try save("page.loom", Self.counter("New page"))
        XCTAssertEqual(try text("label"), "New page 1")
        try other.perform { try tap("add") }
        XCTAssertEqual(try label(), "New second 2")
        other.ended()
        Desktop.windows[other.id] = nil
        try save("second.loom", Self.counter("Closed", "let ="))
        XCTAssertEqual(notes, [])
    }

    func testAnUnchangedFileIsNotOpenedAgain() throws {
        try write("page.loom", Self.counter("Old"))
        try start()
        let old = page
        try save("page.loom", Self.counter("Old"))
        XCTAssertTrue(page === old)
        try save("page.loom", Self.counter("Old") + "\n")
        XCTAssertTrue(page === old, "the document is the same")
    }

    func testNothingIsKeptOrFollowedWithoutWatch() throws {
        try write("page.loom", Self.counter("Old"))
        Desktop.screen = try Desktop.start(with: Screen(Options([path("page.loom")])))
        XCTAssertNil(page?.cache)
        XCTAssertNil(Desktop.layersChanged)
    }

    func testTheTimerFindsAnEditByItself() throws {
        try write("page.loom", Self.counter("Old"))
        try Desktop.follow(Desktop.start(with: Screen(Options([path("page.loom"), "--watch"]))))
        draw()
        try write("page.loom", Self.counter("New"))
        let end = Date().addingTimeInterval(10)
        while try text("label") != "New 0", Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            draw()
        }
        XCTAssertEqual(try text("label"), "New 0")
    }

    func testWatchNeedsAWindow() throws {
        try write("page.loom", "Rect()")
        for option in [["--shot", "a.png"], ["--bench", "chat", "--json", "a.json"]] {
            XCTAssertThrowsError(try Options([path("page.loom"), "--watch"] + option)) { XCTAssertEqual("\($0)", "--watch cannot be combined with \(option[0])") }
        }
        XCTAssertEqual(try Options([path("page.loom"), "--watch"]).sibling("page")?.watch, true)
        XCTAssertEqual(try Options([path("page.loom")]).sibling("page")?.watch, false)
    }
}
