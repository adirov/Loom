import CLoomHost
@testable import LoomRenderer
@testable import LoomCore
import XCTest

final class TokenTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 200) }

    private func openTokens(_ field: String, people: Int = 3, named: Bool = true, query: String = "", rightToLeft: Bool = false, focused: Bool = false, hosted: Bool = false) throws -> Screen {
        if hosted { hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 } }
        let screen = try open("""
        state people = \(list(people, named: named))
        state query = "\(query)"
        on add(id) { people = people + [["id": id, "title": "Added"]] }
        on drop(id) { people = filter(people, p => p.id != id) }
        on replace(id, text) { people = people + [["id": id, "title": "Added"]]; query = text }
        on read() { emit("query", query) }
        VStack(spacing: 0, alignment: .leading) {
            \(field)
                .onRemove { emit("remove", id == nil ? "nil" : id); people = filter(people, p => p.id != id) }
                .onChange { emit("change", newValue) }
            Spacer()
        }
        """, rightToLeft: rightToLeft)
        if focused { screen.focus(on: "t") }
        return screen
    }

    private func list(_ people: Int, named: Bool = true) -> String {
        "[" + (0..<people).map { "[\"id\": \($0 + 1), \"title\": \"\(named ? "P\($0 + 1)" : "")\"]" }.joined(separator: ", ") + "]"
    }

    private static let plain = "TokenField(\"Find\", text: $query, tokens: people).id(\"t\")"

    private func click(_ screen: Screen, _ down: CGPoint, releasedAt up: CGPoint? = nil, selects: [String]? = nil, line: UInt = #line) {
        screen.click(down, to: up ?? down)
        screen.frame(size, scale: 1, time: 0)
        if let selects { XCTAssertEqual(selected(screen), selects, line: line) }
    }

    private func press(_ screen: Screen, _ keys: String..., modifiers: UInt32 = 0, selects: [String]? = nil, line: UInt = #line) {
        for key in keys {
            screen.key(key, modifiers: modifiers)
            screen.frame(size, scale: 1, time: 0)
        }
        if let selects { XCTAssertEqual(selected(screen), selects, line: line) }
    }

    private func send(_ screen: Screen, _ name: String, _ arguments: [Value] = []) {
        screen.send(name, arguments)
        screen.frame(size, scale: 1, time: 0)
    }

    private func type(_ screen: Screen, _ text: String) {
        screen.type(text)
        screen.frame(size, scale: 1, time: 0)
    }

    private func tokens(_ screen: Screen) -> [Access.Node] { screen.accessNodes().filter { $0.role == .button } }
    private func selected(_ screen: Screen) -> [String] { tokens(screen).filter { $0.selected == true }.map(\.label) }
    private func field(_ screen: Screen) throws -> Access.Node { try XCTUnwrap(screen.accessNodes().first { $0.role == .field }) }

    private func query(_ screen: Screen) -> String? {
        events = []
        screen.send("read")
        return events.last
    }

    private func frame(_ screen: Screen, _ index: Int) -> CGRect { tokens(screen).dropFirst(index).first?.frame ?? .zero }

    private func point(_ screen: Screen, _ index: Int, clear: Bool = false) -> CGPoint {
        let frame = frame(screen, index)
        return CGPoint(x: clear ? frame.maxX - 14.5 : frame.minX + 4, y: frame.midY)
    }

    private func chips(_ screen: Screen, at time: Double? = nil, in bounds: CGSize? = nil, scale: Double = 1) throws -> [LoomPresentedChip] {
        if let time { screen.frame(bounds ?? size, scale: scale, time: time) }
        let handle = try XCTUnwrap(screen.hostedPage?.handle)
        var items: [LoomPresentedChip] = []
        while case let chip = loom_host_page_chip(handle, UInt32(items.count)), chip.part != 0 { items.append(chip) }
        XCTAssertFalse(items.isEmpty)
        return items
    }

    private func hitToken(_ screen: Screen, _ point: CGPoint) throws -> UInt64? {
        var hit = try XCTUnwrap(screen.hostedPage?.observe([.string("tokenAt"), .string("t"), .double(point.x), .double(point.y)]))
        return try XCTUnwrap(hit.byte()) == 0 ? nil : XCTUnwrap(hit.integer(8))
    }
    func testTokenMotionWakesOnlyWhileMovingAndShakesTheFailedPart() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try openTokens(#"TokenField("Find", text: $query, tokens: people, failed: query == "bad" ? [2] : []).id("t")"#, hosted: true)
        func wake(_ time: Double? = nil) throws -> Double { try XCTUnwrap(chips(screen, at: time).first).wake }
        XCTAssertEqual(try wake(), .infinity)
        send(screen, "drop", [.int(1)])
        XCTAssertEqual(tokens(screen).map(\.label), ["P2", "P3"])
        XCTAssertEqual(try wake(), 1.0 / 60)
        XCTAssertEqual(try wake(1), .infinity)
        screen.show(["query": .string("bad")])
        let failed = try chips(screen, at: 2)
        XCTAssertEqual(failed.map(\.id), [2, 3])
        for token in failed { XCTAssertEqual(token.shake.isNaN ? nil : token.shake, token.id == 2 ? -3 : nil) }
        XCTAssertEqual(try wake(3), .infinity)
        let retired = point(screen, 1)
        screen.send("drop", [.int(3)])
        XCTAssertEqual(try wake(4), 1.0 / 60)
        XCTAssertNil(try hitToken(screen, retired))
        XCTAssertEqual(try wake(4.21), .infinity)
    }

    func testTokenMotionRetargetsAcrossRows() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        for reduced in [false, true] {
            LoomStandardLibrary.reduceMotionOverride = reduced
            let screen = try openTokens(Self.plain, people: 8, named: false, hosted: true), before = tokens(screen)
            func chip(_ id: Int64, at time: Double? = nil) throws -> LoomPresentedChip { try XCTUnwrap(chips(screen, at: time, scale: 2).first { $0.id == id }) }
            screen.send("drop", [.int(1)])
            send(screen, "add", [.int(9)])
            XCTAssertEqual(try chips(screen).filter(\.leaving).map(\.id), [1])
            XCTAssertEqual(try chip(9).scale, reduced ? 1 : 0.6)
            XCTAssertEqual(try chip(9).opacity, 0)
            XCTAssertEqual(try hitToken(screen, CGPoint(x: 10, y: 10)), 2)
            screen.repaint(dark: true)
            XCTAssertEqual(try chip(1, at: 0.07).scale < 1, !reduced)
            XCTAssertEqual(try chip(1).opacity, 1 - (try chip(9).opacity), accuracy: 0.001)
            let point = try chip(8)
            XCTAssertTrue(point.y > frame(screen, 6).minY && point.y < before[7].frame.minY)
            screen.send("drop", [.int(2)])
            XCTAssertEqual(try [chip(8, at: 0.07).x, chip(8).y], [point.x, point.y])
            XCTAssertEqual(try chips(screen, at: reduced ? 0.28 : 0.6, scale: 2).first?.wake, .infinity)
        }
    }

    func testTokensFollowTheWidthOfTheFieldWithoutMotion() throws {
        let screen = try openTokens(Self.plain, people: 8, named: false, hosted: true), narrow = CGSize(width: 180, height: 200)
        let wide = tokens(screen).map(\.frame)
        XCTAssertEqual(try chips(screen, at: 1, in: narrow).last?.wake, .infinity)
        XCTAssertNotEqual(tokens(screen).map(\.frame), wide)
        screen.send("drop", [.int(1)])
        XCTAssertEqual(try chips(screen, at: 1, in: narrow).first { $0.id == 8 }?.moving, true)
        XCTAssertEqual(try chips(screen, at: 1.07).first { $0.id == 8 }?.moving, false)
        XCTAssertEqual(try chips(screen).filter(\.leaving).map(\.id), [1])
    }

    func testTokenMotionEndsWithItsWindow() throws {
        let other = try openTokens(Self.plain, hosted: true)
        weak var fading: RustHostedPage?
        do {
            let screen = try openTokens(Self.plain, people: 40, named: false, hosted: true)
            send(screen, "drop", [.int(1)])
            fading = screen.hostedPage
            XCTAssertEqual(try chips(screen).filter(\.leaving).map(\.id), [1])
            XCTAssertEqual(try chips(other, at: 0.05).first?.wake, .infinity)
        }
        XCTAssertNil(fading)
    }

    func testTokensWrapBeforeTheRowEndsAndLeaveRoomForTheText() {
        let row = LoomTokenFlow.layout(widths: [60, 80, 90], width: 340)
        XCTAssertEqual(row.origins, [CGPoint(x: 5, y: 4), CGPoint(x: 70, y: 4), CGPoint(x: 155, y: 4)])
        XCTAssertEqual(row.end, CGPoint(x: 250, y: 4))
        let text = LoomTokenFlow.layout(widths: [60, 80, 90], width: 339)
        XCTAssertEqual(text.origins, row.origins)
        XCTAssertEqual(text.end, CGPoint(x: 5, y: 30))
        let wrapped = LoomTokenFlow.layout(widths: [60, 80, 90], width: 254)
        XCTAssertEqual(wrapped.origins, [CGPoint(x: 5, y: 4), CGPoint(x: 70, y: 4), CGPoint(x: 5, y: 30)])
        XCTAssertEqual(wrapped.end, CGPoint(x: 100, y: 30))
        XCTAssertEqual(LoomTokenFlow.layout(widths: [], width: 0).end, CGPoint(x: 5, y: 4))
        XCTAssertEqual(LoomTokenFlow.layout(widths: [500, 500], width: 100).origins.map(\.y), [4, 30])
    }

    func testTheFieldGrowsWithItsRowsUpToFour() throws {
        func height(_ people: Int) throws -> CGFloat {
            let screen = try open("""
            state people = \(list(people, named: false))
            state query = ""
            VStack(spacing: 0, alignment: .leading) {
                TokenField("Find", text: $query, tokens: people)
                TextField("Below")
                Spacer()
            }
            """)
            return try XCTUnwrap(screen.accessNodes().first { $0.label == "Below" }).frame.minY
        }
        XCTAssertEqual(try [0, 7, 8, 40].map(height), [30, 56, 56, 108])
        let screen = try openTokens(Self.plain, people: 8, named: false)
        XCTAssertEqual(tokens(screen).map(\.frame.minX), [5, 44, 83, 122, 161, 200, 239, 5])
        XCTAssertEqual(tokens(screen).map(\.frame.minY), [4, 4, 4, 4, 4, 4, 4, 30])
    }

    func testLongTitlesAreShortenedToTheField() throws {
        let titles = ["A", "A longer title", String(repeating: "A long title ", count: 20)].map { "\"\($0)\"" }.joined(separator: ", ")
        let screen = try openTokens("TokenField(\"Find\", text: $query, tokens: [\(titles)])")
        let frames = tokens(screen).map(\.frame), widths = frames.map(\.width)
        XCTAssertEqual(widths, widths.sorted())
        XCTAssertEqual(Set(widths).count, 3)
        XCTAssertEqual(frames.map(\.height), [22, 22, 22])
        XCTAssertEqual(frames.last?.minY, 30)
        XCTAssertGreaterThan(widths.last ?? 0, 200)
        XCTAssertLessThanOrEqual(frames.last?.maxX ?? .infinity, 295)
    }

    func testPaddingWiderThanTheFieldKeepsItsLayout() throws {
        let screen = try openTokens(Self.plain + ".padding(20).frame(width: 20)"), field = try element(screen, "t"), list = screen.type.tokens(field)
        XCTAssertLessThan(field.frame.width, field.style.padding.horizontal)
        XCTAssertTrue(screen.type.tokens(field, width: 0) === list)
    }

    func testTheTextMovesBackWhenARemovedTokenMakesRoom() throws {
        let screen = try openTokens(Self.plain, query: String(repeating: "m", count: 12), focused: true)
        press(screen, "end")
        let id = try XCTUnwrap(screen.painter.field).session
        XCTAssertEqual(screen.caret(id, 0..<0)?.width, 0)
        click(screen, point(screen, 0, clear: true))
        XCTAssertGreaterThan(try XCTUnwrap(screen.caret(id, 0..<0)).width, 0)
    }

    func testTokensMirrorInARightToLeftWindow() throws {
        let screen = try openTokens(Self.plain, rightToLeft: true)
        let first = frame(screen, 0)
        XCTAssertEqual(first.maxX, 295, accuracy: 0.01)
        XCTAssertEqual(frame(screen, 1).maxX, first.minX - 5, accuracy: 0.01)
        click(screen, CGPoint(x: first.minX + 14.5, y: first.midY))
        XCTAssertEqual(events, ["remove 1"])
        click(screen, CGPoint(x: frame(screen, 0).maxX - 4, y: first.midY), selects: ["P2"])
        press(screen, "left", selects: ["P3"])
        press(screen, "right", "right", selects: ["P2"])
    }

    func testTheCaretFollowsTheTokens() throws {
        func caret(_ screen: Screen) throws -> CGRect {
            screen.focus(on: "t")
            return try XCTUnwrap(screen.caret(XCTUnwrap(screen.painter.field).session, 0..<0))
        }
        for people in [3, 8] {
            let screen = try openTokens(Self.plain, people: people), line = screen.type.line("Hg", Face(family: Palette.system, size: 13, weight: 400), Ink(0, 0, 0))
            let drop = line.baselines[0] - (line.ascent - line.descent) / 2 - Double(line.size.height) / 2, caret = try caret(screen), last = frame(screen, people - 1)
            XCTAssertEqual(caret.minX, last.maxX + 10, accuracy: 0.01)
            XCTAssertEqual(caret.midY, last.midY + drop, accuracy: 0.01)
        }
        let screen = try openTokens(Self.plain, rightToLeft: true)
        XCTAssertEqual(try caret(screen).maxX, frame(screen, 2).minX - 10, accuracy: 0.01)
    }

    func testAClickedTokenTakesFocusAndBackspace() throws {
        let screen = try openTokens(Self.plain, query: "abc")
        click(screen, point(screen, 1), selects: ["P2"])
        XCTAssertTrue(screen.editing)
        press(screen, "backspace", selects: ["P3"])
        XCTAssertEqual(events, ["remove 2"])
        press(screen, "backspace", selects: [])
        XCTAssertEqual(events, ["remove 2", "remove 3"])
        XCTAssertEqual(query(screen), "query abc")
        press(screen, "backspace")
        XCTAssertEqual(query(screen), "query ab")
    }

    func testTheClearGlyphRemovesItsTokenWhenPressedAndReleasedOnIt() throws {
        let screen = try openTokens(Self.plain)
        click(screen, point(screen, 1, clear: true), releasedAt: point(screen, 0, clear: true))
        click(screen, point(screen, 1, clear: true), releasedAt: CGPoint(x: 150, y: 100))
        XCTAssertEqual(events, [])
        XCTAssertFalse(screen.editing)
        click(screen, point(screen, 1, clear: true))
        XCTAssertEqual(events, ["remove 2"])
        XCTAssertEqual(tokens(screen).map(\.label), ["P1", "P3"])
        XCTAssertFalse(screen.editing)
        click(screen, point(screen, 0, clear: true), releasedAt: point(screen, 0), selects: ["P1"])
        XCTAssertEqual(events, ["remove 2"])
    }

    func testAPressedTokenLeavesAnotherFieldFocusedUntilItIsReleased() throws {
        let screen = try open("""
        state people = \(list(3))
        state query = ""
        VStack(spacing: 0, alignment: .leading) {
            TokenField("Find", text: $query, tokens: people).onRemove { people = filter(people, p => p.id != id) }
            TextField("Other").id("other")
            Spacer()
        }
        """)
        func focused() -> [String] { screen.accessNodes().filter(\.focused).map(\.label) }
        screen.focus(on: "other")
        click(screen, point(screen, 0, clear: true))
        XCTAssertEqual(tokens(screen).map(\.label), ["P2", "P3"])
        XCTAssertEqual(focused(), ["Other"])
        click(screen, point(screen, 0), releasedAt: CGPoint(x: 150, y: 150))
        XCTAssertEqual(focused(), ["Other"])
        click(screen, point(screen, 0), selects: ["P2"])
        XCTAssertEqual(focused(), ["Find"])
    }

    func testAPressDoesNotRemoveATokenThatReplacedThePressedOne() throws {
        let screen = try openTokens(Self.plain, people: 1)
        screen.down(point(screen, 0, clear: true), button: 0, clicks: 1, modifiers: 0)
        send(screen, "drop", [.int(1)])
        send(screen, "add", [.int(1)])
        XCTAssertEqual(tokens(screen).map(\.label), ["Added"])
        screen.up(point(screen, 0, clear: true), button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(events, [])
    }

    func testReturningToTheTextDeselectsTheToken() throws {
        let screen = try openTokens(Self.plain)
        click(screen, point(screen, 0), selects: ["P1"])
        let text = try field(screen)
        click(screen, CGPoint(x: text.frame.midX, y: text.frame.midY), selects: [])
        click(screen, point(screen, 0), selects: ["P1"])
        screen.perform(text, .focus, value: .nan, text: "")
        XCTAssertEqual(selected(screen), [])
        press(screen, "backspace", selects: ["P3"])
        XCTAssertEqual(events, [])
    }

    func testCommandsOfAnEmptyTextDeselectTheToken() throws {
        let commands: [(Screen, UInt64) throws -> Void] = [
            { screen, _ in screen.key("a", modifiers: 16) },
            { screen, _ in screen.key("end", modifiers: 16) },
            { screen, session in XCTAssertTrue(screen.imePerformAction(105, session: session)) },
            { screen, _ in try screen.perform(self.field(screen), .edit, value: .nan, text: "") },
        ]
        for (index, command) in commands.enumerated() {
            let screen = try openTokens(Self.plain)
            var session: UInt64?
            screen.onFieldSync = { field, _ in session = field?.editor.sessionID }
            click(screen, point(screen, 1), selects: ["P2"])
            try command(screen, XCTUnwrap(session))
            XCTAssertEqual(selected(screen), [], "\(index)")
        }
    }

    func testReturnStaysInTheTokenField() throws {
        let screen = try openTokens(Self.plain + ".onTap { emit(\"tap\", query) }", focused: true)
        type(screen, "a")
        press(screen, "enter")
        press(screen, "enter", modifiers: 1)
        XCTAssertEqual(events, ["change a"])
    }

    func testReturnOfATokenFieldWithoutATapStillReachesTheKeyOfItsCard() throws {
        var returns = 0
        let screen = try openTokens(Self.plain)
        screen.returned = { returns += 1 }
        defer { screen.returned = nil }
        screen.focus(on: "t")
        press(screen, "enter")
        XCTAssertEqual(returns, 1)
        XCTAssertEqual(events, [])
    }

    func testOnlyAPlainBackspaceAsksToRemoveWhatIsBeforeAnEmptyTokenField() throws {
        let screen = try openTokens(Self.plain, people: 0, focused: true)
        press(screen, "backspace", modifiers: 16)
        XCTAssertEqual(events, [])
        press(screen, "backspace")
        XCTAssertEqual(events, ["remove nil"])
    }

    func testPastingOnlyLineBreaksKeepsTheSelectedToken() throws {
        let screen = try openTokens(Self.plain)
        var time = 0.0, told = 0
        screen.clock.uptime = { time }
        screen.frame(size, scale: 1, time: 0)
        click(screen, point(screen, 1), selects: ["P2"])
        let focused = try XCTUnwrap(screen.painter.field), since = focused.since
        screen.onFieldSync = { _, _ in told += 1 }
        time = 3
        for text in ["\n", "\r\n"] {
            screen.paste(text)
            screen.edit(4, session: focused.session, range: nil, text: text, selected: nil)
            XCTAssertEqual(selected(screen), ["P2"])
            XCTAssertEqual(focused.since, since)
            XCTAssertEqual(told, 0)
        }
        screen.paste("a\r\nb")
        XCTAssertEqual(selected(screen), [])
        XCTAssertEqual(focused.edit.text, "a b")
        XCTAssertGreaterThan(focused.since, since)
        XCTAssertEqual(told, 1)
    }

    func testAFieldThatPassesTheFocusOnKeepsTheOtherCaret() throws {
        let screen = try open("""
        state people = \(list(2))
        state query = ""
        state other = "abc"
        VStack(spacing: 0) {
            TokenField("Find", text: $query, tokens: people).id("t").onFocus { emit("focus") }
            TextField("Other", text: $other).id("other")
        }
        """)
        var moved = false
        screen.emitted = { [weak screen] _, _ in
            guard !moved else { return true }
            moved = true
            return screen?.focus(on: "other") == true
        }
        click(screen, point(screen, 0))
        XCTAssertTrue(moved)
        type(screen, "d")
        XCTAssertEqual(screen.runtime.value(of: "other"), .string("abcd"))
    }

    func testKeysBeforeTheNextFrameRemoveEachTokenOnce() throws {
        let screen = try openTokens(Self.plain, focused: true)
        for _ in 0..<4 { screen.key("backspace", modifiers: 0) }
        XCTAssertEqual(events, ["remove 3", "remove 2"])
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(tokens(screen).map(\.label), ["P1"])
    }

    func testATokenKeptByTheScreenCanBeRemovedAgain() throws {
        let screen = try open("""
        state query = ""
        TokenField("Find", text: $query, tokens: \(list(1))).id("t").onRemove { emit("remove", id) }
        """)
        screen.focus(on: "t")
        press(screen, "backspace", "backspace", "backspace", "backspace")
        XCTAssertEqual(events, ["remove 1", "remove 1"])
    }

    func testBackspaceSelectsTheLastTokenBeforeRemovingIt() throws {
        let screen = try openTokens(Self.plain, focused: true)
        type(screen, "a")
        press(screen, "backspace", selects: [])
        XCTAssertEqual(events, ["change a", "change "])
        press(screen, "backspace", selects: ["P3"])
        type(screen, "b")
        XCTAssertEqual(selected(screen), [])
        press(screen, "backspace", "backspace", "backspace")
        XCTAssertEqual(events, ["change a", "change ", "change b", "change ", "remove 3"])
    }

    func testSelectedTextIsDeletedBeforeAToken() throws {
        let screen = try openTokens(Self.plain, query: "abc", focused: true)
        press(screen, "home", "left", selects: ["P3"])
        press(screen, "a", modifiers: 16, selects: [])
        press(screen, "backspace")
        XCTAssertEqual(events, ["change "])
        XCTAssertEqual(tokens(screen).count, 3)
    }

    func testArrowsMoveThroughTheTokensAndBackToTheText() throws {
        let screen = try openTokens(Self.plain, query: "abc", focused: true)
        press(screen, "home", "left", "left", "left", "left", selects: ["P1"])
        press(screen, "right", "right", selects: ["P3"])
        press(screen, "right", selects: [])
        type(screen, "d")
        XCTAssertEqual(query(screen), "query abcd")
        press(screen, "home")
        press(screen, "left", modifiers: 1)
        press(screen, "backspace", modifiers: 16, selects: [])
    }

    func testArrowsFollowTheQueryWhenItRunsOppositeToTheWindow() throws {
        for (mirrored, text, arrow, edited) in [(true, "ab", "right", "a-b"), (false, "אב", "left", "א-ב")] {
            let screen = try openTokens(Self.plain, query: text, rightToLeft: mirrored, focused: true)
            press(screen, "home", arrow, selects: [])
            type(screen, "-")
            XCTAssertEqual(query(screen), "query \(edited)")
            press(screen, "home", arrow, "backspace")
            XCTAssertEqual(events.last, "change -\(text.dropFirst())")
            XCTAssertEqual(tokens(screen).count, 3)
            press(screen, "home", "backspace", arrow, selects: ["P2"])
        }
    }

    func testArrowsKeepTheirDirectionThroughARightToLeftField() throws {
        let typed = try openTokens(Self.plain, query: "ab", rightToLeft: true, focused: true)
        press(typed, "home", "left", selects: [])
        press(typed, "backspace", "right", selects: ["P2"])
        press(typed, "left", selects: ["P3"])
        press(typed, "left", selects: [])
        let empty = try openTokens(Self.plain, rightToLeft: true, focused: true)
        press(empty, "right", "right", selects: ["P2"])
    }

    func testADisabledOrBusyFieldKeepsItsTokens() throws {
        for state in [".disabled(true)", ".busy(true)"] {
            let screen = try openTokens(Self.plain + state)
            click(screen, point(screen, 0, clear: true))
            click(screen, point(screen, 1))
            XCTAssertEqual(events, [], state)
            XCTAssertEqual(selected(screen), [], state)
            XCTAssertFalse(screen.editing, state)
            XCTAssertEqual(tokens(screen).map(\.enabled), [false, false, false], state)
        }
    }

    func testAFieldThatTurnedBusyAsksToRemoveNothing() throws {
        let screen = try openTokens(Self.plain + ".busy(query == \"\")", people: 0, query: "x", focused: true)
        press(screen, "backspace", "backspace")
        XCTAssertEqual(events, ["change "])
    }

    private func embedded(takesFocus: Bool) throws -> (Screen, Screen) {
        let window = try open("VStack(spacing: 0) { TextField(\"Outer\").id(\"outer\"); Media(\"screen:child\").frame(width: 300, height: 100)\(takesFocus ? "" : ".takesFocus(false)") }")
        let child = try openTokens(Self.plain)
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        XCTAssertTrue(window.focus(on: "outer"))
        return (window, child)
    }

    func testAScreenThatDeclinesFocusSelectsNoToken() throws {
        let (window, child) = try embedded(takesFocus: false)
        click(window, point(window, 1))
        XCTAssertFalse(child.editing)
        XCTAssertEqual(selected(window), [])
        XCTAssertEqual(window.accessNodes().filter(\.focused).map(\.label), ["Outer"])
    }

    func testAFieldThatDeclinesFocusStillLosesTokensThroughTheirGlyphs() throws {
        let screen = try openTokens(Self.plain + ".takesFocus(false)")
        click(screen, point(screen, 1))
        XCTAssertFalse(screen.editing)
        XCTAssertEqual(selected(screen), [])
        click(screen, point(screen, 1, clear: true))
        XCTAssertEqual(events, ["remove 2"])
        XCTAssertFalse(screen.editing)
    }

    func testATokenAddedByTheScreenClearsTheTypedQuery() throws {
        let screen = try openTokens(Self.plain, focused: true)
        type(screen, "ann")
        send(screen, "add", [.int(9)])
        XCTAssertEqual(events, ["change ann", "change "])
        XCTAssertEqual(try field(screen).value, "")
        press(screen, "escape")
        screen.show(["query": .string("bob")])
        screen.frame(size, scale: 1, time: 0)
        send(screen, "add", [.int(10)])
        XCTAssertEqual(query(screen), "query ")
    }

    func testATokenAddedWithANewQueryKeepsIt() throws {
        let screen = try openTokens(Self.plain, query: "start")
        XCTAssertEqual(query(screen), "query start")
        screen.focus(on: "t")
        send(screen, "replace", [.int(9), .string("next")])
        XCTAssertEqual(try field(screen).value, "next")
        press(screen, "escape")
        events = []
        send(screen, "replace", [.int(10), .string("last")])
        XCTAssertEqual(events, [])
        XCTAssertEqual(query(screen), "query last")
    }

    func testQueriesRewrittenWhileTyping() throws {
        for (first, names) in [("ann,bo", ["ann", "eve"]), ("a", ["A"]), ("ann,", ["ann"])] {
            let screen = try open("""
            state people = []
            state query = ""
            on read() { emit("query", query) }
            VStack {
                \(Self.plain).onChange {
                    if newValue == "ann,bo" {
                        people = people + [["id": 1, "title": "ann"]]
                        query = "bo"
                    } else if newValue == "eve," {
                        people = people + [["id": 2, "title": "eve"]]
                    } else if newValue == "a" { query = "A" }
                    else if newValue == "A," { people = [["id": 1, "title": "A"]] }
                    else if newValue == "ann," { people = [["id": 1, "title": "ann"]] }
                }
                TextField("Other")
            }
            """)
            screen.focus(on: "t")
            screen.type(first)
            switch first {
            case "ann,":
                press(screen, "tab")
                XCTAssertEqual(screen.accessNodes().filter(\.focused).map(\.label), ["Other"])
            case "a": type(screen, ",")
            default:
                screen.frame(size, scale: 1, time: 0)
                XCTAssertEqual(tokens(screen).map(\.label), ["ann"])
                XCTAssertEqual(query(screen), "query bo")
                press(screen, "a", modifiers: 16)
                type(screen, "eve,")
            }
            XCTAssertEqual(tokens(screen).map(\.label), names, first)
            XCTAssertEqual(query(screen), "query ", first)
        }
    }

    func testAnAddedTokenScrollsTheFieldTowardsItsEnd() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false)
        XCTAssertEqual(frame(screen, 14).minY, 56)
        send(screen, "add", [.int(41)])
        XCTAssertEqual(frame(screen, 0), .zero)
        XCTAssertEqual(frame(screen, 14).minY, 4)
        screen.focus(on: "t")
        screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: 300, precise: false)
        send(screen, "add", [.int(42)])
        XCTAssertEqual(try field(screen).frame.maxY, 104)
    }

    func testQueryChangesAroundAnAddition() throws {
        let cases = [
            ("old", "VStack { \(Self.plain)\nif shown { Text(\"Added\").onAppear { query = \"next\" } } }", "next"),
            ("ab", Self.plain + ".onChange { if newValue == \"abc\" { query = \"ab\" } }", ""),
            ("bo", "ViewThatFits { \(Self.plain).frame(width: 500)\nTextField(\"Plain\", text: $query).frame(width: 200) }", "bo")
        ]
        for (initial, view, expected) in cases {
            let hidden = initial == "bo"
            let screen = try open("""
            state people = \(hidden ? #"[["id": 1, "title": "Ann"]]"# : "[]")
            state query = "\(initial)"
            state shown = false
            on add() { shown = true; people = people + [["id": 2, "title": "\(hidden ? "Added" : "Ann")"]] }
            on read() { emit("query", query) }
            \(view)
            """)
            if initial == "ab" {
                screen.focus(on: "t")
                type(screen, "c")
                XCTAssertEqual(query(screen), "query ab")
            }
            send(screen, "add")
            XCTAssertEqual(tokens(screen).map(\.label), hidden ? [] : ["Ann"], initial)
            XCTAssertEqual(query(screen), "query \(expected)", initial)
        }
    }

    func testTokensWithTheSameIdAreSelectedOneByOne() throws {
        let screen = try open("""
        state people = [["id": 1, "title": "Ann"], ["title": "Bo"]]
        state query = ""
        on rename() { people = [["id": 1, "title": "Eve"], ["title": "Bo"]] }
        TokenField("Find", text: $query, tokens: people).id("t").onRemove { emit("remove", id) }
        """)
        screen.focus(on: "t")
        press(screen, "left", selects: ["Bo"])
        press(screen, "left", selects: ["Ann"])
        press(screen, "right")
        send(screen, "rename")
        XCTAssertEqual(selected(screen), ["Bo"])
        press(screen, "right", selects: [])
        XCTAssertEqual(events, [])
    }

    func testOverflowingFieldsScrollUnlessBusy() throws {
        for (modifier, scrolls) in [("", true), (".busy(true)", false)] {
            let screen = try openTokens(Self.plain + modifier, people: 40)
            let before = tokens(screen).map(\.frame)
            XCTAssertEqual(before.last, .zero)
            XCTAssertEqual(screen.scrolls(at: CGPoint(x: 100, y: 50)), scrolls)
            screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: -30, precise: false)
            screen.frame(size, scale: 1, time: 0)
            guard scrolls else {
                XCTAssertEqual(tokens(screen).map(\.frame), before)
                continue
            }
            let index = try XCTUnwrap(tokens(screen).firstIndex { $0.frame != .zero })
            XCTAssertGreaterThan(index, 0)
            click(screen, point(screen, index), selects: ["P\(index + 1)"])
            for _ in index..<39 { press(screen, "right") }
            XCTAssertEqual(selected(screen), ["P40"])
            XCTAssertEqual(frame(screen, 39).maxY, 104)
            type(screen, "a")
            XCTAssertEqual(tokens(screen).first?.frame, .zero)
            XCTAssertEqual(try field(screen).frame.maxY, 104)
        }
    }

    private func overflowing(_ source: String) throws -> Screen {
        try open("state people = \(list(40, named: false))\nstate query = \"\"\n\(source)")
    }

    func testAnOverflowingFieldScrollsBeforeTheRowAroundIt() throws {
        let screen = try row(beside: "TextField(\"Beside\").frame(width: 300)")
        let first = try XCTUnwrap(tokens(screen).first).frame, over = CGPoint(x: first.midX, y: first.midY)
        for _ in 0..<5 {
            screen.scroll(over, dx: 0, dy: -60, precise: false)
            screen.frame(size, scale: 1, time: 0)
        }
        let last = try XCTUnwrap(tokens(screen).last).frame
        XCTAssertEqual(tokens(screen).first?.frame, .zero)
        XCTAssertEqual(last.minX - first.minX, 156)
        XCTAssertEqual(last.minY - first.minY, 78)
    }

    func testTheWheelReachesAnOverflowingFieldUnlessAViewAboveTakesIt() throws {
        let input = Self.plain, cover = "Rect().frame(width: 300, height: 200)"
        let cases: [(source: String, scrolls: Bool, events: [String])] = [
            ("ZStack { \(input)\n\(cover) }", true, []),
            ("ZStack { \(input)\nScrollView { Rect().frame(width: 300, height: 600) } }", false, []),
            ("ZStack { \(input)\n\(cover).onScroll { emit(\"wheel\") } }", false, ["wheel"]),
            ("ZStack { \(input)\n\(cover).onScroll { emit(\"wheel\") }.busy(true) }", true, []),
            ("ZStack { \(input)\n\(cover).swallowsScroll() }", false, []),
            ("ZStack { \(input)\n\(cover).swallowsScroll().busy(true) }", true, []),
            ("ZStack { \(input)\n\(cover) }.swallowsScroll()", true, []),
            ("ZStack { \(input) }.onScroll { emit(\"wheel\") }", true, []),
            ("ScrollView { VStack(spacing: 0) { \(input)\nRect().frame(width: 300, height: 600) } }", true, []),
        ]
        for (source, scrolls, expected) in cases {
            let screen = try overflowing(source), fieldElement = try element(screen, "t")
            let frame = try field(screen).frame, first = try XCTUnwrap(tokens(screen).first).frame
            XCTAssertEqual(frame, .zero, source)
            screen.scroll(CGPoint(x: first.midX, y: first.midY), dx: 0, dy: -10, precise: true)
            XCTAssertEqual(fieldElement.scrollOffset.y, scrolls ? 10 : 0, source)
            XCTAssertEqual(events, expected, source)
        }
    }

    private func row(beside view: String) throws -> Screen {
        try overflowing("ScrollView(axis: .horizontal) { \(Self.plain).frame(width: 300)\n\(view) }.id(\"row\")")
    }

    func testAHorizontalOrBrokenWheelLeavesTheTokensInPlace() throws {
        let screen = try row(beside: "Rect().frame(width: 300, height: 100)")
        let field = try element(screen, "t"), row = try element(screen, "row"), over = CGPoint(x: 100, y: 100)
        screen.scroll(over, dx: 0, dy: -10, precise: true)
        XCTAssertEqual(field.scrollOffset.y, 10)
        screen.scroll(over, dx: 0, dy: .nan, precise: true)
        screen.scroll(over, dx: -40, dy: -1, precise: false)
        XCTAssertEqual(field.scrollOffset.y, 10)
        XCTAssertGreaterThan(row.scrollOffset.x, 0)
    }

    func testTheBarOfAnOverflowingFieldCanBeDragged() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false), element = try element(screen, "t")
        XCTAssertTrue(screen.focus(on: "t"))
        let knob = try XCTUnwrap(ScrollBar.Track(element)).knob
        screen.down(CGPoint(x: knob.midX, y: knob.midY), button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(screen.bar.shown === element)
        screen.move(CGPoint(x: knob.midX, y: 190), held: true)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(element.scrollOffset.y, 52, accuracy: 0.01)
        screen.up(CGPoint(x: knob.midX, y: 190), button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNil(screen.bar.shown)
        XCTAssertTrue(screen.editing)
        XCTAssertEqual(selected(screen), [])
        XCTAssertEqual(events, [])
    }

    func testTheScrollSkinLeavesTheTokenFieldBarAlone() throws {
        hold(LoomScrollIndicator.style, nil) { LoomScrollIndicator.style = $0 }
        let screen = try openTokens(Self.plain, people: 40, named: false), field = try element(screen, "t")
        let plain = try XCTUnwrap(ScrollBar.Track(field))
        LoomScrollIndicator.style = .init(width: 14, radius: 1, inset: 9, day: .black, night: .white, top: 10, bottom: 10, hoverWidth: 18, hold: 3, fade: 2)
        let styled = try XCTUnwrap(ScrollBar.Track(field))
        XCTAssertNil(styled.style)
        XCTAssertEqual(styled.knob, plain.knob)
        XCTAssertEqual(styled.rect(expanded: true), plain.rect(expanded: true))
        XCTAssertEqual(styled.knob.width, 6)
        XCTAssertEqual(styled.rect(expanded: true).width, 8)
    }

    func testADisabledFieldHasNoBar() throws {
        let screen = try openTokens(Self.plain + ".disabled(true)", people: 40, named: false), element = try element(screen, "t")
        XCTAssertGreaterThan(element.maxScrollOffset, 0)
        XCTAssertNil(ScrollBar.Track(element))
        screen.move(CGPoint(x: 295, y: 50), held: false)
        XCTAssertNil(screen.bar.shown)
    }

    func testAnOverflowingFieldGlidesToItsEndAndKeepsTheViewAroundIt() throws {
        let screen = try overflowing("""
        on liveScroll(phase, y, id, t) { emit("live", phase) }
        ScrollView { VStack(spacing: 0) {
            TokenField("Find", text: $query, tokens: people).id("t")
            Rect().frame(width: 300, height: 600)
        } }.id("outer")
        """)
        let outer = try element(screen, "outer"), element = try element(screen, "t"), over = CGPoint(x: 100, y: 50)
        XCTAssertTrue(screen.scroll(over, dx: 0, dy: -10, precise: true))
        XCTAssertEqual(element.scrollOffset.y, 10)
        XCTAssertTrue(screen.glide(over, dx: 0, dy: -20))
        XCTAssertEqual(element.scrollOffset.y, 30)
        XCTAssertFalse(screen.glide(over, dx: 0, dy: -40))
        XCTAssertEqual(element.scrollOffset.y, 52)
        XCTAssertFalse(screen.glide(over, dx: 0, dy: -40))
        XCTAssertTrue(screen.scroll(over, dx: 0, dy: -40, precise: true))
        XCTAssertEqual(outer.scrollOffset.y, 0)
        XCTAssertEqual(events, [])
    }

    func testAFocusedFieldStaysWhereTheWheelLeavesIt() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false), element = try element(screen, "t")
        XCTAssertEqual(try field(screen).frame, .zero)
        click(screen, CGPoint(x: 2, y: 50))
        XCTAssertTrue(screen.editing)
        XCTAssertEqual(try field(screen).frame.maxY, 104)
        XCTAssertEqual(element.scrollOffset.y, 52)
        screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: 30, precise: false)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(element.scrollOffset.y, 22)
    }

    func testATrackpadGestureStaysWithTheViewItBeganOver() throws {
        let screen = try overflowing("""
        VStack(spacing: 0) {
            TokenField("Find", text: $query, tokens: people).id("t")
            Rect().frame(width: 300, height: 90).onScroll { emit("wheel", phase) }
        }
        """)
        let element = try element(screen, "t"), tokens = CGPoint(x: 100, y: 50), view = CGPoint(x: 100, y: 150)
        func scroll(_ points: CGPoint...) { for p in points { screen.scroll(p, dx: 0, dy: -10, precise: true) } }
        scroll(tokens, view, tokens)
        _ = screen.lift()
        XCTAssertEqual(events, [])
        XCTAssertEqual(element.scrollOffset.y, 20)
        scroll(view, tokens)
        _ = screen.lift()
        XCTAssertEqual(events, ["wheel began", "wheel changed", "wheel ended"])
        XCTAssertEqual(element.scrollOffset.y, 20)
    }

    func testScreenReadersFindTheTextInItsRow() throws {
        XCTAssertEqual(try field(openTokens(Self.plain, people: 8, named: false)).frame, CGRect(x: 49, y: 30, width: 246, height: 22))
        let screen = try openTokens(Self.plain, people: 40)
        for action in [Access.Action.reveal, .focus] {
            screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: 300, precise: false)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(try field(screen).frame, .zero)
            screen.perform(try field(screen), action, value: .nan, text: "")
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(try field(screen).frame.maxY, 104)
        }
    }

    func testScreenReadersReachTokensBeforeTheText() throws {
        let screen = try openTokens(Self.plain, query: "abc")
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["P1", "P2", "P3", "Find"])
        XCTAssertEqual(nodes.map(\.role), [.button, .button, .button, .field])
        XCTAssertEqual(Set(nodes.map(\.part)).count, 4)
        let first = try XCTUnwrap(nodes.first), second = try XCTUnwrap(nodes.dropFirst().first), third = try XCTUnwrap(nodes.dropFirst(2).first)
        screen.perform(second, .press, value: .nan, text: "")
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(selected(screen), ["P2"])
        press(screen, "backspace", "right")
        XCTAssertEqual(events, ["remove 2"])
        XCTAssertEqual(tokens(screen).map(\.part), [first.part, third.part])
        screen.perform(second, .press, value: .nan, text: "")
        XCTAssertEqual(selected(screen), [])
        screen.perform(third, .press, value: .nan, text: "")
        XCTAssertEqual(selected(screen), ["P3"])
    }

    func testScreenReadersRevealTokensOutsideTheVisibleRows() throws {
        let screen = try openTokens(Self.plain, people: 40)
        let last = try XCTUnwrap(tokens(screen).last)
        XCTAssertEqual(last.frame, .zero)
        screen.perform(last, .reveal, value: .nan, text: "")
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(tokens(screen).last?.frame.maxY, 104)
    }

    func testScreenReadersDoNotScrollToARemovedToken() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false), field = try element(screen, "t"), removed = tokens(screen)[1]
        XCTAssertEqual(tokens(screen)[28].frame, .zero)
        click(screen, point(screen, 1, clear: true))
        XCTAssertEqual(events, ["remove 2"])
        screen.perform(removed, .reveal, value: .nan, text: "")
        XCTAssertEqual(field.scrollOffset.y, 0)
    }

    func testAPressedTokenOfAnEmbeddedScreenTakesTheKeyboard() throws {
        let (window, _) = try embedded(takesFocus: true)
        let token = try XCTUnwrap(tokens(window).first)
        window.described[Screen.Described(id: token.id, part: token.part)] = token
        window.perform(token.id, part: token.part, action: Access.Action.press.rawValue, value: .nan, text: "")
        press(window, "backspace")
        XCTAssertEqual(events, ["remove 1"])
    }

    func testTheSoftKeyboardErasesTokens() throws {
        let screen = try openTokens(Self.plain)
        var session: UInt64?
        screen.onFieldSync = { field, _ in session = field?.editor.sessionID }
        screen.focus(on: "t")
        let id = try XCTUnwrap(session)
        XCTAssertTrue(screen.imePerformAction(101, session: id))
        XCTAssertTrue(screen.imePerformAction(101, session: id))
        XCTAssertEqual(events, ["remove 3"])
        screen.frame(size, scale: 1, time: 0)
        _ = screen.imeDeleteSurrounding(before: 2, after: 0, codePoints: false, session: id)
        _ = screen.imeDeleteSurrounding(before: 1, after: 1, codePoints: false, session: id)
        XCTAssertEqual(selected(screen), [])
        XCTAssertTrue(screen.imeDeleteSurrounding(before: 1, after: 0, codePoints: false, session: id))
        XCTAssertTrue(screen.imePerformAction(103, session: id))
        XCTAssertEqual(selected(screen), ["P1"])
        XCTAssertTrue(screen.imePerformAction(104, session: id))
        XCTAssertTrue(screen.imeDeleteSurrounding(before: 1, after: 0, codePoints: true, session: id))
        XCTAssertEqual(events, ["remove 3", "remove 2"])
    }

    func testUnusualTokensStayWithinTheField() throws {
        let screen = try openTokens("TokenField(\"Find\", text: $query, tokens: [\"One\", [\"name\": \"Two\\nlines\"], [\"id\": \"x\", \"title\": 5], 7]).frame(width: 20)")
        XCTAssertEqual(tokens(screen).map(\.label), ["One", "Two lines", "5", "7"])
        XCTAssertTrue(tokens(screen).allSatisfy { $0.frame.maxX <= 20 })
        click(screen, CGPoint(x: frame(screen, 0).minX + 1, y: frame(screen, 0).midY))
        press(screen, "backspace")
        XCTAssertEqual(events, ["remove 0"])
    }
}
