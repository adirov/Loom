@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class SearchFieldTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 30) }
    private let text = CGPoint(x: 100, y: 15), button = CGPoint(x: 282, y: 15)

    private func click(_ screen: Screen, _ down: CGPoint, releasedAt up: CGPoint? = nil) {
        screen.click(down, to: up ?? down)
        screen.frame(size, scale: 1, time: 0)
    }

    private func type(_ screen: Screen, _ text: String) {
        for character in text {
            screen.type(String(character))
            screen.frame(size, scale: 1, time: 0)
        }
    }

    private func value(_ screen: Screen) -> String? {
        events = []
        screen.send("read")
        return events.last
    }

    private static let unbound = """
    VStack { SearchField("Search").onChange { emit("change", newValue) } }
    """

    private static func bound(_ query: String, _ options: String = "", chrome: Bool = true) -> String {
        """
        state query = "\(query)"
        on read() { emit("query", query) }
        VStack { SearchField("Search", text: $query, chrome: \(chrome))\(options) }
        """
    }

    func testThemeIconsTintOnlyTheMagnifierAndTokenClearButton() throws {
        let folder = try temporaryFolder()
        func icon(_ name: String, _ color: String) throws {
            let svg = "<svg width=\"16\" height=\"16\" viewBox=\"0 0 16 16\"><path d=\"M0 0H16V16H0Z\" fill=\"\(color)\"/></svg>"
            try Data(svg.utf8).write(to: folder.appendingPathComponent(name + ".svg"))
        }
        func shot(_ field: String) throws -> Data {
            let page = folder.appendingPathComponent("page.loom"), file = folder.appendingPathComponent("shot.png")
            try Data("state query = \"a\"\nVStack { \(field).frame(width: 300, height: 30) }".utf8).write(to: page)
            let options = try Options([page.path, "--icons", folder.path, "--size", "300x30", "--shot", file.path])
            XCTAssertTrue(try Desktop.run(Screen(options), options))
            return try Data(contentsOf: file)
        }
        let search = "SearchField(\"Find\", text: $query)", tinted = search + ".tint(.red)"
        let tokens = "TokenField(\"Find\", text: $query, tokens: [[\"id\": 1, \"title\": \"One\"]])"
        let plain = try shot(search), token = try shot(tokens)
        try icon("searchField", "#00ff00")
        let green = try shot(search), red = try shot(tinted)
        XCTAssertNotEqual(green, plain)
        try icon("searchField", "#0000ff")
        XCTAssertNotEqual(try shot(search), green)
        XCTAssertEqual(try shot(tinted), red)
        try icon("searchClear", "#00ff00")
        let clear = try shot(tinted), chip = try shot(tokens)
        XCTAssertNotEqual(clear, red)
        XCTAssertNotEqual(chip, token)
        try icon("searchClear", "#0000ff")
        XCTAssertNotEqual(try shot(tinted), clear)
        XCTAssertEqual(try shot(tokens), chip)
    }

    func testSpacesAroundTheQueryStayOutOfTheValue() throws {
        let screen = try open(Self.unbound)
        click(screen, text)
        type(screen, " new york ")
        XCTAssertEqual(events, ["n", "ne", "new", "new y", "new yo", "new yor", "new york"].map { "change " + $0 })
        XCTAssertEqual(screen.accessNodes().first?.value, "new york ")
    }

    func testABoundQueryKeepsTheSpaceBeingTyped() throws {
        let screen = try open(Self.bound(""))
        click(screen, text)
        type(screen, "new ")
        XCTAssertEqual(value(screen), "query new")
        type(screen, "york")
        XCTAssertEqual(value(screen), "query new york")
    }

    func testReturningToSearchKeepsTheSpaceBeforeTheNextWord() throws {
        let screen = try open(Self.bound("", ".id(\"search\")"))
        click(screen, text)
        type(screen, "new ")
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().first?.value, "new ")
        XCTAssertEqual(value(screen), "query new")
        XCTAssertTrue(screen.focus(on: "search"))
        screen.type("york")
        XCTAssertEqual(value(screen), "query new york")
    }

    func testAReplacementWhileAwayWinsOverTheDraft() throws {
        let screen = try open(Self.bound("", ".id(\"search\")"))
        click(screen, text)
        type(screen, "new ")
        screen.unfocus()
        screen.change(0) { $0.set("query", .string("other")) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "search"))
        XCTAssertEqual(screen.accessNodes().first?.value, "other")
    }

    func testUnboundSearchResumesWithoutReportingTheSameEditAgain() throws {
        let screen = try open(Self.unbound)
        click(screen, text)
        screen.type("hello")
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        click(screen, text)
        XCTAssertEqual(screen.accessNodes().first?.value, "hello")
        XCTAssertEqual(events, ["change hello"])
        screen.unfocus()
        click(screen, button)
        XCTAssertEqual(events, ["change hello", "change "])
        XCTAssertEqual(screen.accessNodes().first?.value, "")
    }

    func testEscapeClearsTheQueryAndEndsTheSearch() throws {
        let screen = try open(Self.unbound)
        click(screen, text)
        type(screen, "a")
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertFalse(screen.editing)
        click(screen, text)
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertFalse(screen.editing)
    }

    func testEscapeKeepsTheTextOfOtherFields() throws {
        let screen = try open("VStack { TextField(\"Name\").onChange { emit(\"change\", newValue) } }")
        click(screen, text)
        type(screen, "a ")
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events, ["change a", "change a "])
        XCTAssertFalse(screen.editing)
    }

    func testAccessibilityPressOpensSearchWithoutSubmittingIt() throws {
        let screen = try open(Self.bound("", ".onTap { emit(\"submit\") }"))
        let idle = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertTrue(idle.allowed.contains(.press))
        screen.perform(idle, .press, value: .nan, text: "")
        let editing = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertTrue(editing.focused)
        XCTAssertFalse(editing.allowed.contains(.press))
        XCTAssertTrue(events.isEmpty)
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(events, ["submit"])
    }

    func testAccessibilityCannotPressAFieldThatBecameDisabled() throws {
        let screen = try open("state locked = false\n" + Self.bound("", ".disabled(locked).onTap { emit(\"submit\") }"))
        let idle = try XCTUnwrap(screen.accessNodes().first)
        screen.change(0) { $0.set("locked", .bool(true)) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(try XCTUnwrap(screen.accessNodes().first).allowed.contains(.press))
        screen.perform(idle, .press, value: .nan, text: "")
        XCTAssertFalse(screen.editing)
        XCTAssertTrue(events.isEmpty)
    }

    func testTheClearButtonEmptiesTheQueryThenEndsTheSearch() throws {
        let screen = try open(Self.unbound)
        click(screen, button)
        XCTAssertTrue(screen.editing)
        type(screen, "a")
        click(screen, button, releasedAt: text)
        click(screen, text, releasedAt: button)
        XCTAssertEqual(events, ["change a"])
        click(screen, button)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertTrue(screen.editing)
        click(screen, button)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertFalse(screen.editing)
    }

    func testTheClearButtonLeavesAnIdleFieldIdle() throws {
        let screen = try open(Self.bound("cat"))
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
        XCTAssertFalse(screen.editing)
    }

    func testLeavingANonemptySearchGivesUpOnlyTheKeyboard() throws {
        let screen = try open(Self.bound("cat", ".id(\"search\").onFocus { emit(\"focus\", focused, responder, focusedField) }"))
        click(screen, text)
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(screen.editing)
        XCTAssertFalse(try XCTUnwrap(screen.accessNodes().first).focused)
        XCTAssertEqual(events, ["focus true true search", "focus true false "])
        click(screen, CGPoint(x: 18, y: 15))
        XCTAssertTrue(screen.editing)
        XCTAssertEqual(events.last, "focus true true search")
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events.last, "focus false false ")
    }

    func testClearingTheBindingClosesOnlyTheSearchWithoutAResponder() throws {
        let screen = try open("""
        state query = "cat"
        VStack {
            SearchField("First", text: $query).id("a").onFocus { emit("a", focused, responder) }
            SearchField("Second", text: $query).id("b").onFocus { emit("b", focused, responder) }
        }
        """)
        XCTAssertTrue(screen.focusInput(try XCTUnwrap(screen.element(withId: "a")), selectAll: false))
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(events, ["a true true", "a true false", "b true true"])
        screen.change(0) { $0.set("query", .string("")) }
        screen.frame(size, scale: 1, time: 0)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(events, ["a true true", "a true false", "b true true", "a false false"])
        XCTAssertEqual(screen.rustFieldElement?.style.id, "b")
        XCTAssertEqual(screen.accessNodes().filter(\.focused).map(\.value), [""])
    }

    func testClearingTheQueryWhileLeavingClosesTheSearchAtOnce() throws {
        for leave in [{ $0.endEditing() }, { $0.unfocus() }] as [(Screen) -> Void] {
            let screen = try open("on leave() { query = \"\" }\n" + Self.bound("cat", ".onFocus { emit(\"focus\", focused, responder) }"))
            click(screen, text)
            events = []
            screen.send("leave")
            leave(screen)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(events, ["focus false false"])
            XCTAssertEqual(screen.accessNodes().first?.value, "")
        }
    }

    func testTheTextLeftInARowStaysInThatRow() throws {
        let screen = try open("""
        ScrollView { List(spacing: 0) { for row in range(200) key row { SearchField("Search").frame(height: 30).accessibilityLabel(str(row)).onChange { emit("change", row, newValue) } } } }
        """)
        click(screen, text)
        screen.type("cat")
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().first { $0.role == .search }?.value, "cat")
        for turn in 1...150 {
            screen.scroll(text, dx: 0, dy: -20, precise: true)
            screen.frame(size, scale: 1, time: Double(turn))
            for node in screen.accessNodes() where node.role == .search {
                XCTAssertEqual(node.value, try XCTUnwrap(Int(node.label)) == 0 ? "cat" : "")
            }
        }
    }

    func testASecureSearchKeepsNoDraft() throws {
        let screen = try open(Self.bound("", ".secure().id(\"search\").onFocus { emit(\"focus\", focused, responder) }"))
        click(screen, text)
        type(screen, "pin ")
        let e = try XCTUnwrap(screen.input("search"))
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNil(screen.painter.texts.search(e))
        XCTAssertEqual(screen.painter.texts.text(e), "pin")
        XCTAssertEqual(events.last, "focus false false")
    }

    func testADisabledFieldKeepsItsQuery() throws {
        let screen = try open(Self.bound("cat", ".disabled(true)"))
        click(screen, button)
        XCTAssertEqual(value(screen), "query cat")
    }

    func testDisablingSearchCancelsAPressEvenIfReenabledBeforeRelease() throws {
        let screen = try open("state locked = false\n" + Self.bound("cat", ".disabled(locked)"))
        screen.down(button, button: 0, clicks: 1, modifiers: 0)
        for locked in [true, false] {
            screen.change(0) { $0.set("locked", .bool(locked)) }
            screen.frame(size, scale: 1, time: 0)
        }
        screen.up(button, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(value(screen), "query cat")
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
    }

    func testTheTrailingPaddingClearsAFieldWithoutChrome() throws {
        let screen = try open(Self.bound("cat", ".padding(trailing: 50)", chrome: false))
        click(screen, CGPoint(x: 260, y: 15))
        XCTAssertEqual(value(screen), "query ")
    }

    private func layout(_ source: String, rightToLeft: Bool = false, focused: Bool = false) throws -> FieldLayout {
        let type = Typesetter(palette: try Palette(file: nil, name: "Day"), images: try Images(icons: nil, media: nil)), texts = FieldTexts()
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: type)
        session.engine.rightToLeft = rightToLeft
        let element = try XCTUnwrap(session.layout(in: size).children.first)
        return FieldLayout(element, type, field: focused ? Field(element, texts: texts, session: 1, since: 0) : nil, texts: texts)
    }

    func testTheClearButtonMirrorsBesideTheText() throws {
        let left = try layout(Self.bound("cat")), right = try layout(Self.bound("cat"), rightToLeft: true)
        XCTAssertEqual(left.search?.clear(scale: 1), CGRect(x: 274, y: 7, width: 16, height: 16))
        XCTAssertEqual(left.area, CGRect(x: 38, y: 0, width: 223, height: 30))
        XCTAssertEqual(right.search?.clear(scale: 1), CGRect(x: 10, y: 7, width: 16, height: 16))
        XCTAssertEqual(right.area, CGRect(x: 39, y: 0, width: 223, height: 30))
        XCTAssertNil(try layout(Self.bound("")).search?.clear(scale: 1))
    }

    func testTheClearButtonAnswersAroundItsPicture() throws {
        let left = try XCTUnwrap(layout(Self.bound("cat")).search), right = try XCTUnwrap(layout(Self.bound("cat"), rightToLeft: true).search)
        XCTAssertTrue(left.cancels(at: CGPoint(x: 271, y: 4), scale: 1))
        XCTAssertFalse(left.cancels(at: CGPoint(x: 269, y: 15), scale: 1))
        XCTAssertFalse(left.cancels(at: CGPoint(x: 297, y: 15), scale: 1))
        XCTAssertTrue(right.cancels(at: CGPoint(x: 28, y: 4), scale: 1))
        XCTAssertFalse(right.cancels(at: CGPoint(x: 271, y: 4), scale: 1))
        XCTAssertFalse(try XCTUnwrap(layout(Self.bound("")).search).cancels(at: button, scale: 1))
    }

    func testAnIdlePromptIsCentredUntilTheFieldIsUsed() throws {
        let idle = try layout(Self.bound("")), prompt = try XCTUnwrap(idle.search?.prompt), icon = try XCTUnwrap(idle.search?.icon)
        XCTAssertEqual((icon.minX + prompt.maxX) / 2, 149, accuracy: 1)
        XCTAssertEqual(prompt.minX, icon.minX + 27)
        XCTAssertGreaterThan(icon.minX, 80)
        for used in [try layout(Self.bound(""), focused: true), try layout(Self.bound("cat"))] {
            XCTAssertEqual(used.search?.icon, CGRect(x: 10, y: 5, width: 20, height: 20))
        }
        XCTAssertEqual(try layout(Self.bound(""), focused: true).search?.prompt?.minX, 37)
        XCTAssertNil(try layout(Self.bound("cat")).search?.prompt)
    }

    func testAnIdlePromptMirrors() throws {
        let left = try XCTUnwrap(layout(Self.bound("")).search), right = try XCTUnwrap(layout(Self.bound(""), rightToLeft: true).search)
        XCTAssertEqual(right.icon?.maxX, left.icon.map { 300 - $0.minX })
        XCTAssertEqual(right.prompt?.maxX, left.prompt.map { 300 - $0.minX })
    }

    func testAFocusedLoadingFieldShowsASpinnerInPlaceOfTheClearButton() throws {
        let source = Self.bound("cat", ".loading(true)")
        let focused = try XCTUnwrap(layout(source, focused: true).search), idle = try XCTUnwrap(layout(source).search)
        XCTAssertEqual(focused.spinner, CGRect(x: 274, y: 6, width: 18, height: 18))
        XCTAssertNil(focused.clear(scale: 1))
        XCTAssertNil(idle.spinner)
        XCTAssertNotNil(idle.clear(scale: 1))
        XCTAssertEqual(try layout(source, rightToLeft: true, focused: true).search?.spinner, CGRect(x: 8, y: 6, width: 18, height: 18))
    }

    func testClearAfterBlurEmptiesThenClosesWithoutTakingTheKeyboard() throws {
        let screen = try open(Self.bound("cat", ".onFocus { emit(\"focus\", focused, responder) }"))
        click(screen, text)
        screen.unfocus()
        events = []
        click(screen, button)
        XCTAssertTrue(events.isEmpty)
        XCTAssertFalse(screen.editing)
        XCTAssertEqual(value(screen), "query ")
        click(screen, button)
        XCTAssertEqual(events.last, "focus false false")
        XCTAssertFalse(screen.editing)
    }

    func testLoadingSearchKeepsTheSpinnerAndItsHitAreaAfterBlur() throws {
        let screen = try open(Self.bound("cat", ".id(\"search\").loading(true)"))
        let e = try XCTUnwrap(screen.input("search"))
        func search() throws -> SearchLayout {
            try XCTUnwrap(FieldLayout(e, screen.type, field: nil, texts: screen.painter.texts).search)
        }
        XCTAssertNil(try search().spinner)
        click(screen, text)
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNotNil(try search().spinner)
        XCTAssertNil(try search().clear(scale: 1))
        XCTAssertFalse(try search().cancels(at: CGPoint(x: 271, y: 4), scale: 1))
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
        XCTAssertNotNil(try search().spinner)
        click(screen, button)
        XCTAssertNil(try search().spinner)
        XCTAssertFalse(screen.editing)
    }

    func testClickingTheSpinnerCancelsTheSearch() throws {
        let screen = try open(Self.bound("cat", ".loading(true)"))
        click(screen, text)
        XCTAssertTrue(screen.editing)
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
        XCTAssertTrue(screen.editing)
        click(screen, button)
        XCTAssertFalse(screen.editing)
    }

    func testAFieldWithoutChromeKeepsOnlyItsText() throws {
        let source = Self.bound("cat", ".loading(true).padding(leading: 20, trailing: 50)", chrome: false)
        let typed = try layout(source, focused: true), search = try XCTUnwrap(typed.search)
        XCTAssertEqual(typed.area, CGRect(x: 23, y: 0, width: 222, height: 30))
        XCTAssertNil(search.icon)
        XCTAssertNil(search.clear(scale: 1))
        XCTAssertNil(search.spinner)
        XCTAssertTrue(search.cancels(at: CGPoint(x: 251, y: 1), scale: 1))
        XCTAssertFalse(search.cancels(at: CGPoint(x: 249, y: 15), scale: 1))
        XCTAssertNil(try layout(Self.bound("", chrome: false)).search?.prompt)
    }

    func testALeadingBlankOrANewlineIsRefused() throws {
        let screen = try open(Self.unbound)
        click(screen, text)
        type(screen, " ")
        screen.type("\n")
        type(screen, "a")
        screen.type("\n")
        XCTAssertEqual(events, ["change a"])
        XCTAssertEqual(screen.accessNodes().first?.value, "a")
    }

    func testAccessibilitySeparatesSearchTermsAndKeepsTheFinalSpaceInTheEditor() throws {
        let screen = try open(Self.bound("old"))
        let node = try XCTUnwrap(screen.accessNodes().first)
        screen.perform(node, .edit, value: .nan, text: "pass\r\ncode\n")
        XCTAssertEqual(screen.accessNodes().first?.value, "pass code ")
        XCTAssertEqual(value(screen), "query pass code")
    }

    func testEachPastedLineBreakLeavesOneSpaceInSearch() throws {
        let screen = try open(Self.bound(""))
        click(screen, text)
        screen.paste("one\r\ntwo\n\nthree\n")
        let field = try XCTUnwrap(screen.painter.field)
        XCTAssertEqual(field.edit.text, "one two  three ")
        field.edit.select(0..<field.edit.length)
        screen.edit(4, session: field.session, range: nil, text: "four\n\nfive\n", selected: nil)
        XCTAssertEqual(field.edit.text, "four  five ")
        XCTAssertEqual(value(screen), "query four  five")
    }

    func testThePromptSlidesOnlyWhenTheFocusChanges() {
        let slide = SearchSlide()
        XCTAssertEqual(slide.offset(to: 110, focused: false, still: false, at: 0), 0)
        XCTAssertEqual(slide.offset(to: 90, focused: false, still: false, at: 1), 0)
        XCTAssertEqual(slide.offset(to: 10, focused: true, still: false, at: 2), 80)
        let middle = slide.offset(to: 10, focused: true, still: false, at: 2.1)
        XCTAssertTrue((1..<40).contains(middle))
        XCTAssertEqual(slide.offset(to: 90, focused: false, still: false, at: 2.1), middle - 80, accuracy: 0.0001)
        XCTAssertEqual(slide.offset(to: 90, focused: false, still: false, at: 2.3), 0)
        XCTAssertEqual(slide.offset(to: 10, focused: true, still: true, at: 3), 0)
    }
}
