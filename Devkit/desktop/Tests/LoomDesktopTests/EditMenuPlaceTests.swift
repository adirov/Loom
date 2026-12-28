#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class EditMenuPlaceTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 420, height: 260) }

    override func tearDown() {
        Desktop.leaveStage()
        super.tearDown()
    }

    private func window(_ source: String, around child: Screen, _ size: CGSize? = nil) throws -> Screen {
        prepareDesktopText()
        let window = try make(source)
        window.embedded = { $0 == "field" ? child : nil }
        window.frame(size ?? self.size, scale: 1, time: 0)
        return window
    }

    private func click(_ screen: Screen, _ p: CGPoint, button: UInt32 = 0) {
        screen.move(p, held: false)
        screen.click(p, button: button)
    }

    private func middle(_ command: EditMenu.Command, of screen: Screen) throws -> CGPoint {
        let row = try XCTUnwrap(screen.openMenu?.rows.first { $0.command == command }).frame
        return CGPoint(x: row.midX, y: row.midY)
    }

    private func press(_ name: String, modifiers: UInt32 = 0) throws { key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name))), modifiers) }

    private func searchField(at origin: CGPoint) throws -> (stage: DesktopStage, field: LoomSearchField, screen: Screen) {
        prepareDesktopText()
        DesktopStage.install()
        let icon = try XCTUnwrap(LoomBitmap.image([UInt8](repeating: 0, count: 16), width: 2, height: 2, bytesPerRow: 8, space: LoomRasterSpace.sRGB))
        let field = LoomSearchField(frame: CGRect(x: 0, y: 0, width: 200, height: 30), style: .init(background: .clear, searchImage: icon, clearImage: icon, placeholder: "Search", textColor: .black, placeholderColor: .black))
        let view = field.makeLoomPresentation(document: try LoomCompiler.compile("""
        state width = 200
        state height = 30
        state facts = [:]
        on searchChrome(value, animated) { facts = value }
        on searchPointerDown(x, y) { }
        on searchPointerUp(x, y) { emit("searchFocus") }
        Media("search.editor").frame(width: 200, height: 18)
        """))
        view.frame = CGRect(origin: origin, size: CGSize(width: 200, height: 30))
        let window = LoomViewWindow(size: size)
        window.root.addSubview(view)
        let stage = try DesktopStage(window, title: "Search")
        stage.show()
        field.setString("hello")
        field.change(state: .focus, animated: false)
        draw()
        draw()
        func editor(_ screen: Screen) -> Screen? { screen.painter.field != nil ? screen : screen.nestedScreens.lazy.compactMap(editor).first }
        return (stage, field, try XCTUnwrap(editor(stage.screen)))
    }

    private func draw() { frame(Float(size.width), Float(size.height), 1, LoomHostClock.now) }

    func testTheMenuOfASearchFieldIsWholeInTheWindow() throws {
        for origin in [CGPoint(x: 60, y: 60), CGPoint(x: 220, y: 230)] {
            let (stage, field, screen) = try searchField(at: origin)
            defer { withExtendedLifetime(field) {} }
            for kind: UInt32 in 1...2 { mouse(kind, Float(origin.x + 180), Float(origin.y + 14), 1, 1, 0) }
            draw()
            let menu = try XCTUnwrap(screen.openMenu)
            XCTAssertEqual(menu.rows.map(\.command), EditMenu.Command.editing)
            XCTAssertTrue(CGRect(origin: .zero, size: size).contains(menu.frame))
            XCTAssertEqual(menu.rows.first?.frame.height, 26)
            XCTAssertEqual(stage.screen.accessNodes().map(\.frame), menu.rows.map(\.frame))
            let all = try middle(.selectAll, of: screen)
            XCTAssertFalse(CGRect(origin: origin, size: CGSize(width: 200, height: 30)).contains(all))
            mouse(0, Float(all.x), Float(all.y), 0, 1, 0)
            XCTAssertEqual(screen.openMenu?.selected, .selectAll)
            for kind: UInt32 in 1...2 { mouse(kind, Float(all.x), Float(all.y), 0, 1, 0) }
            XCTAssertNil(screen.openMenu)
            XCTAssertEqual(screen.painter.field?.edit.selected, "hello")
        }
    }

    func testTheMenuOfASearchFieldIsInTheLanguageOfTheViewThatShowsIt() throws {
        let (stage, field, _) = try searchField(at: CGPoint(x: 60, y: 20)), view = field.makeLoomPresentation(document: Document(nodes: []))
        for word in ["Ausschneiden", "Вырезать"] {
            view.update(context: LoomUIContext(theme: .light, localize: { $0 == "uRl-iY-unG.title" ? word : $0 }))
            draw()
            for kind: UInt32 in 1...2 { mouse(kind, 80, 35, 1, 1, 0) }
            XCTAssertEqual(stage.screen.accessNodes().map(\.label), ["Undo", "Redo", word, "Copy", "Paste", "Delete", "Select All"])
            try press("escape")
        }
    }

    func testPastingWithTheKeyboardClosesTheMenuBeforeTheNextLetter() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 60))
        defer { withExtendedLifetime(field) {} }
        let editor = try XCTUnwrap(screen.painter.field)
        editor.edit.select(0..<5)
        for kind: UInt32 in 1...2 { mouse(kind, 80, 75, 1, 1, 0) }
        XCTAssertTrue(stage.screen.showsMenu)
        stage.screen.paste("Anna")
        draw()
        XCTAssertEqual(editor.edit.text, "Anna")
        XCTAssertFalse(stage.screen.showsMenu)
        stage.screen.edit(0, session: editor.session, range: nil, text: "s", selected: nil)
        XCTAssertEqual(editor.edit.text, "Annas")
    }

    func testTheKeysOfTheMenuLeaveTheSearchFieldAlone() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 60))
        defer { withExtendedLifetime(field) {} }
        screen.painter.field?.edit.select(0..<5)
        for kind: UInt32 in 1...2 { mouse(kind, 80, 75, 1, 1, 0) }
        try press("down")
        XCTAssertEqual(screen.openMenu?.selected, .cut)
        try press("enter", modifiers: 1)
        XCTAssertEqual(screen.openMenu?.selected, .cut)
        try press("escape")
        XCTAssertFalse(stage.screen.showsMenu)
        XCTAssertEqual(screen.painter.field?.edit.selected, "hello")
        for kind: UInt32 in 1...2 { mouse(kind, 80, 75, 1, 1, 0) }
        try press("down")
        try press("enter")
        XCTAssertFalse(stage.screen.showsMenu)
        XCTAssertEqual(screen.painter.field?.edit.text, "")
    }

    private func menu(over under: LoomHostView) throws -> (stage: DesktopStage, field: LoomSearchField, screen: Screen) {
        let shown = try searchField(at: CGPoint(x: 60, y: 20))
        under.frame = CGRect(x: 0, y: 60, width: 420, height: 200)
        shown.stage.window.root.addSubview(under)
        draw()
        for kind: UInt32 in 1...2 { mouse(kind, 80, 35, 1, 1, 0) }
        XCTAssertNotNil(shown.screen.openMenu)
        return shown
    }

    private func click(_ p: CGPoint) {
        mouse(0, Float(p.x), Float(p.y), 0, 1, 0)
        mouse(1, Float(p.x), Float(p.y), 0, 1, 0)
        mouse(0, Float(p.x) + 1, Float(p.y), 1, 1, 0)
        mouse(2, Float(p.x) + 1, Float(p.y), 0, 1, 0)
    }

    private func listener() throws -> (view: LoomView, heard: () -> [LoomEventKind]) {
        let view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, trust: .app)
        var kinds: [LoomEventKind] = []
        view.onHostPrimaryPointer = { event, _ in
            kinds.append(event.eventKind)
            return true
        }
        view.onHostScrollWheel = { event in
            kinds.append(event.eventKind)
            return true
        }
        return (view, { kinds })
    }

    func testAViewThatTakesReleasesLeavesThemToTheMenuOverIt() throws {
        let magnified = LoomMagnifyView(LoomHostView(frame: CGRect(x: 0, y: 0, width: 420, height: 200)), contentSize: CGSize(width: 420, height: 200))
        let (view, heard) = try listener()
        for under in [magnified, view] as [LoomHostView] {
            let (_, field, screen) = try menu(over: under)
            defer { withExtendedLifetime(field) {} }
            click(try middle(.selectAll, of: screen))
            XCTAssertNil(screen.openMenu)
            XCTAssertEqual(screen.painter.field?.edit.selected, "hello")
        }
        XCTAssertEqual(heard(), [])
    }

    func testAPressThatClosesAMenuReachesNoViewAndTheNextOneDoes() throws {
        let (view, heard) = try listener(), (stage, field, screen) = try menu(over: view)
        defer { withExtendedLifetime(field) {} }
        scroll(400, 250, 0, -20, true)
        XCTAssertNotNil(screen.openMenu)
        click(CGPoint(x: 400, y: 250))
        XCTAssertFalse(stage.screen.showsMenu)
        XCTAssertEqual(heard(), [])
        click(CGPoint(x: 400, y: 250))
        XCTAssertEqual(heard(), [.primaryDown, .primaryDragged, .primaryUp])
    }

    func testAPressWhoseReleaseWasLostDoesNotHoldBackTheNextOne() throws {
        let (view, heard) = try listener(), (stage, field, _) = try menu(over: view)
        defer { withExtendedLifetime(field) {} }
        mouse(1, 400, 250, 0, 1, 0)
        XCTAssertFalse(stage.screen.showsMenu)
        for kind: UInt32 in 1...2 { mouse(kind, 400, 250, 0, 1, 0) }
        XCTAssertEqual(heard(), [.primaryDown, .primaryUp])
    }

    func testAViewUnderTheMenuTakesNeitherItsPressesNorItsKeys() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 20))
        defer { withExtendedLifetime(field) {} }
        let under = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight().onTap { emit(\"tapped\") }"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 60, width: 420, height: 200), trust: .app)
        var tapped = 0
        under.onEmit = { _, _ in tapped += 1 }
        stage.window.root.addSubview(under)
        draw()
        let editor = LoomTypesetEditor(attributes: [.font: LoomFont.systemFont(ofSize: 15)])
        editor.attach(to: under)
        draw()
        for kind: UInt32 in 1...2 { mouse(kind, 80, 35, 1, 1, 0) }
        let all = try middle(.selectAll, of: screen)
        XCTAssertTrue(under.frame.contains(all))
        for kind: UInt32 in 1...2 { mouse(kind, Float(all.x), Float(all.y), 0, 1, 0) }
        XCTAssertEqual(screen.painter.field?.edit.selected, "hello")
        XCTAssertFalse(stage.isTyping)
        for kind: UInt32 in 1...2 { mouse(kind, 80, 35, 1, 1, 0) }
        for kind: UInt32 in 1...2 { mouse(kind, 400, 250, 0, 1, 0) }
        XCTAssertNil(screen.openMenu)
        XCTAssertNotNil(screen.painter.field)
        XCTAssertEqual(tapped, 0)
    }

    func testAScaledMirroredOrScrolledViewOpensTheMenuUnderThePointer() throws {
        let name = "state text = \"word\"\nTextField(\"Name\", text: $text).fillWidth().fillHeight()"
        let places = [
            "Media(\"field\").frame(width: 100, height: 30).scale(1.5).margin(leading: 40, top: 40)",
            "Media(\"field\").frame(width: 100, height: 30).scale(0.5).margin(leading: 0, top: 10)",
            "Media(\"field\").frame(width: 100, height: 30).scaleX(-1)",
            "ScrollView { VStack(spacing: 0) { Rect().frame(width: 100, height: 40); Media(\"field\").frame(width: 100, height: 30); Rect().frame(width: 100, height: 900) } }.id(\"list\").frame(width: 100, height: 200)",
        ]
        for place in places {
            let field = try make(name), window = try window("ZStack(alignment: .topLeading) { \(place) }.fillWidth().fillHeight()", around: field)
            try XCTUnwrap(window.runtime.root).children.first?.scrollOffset.y = 20
            window.frame(size, scale: 1, time: 1)
            let p = field.placement.apply(CGPoint(x: 50, y: 15))
            click(window, p, button: 1)
            let menu = try XCTUnwrap(field.openMenu, place)
            XCTAssertEqual(menu.anchor.x, p.x, accuracy: 0.01, place)
            XCTAssertEqual(menu.anchor.y, p.y, accuracy: 0.01, place)
            XCTAssertEqual(menu.frame.size, CGSize(width: 160, height: 210), place)
            click(window, try middle(.selectAll, of: field))
            XCTAssertEqual(field.painter.field?.edit.selected, "word", place)
        }
    }

    func testTheMenuFitsAWindowLowerThanItself() throws {
        let field = try make("TextField(\"Name\")"), low = CGSize(width: 150, height: 150)
        let window = try window("VStack { Media(\"field\").frame(width: 140, height: 30) }", around: field, low)
        click(window, field.placement.apply(CGPoint(x: 50, y: 15)), button: 1)
        let menu = try XCTUnwrap(field.openMenu)
        XCTAssertTrue(CGRect(origin: .zero, size: low).insetBy(dx: -0.01, dy: -0.01).contains(menu.frame))
        XCTAssertEqual(menu.rows.count, 7)
        window.frame(low, scale: 1, time: 1)
        XCTAssertNotNil(field.openMenu)
        XCTAssertEqual(EditMenu(at: .zero, enabled: [.paste], in: CGSize(width: 200, height: 90)).rows.first?.frame.height, 16)
    }

    func testTheMenuClosesWithItsView() throws {
        let field = try make("TextField(\"Name\")")
        let window = try window("state shown = true\nZStack { if shown { Media(\"field\").frame(width: 100, height: 30) } }", around: field)
        click(window, field.placement.apply(CGPoint(x: 50, y: 15)), button: 1)
        window.frame(size, scale: 1, time: 1)
        XCTAssertTrue(window.scroll(CGPoint(x: 5, y: 5), dx: 0, dy: 10, precise: false))
        XCTAssertNotNil(field.openMenu)
        window.runtime.set("shown", .bool(false))
        window.frame(size, scale: 1, time: 2)
        XCTAssertFalse(window.showsMenu)
    }

    func testARemovedViewTakesItsMenuWithIt() throws {
        for release in [false, true] {
            for name in ["enter", "escape", "down", "a"] {
                var (stage, field, screen): (DesktopStage, LoomSearchField?, Screen?) = try searchField(at: CGPoint(x: 60, y: 60))
                weak var owner = screen
                for kind: UInt32 in 1...2 { mouse(kind, 80, 75, 1, 1, 0) }
                try press("down")
                XCTAssertTrue(stage.screen.showsMenu)
                var asked = 0
                LoomHostMotion.onNeedsFrame = { asked += 1 }
                stage.window.root.subviews.forEach { $0.removeFromSuperview() }
                if release { (field, screen) = (nil, nil) }
                try press(name)
                draw()
                XCTAssertFalse(stage.screen.showsMenu)
                XCTAssertNil(stage.screen.painter.menu)
                XCTAssertTrue(stage.screen.accessNodes().allSatisfy { $0.role != .menuItem })
                draw()
                try press(name)
                XCTAssertFalse(stage.screen.showsMenu)
                withExtendedLifetime(field) {}
            }
        }
    }

    func testReleasingTheButtonOverACommandDoesNotChooseIt() throws {
        for top in stride(from: 0, through: 120, by: 10) {
            let field = try make("state text = \"word\"\nTextField(\"Name\", text: $text).fillWidth().fillHeight()"), low = CGSize(width: 200, height: 150)
            let window = try window("VStack(alignment: .leading) { Media(\"field\").frame(width: 100, height: 30).margin(leading: 20, top: \(top)) }", around: field, low)
            click(window, field.placement.apply(CGPoint(x: 60, y: 15)), button: 1)
            XCTAssertNotNil(field.openMenu, "\(top)")
            XCTAssertEqual(field.painter.field?.edit.selected, "")
        }
    }

    func testTheMenuWearsTheThemeOfItsView() throws {
        let field = try make("TextField(\"Name\")"), window = try window("VStack { Media(\"field\").frame(width: 100, height: 30) }", around: field)
        field.keepsTheme = true
        func card(_ name: String) throws -> Int {
            field.wear(try Palette(file: nil, name: name))
            window.frame(size, scale: 1, time: 1)
            click(window, field.placement.apply(CGPoint(x: 50, y: 15)), button: 1)
            let menu = try XCTUnwrap(field.openMenu)
            let picture = try paintedData(CGSize(width: 420, height: 260)) { _ in for time in [2.0, 4] { window.frame(CGSize(width: 420, height: 260), scale: 1, time: time) } }
            window.key("escape", modifiers: 0)
            return try XCTUnwrap(TestPNG.decode(picture)).rgb(Int(menu.frame.maxX) - 12, Int(menu.frame.minY) + 12).r
        }
        XCTAssertGreaterThan(try card("Day"), 200)
        XCTAssertLessThan(try card("Night"), 100)
    }

    func testTypingAndScrollingStayWithTheOpenMenu() throws {
        let field = try make("state text = \"word\"\nScrollView { VStack(spacing: 0) { TextField(\"Name\", text: $text).frame(width: 100, height: 30); Rect().frame(width: 100, height: 300) } }.fillWidth().fillHeight()")
        let window = try window("VStack { Media(\"field\").frame(width: 100, height: 60) }", around: field)
        click(window, field.placement.apply(CGPoint(x: 90, y: 15)), button: 1)
        let session = try XCTUnwrap(field.painter.field?.session), scroll = try XCTUnwrap(field.runtime.root.kind == .scroll ? field.runtime.root : field.runtime.root.children.first)
        XCTAssertEqual(scroll.kind, .scroll)
        window.edit(0, session: session, range: nil, text: "s", selected: nil)
        XCTAssertEqual(field.openMenu?.selected, .selectAll)
        XCTAssertEqual(field.painter.field?.edit.text, "word")
        XCTAssertTrue(field.scroll(CGPoint(x: 50, y: 40), dx: 0, dy: 20, precise: false))
        window.frame(size, scale: 1, time: 1)
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testEscapeClosesTheMenuBeforeTheWindowHearsIt() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 60))
        defer { withExtendedLifetime(field) {} }
        var heard = 0
        stage.window.router.setKey(try XCTUnwrap(LoomKeyNames.code(of: "escape")), with: self, priority: .modal) { _ in
            heard += 1
            return .invoked
        }
        for kind: UInt32 in 1...2 { mouse(kind, 80, 75, 1, 1, 0) }
        try press("escape")
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(heard, 0)
        try press("escape")
        XCTAssertEqual(heard, 1)
    }

    func testTheCopyMenuOfASmallViewCopies() throws {
        let copy = Screen.copy, text = try make("VStack(spacing: 0) { Text(\"Copyable\").onLink { }.id(\"text\") }.fillWidth().fillHeight()")
        defer { Screen.copy = copy }
        var copied: [String] = []
        Screen.copy = {
            copied.append($0)
            return true
        }
        let window = try window("VStack { Media(\"field\").frame(width: 100, height: 18) }", around: text)
        XCTAssertEqual(text.viewport, CGSize(width: 100, height: 18))
        let area = try XCTUnwrap(text.elementFrame("text")), p = text.placement.apply(CGPoint(x: area.midX, y: area.midY))
        click(window, p, button: 1)
        let all = try middle(.copy, of: text)
        XCTAssertTrue(CGRect(origin: .zero, size: size).contains(try XCTUnwrap(text.openMenu).frame))
        click(window, all)
        XCTAssertEqual(copied, ["Copyable"])
    }

    func testThePasswordOfAHostedFieldIsNotOffered() throws {
        let field = try make("state text = \"word\"\nTextField(\"Password\", text: $text).secure()")
        let window = try window("VStack { Media(\"field\").frame(width: 100, height: 30) }", around: field)
        click(window, field.placement.apply(CGPoint(x: 50, y: 15)), button: 1)
        field.painter.field?.edit.select(0..<4)
        window.key("escape", modifiers: 0)
        window.openFocusedMenu()
        XCTAssertEqual(field.openMenu?.enabled, [.paste, .delete])
        XCTAssertFalse(window.accessNodes().contains { $0.label.contains("word") })
    }
}
#endif
