@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class CardTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        LoomStandardLibrary.reduceMotionOverride = true
    }

    private func look(_ key: String) -> Value? { Desktop.card?.look(key) }

    private func openModal(_ source: String, _ state: String = "[:]") throws -> CGRect {
        try write("page", """
        state clicks = 0
        state keys = 0
        on key(name) { keys = keys + 1 }
        VStack(spacing: 0, alignment: .leading) {
            Rect().frame(width: 60, height: 30).onTap { emit("open", "modal", \(state)) }.id("open")
            Rect().fillWidth().fillHeight().onTap { clicks = clicks + 1 }.accessibility("Page")
        }
        """)
        try write("modal", "meta presentation = \"modal\"\n" + source)
        try start()
        try tap("open")
        return try XCTUnwrap(Desktop.card).box
    }

    private func openPopover(_ meta: String = "", trailing: Bool = false, low: Bool = false) throws -> CGRect {
        let control = #"Rect().frame(width: 60, height: 30).onTap { emit("open", "popover") }.id("open")"#
        let rest = "Rect().fillWidth().fillHeight().onTap { clicks = clicks + 1 }\nTextField(\"Text\", text: $text).id(\"text\").frame(width: 200, height: 30)"
        try write("page", """
        state clicks = 0
        state text = ""
        VStack(spacing: 0, alignment: \(trailing ? ".trailing" : ".leading")) {
        \(low ? rest + "\n" + control : control + "\n" + rest)
        }.padding(20)
        """)
        try write("popover", """
        meta presentation = "popover"
        meta width = 200
        meta height = 100
        \(meta)
        state text = ""
        VStack(spacing: 0) {
            TextField("Text", text: $text).id("own").frame(width: 180, height: 30)
            Rect().frame(width: 60, height: 30).onTap { emit("close") }.id("done")
        }
        """)
        try start()
        try tap("open")
        return try XCTUnwrap(Desktop.card).box
    }

    func testAModalWithPagesOpensAtItsFinalHeight() throws {
        let frame = try openModal("""
        meta width = 300
        state page = 0
        Pager(selection: $page) {
            ScrollView { List(spacing: 0) { for i in range(2) key i { Rect().fillWidth().frame(height: 60) } } }
            ScrollView { List(spacing: 0) { for i in range(5) key i { Rect().fillWidth().frame(height: 60) } } }
        }
        """)
        XCTAssertEqual(frame.height, 300)
        draw()
        XCTAssertEqual(Desktop.card?.box, frame)
    }

    func testACardLeavesTheWindowItsName() throws {
        _ = try openModal("title \"Rows\"\nRect().frame(width: 60, height: 30)")
        XCTAssertEqual(Desktop.documents?.window.title, "page")
        XCTAssertTrue(Desktop.close())
        XCTAssertEqual(Desktop.documents?.window.title, "page")
    }

    func testAPopoverLeavesTheWindowItsName() throws {
        _ = try openPopover()
        XCTAssertEqual(Desktop.documents?.window.title, "page")
    }

    func testAModalFollowsTheHeightOfItsContent() throws {
        let frame = try openModal("""
        title "Rows"
        meta width = 300
        meta button = "More"
        state rows = 0
        on primary() { rows = rows + 40 }
        ScrollView { VStack(spacing: 0) { for i in range(0, rows) { Rect().frame(height: 30).fillWidth() } } }
        """, #"["rows": 2]"#)
        XCTAssertEqual(frame, CGRect(x: 90, y: 237, width: 300, height: 166))
        XCTAssertEqual([look("title"), look("button"), look("closes"), look("room")], [.string("Rows"), .string("More"), .bool(false), .double(106)])
        click(CGPoint(x: frame.midX, y: frame.maxY - 40))
        XCTAssertEqual(top?.runtime.value(of: "rows"), .int(42))
        XCTAssertEqual(Desktop.card?.box, CGRect(x: 90, y: 65, width: 300, height: 510))
        size = CGSize(width: 260, height: 2000)
        draw()
        XCTAssertEqual(Desktop.card?.box, CGRect(x: 12, y: 520, width: 236, height: 960))
        top?.show(["rows": .int(3)])
        draw()
        XCTAssertEqual(Desktop.card?.box.height, 196)
    }

    func testAnAnimatedUpdateMovesInsideAModal() throws {
        _ = try openModal("""
        meta width = 300
        state on = false
        ZStack(alignment: .topLeading) { Rect().fill("#ff0000").frame(width: 40, height: 40).offset(x: on ? 100 : 0).id("box") }.fillWidth().frame(height: 100).onTap { withAnimation(1) { on = !on } }.id("area")
        """)
        try tap("area")
        let modal = try XCTUnwrap(top)
        XCTAssertNotNil(modal.painter.wake)
        for (seconds, x) in [(0.0, 0.0), (0.5, 100 * LoomCurve(kind: .timing("easeOut"), duration: 1, delay: 0).progress(at: 0.5)), (0.5, 100), (0, 100)] {
            draw(after: seconds)
            var box: Element?
            modal.runtime.root.forEachDescendant { if $0.style.id == "box" { box = $0 } }
            XCTAssertEqual(modal.painter.shown(try XCTUnwrap(box)).look.turn.x, x, accuracy: 1e-6)
        }
        XCTAssertNil(modal.painter.wake)
    }

    func testTheListScrollsUnderTheHeaderAndShowsItsEdge() throws {
        for (meta, edges) in [("", [0, 1]), ("meta headerActive = true\n", [1, 1]), ("meta headerEdge = false\n", [0, 0])] {
            let frame = try openModal("title \"Rows\"\n" + meta + """
            ScrollView { VStack(spacing: 0) { for i in range(0, 40) { Rect().frame(height: 30).fillWidth().id("row \\(i)") } } }
            """)
            XCTAssertEqual(try place("row 0").minY, frame.minY + 46, meta)
            XCTAssertEqual(count(Desktop.card) { $0.gradient != .null }, edges[0], meta)
            scroll(Float(frame.midX), Float(frame.midY), 0, -20, true)
            draw()
            draw()
            XCTAssertEqual(try place("row 1").minY, frame.minY + 56, meta)
            XCTAssertEqual(count(Desktop.card) { $0.gradient != .null }, edges[1], meta)
        }
    }

    func testAPagedModalIncludesTheHeaderInTheTallestList() throws {
        let frame = try openModal("""
        title "Folders"
        state page = 0
        Pager(selection: $page) {
            ScrollView { Rect().fillWidth().frame(height: 120) }
            ScrollView { Rect().fillWidth().frame(height: 300) }
        }
        """)
        XCTAssertEqual(frame.height, 346)
        top?.change(0) { $0.set("page", .int(1)) }
        draw()
        XCTAssertEqual(Desktop.card?.box, frame)
    }

    func testAModalWithoutAListStartsBelowItsHeader() throws {
        let body = "VStack(spacing: 0) { Rect().frame(width: 100, height: 80).id(\"body\") }"
        for (meta, top, height) in [("title \"Name\"\n", 56, 136), ("meta closeButton = true\n", 56, 136), ("meta header = true\n", 56, 136), ("title \"Name\"\nmeta header = false\n", 0, 80),
                                    ("title \"Name\"\nmeta headerEdge = false\n", 56, 136), ("meta header = true\nmeta headerEdge = false\n", 56, 136), ("meta height = 200\n", 60, 200), ("", 0, 80)] as [(String, CGFloat, CGFloat)] {
            let frame = try openModal(meta + body)
            XCTAssertEqual(frame, CGRect(x: 70, y: (640 - height) / 2, width: 340, height: height), meta)
            XCTAssertEqual(try place("body").minY, frame.minY + top, meta)
        }
        let rows = "ScrollView { VStack(spacing: 0) { for i in range(0, 3) { Rect().frame(height: 30).fillWidth() } } }"
        XCTAssertEqual(try openModal("title \"Name\"\nmeta width = 100\nmeta height = 300\nVStack(spacing: 0) { Rect().frame(height: 80)\n\(rows) }").size, CGSize(width: 280, height: 300))
        XCTAssertEqual(try openModal("title \"Name\"\nmeta width = 100\nmeta height = 300\n\(rows)").size, CGSize(width: 280, height: 136))
    }

    func testThePrimaryButtonFollowsItsState() throws {
        let frame = try openModal("""
        meta button = "Save"
        meta buttonStyle = "destructive"
        meta buttonState = "button"
        meta buttonEnabled = "ready"
        state button = nil
        state ready = true
        state saved = 0
        on primary() { saved = saved + 1 }
        Rect().frame(height: 60)
        """)
        let button = CGPoint(x: frame.midX, y: frame.maxY - 40)
        XCTAssertEqual([look("button"), look("enabled"), look("destructive")], [.string("Save"), .bool(true), .bool(true)])
        XCTAssertEqual(count(Desktop.card) { $0.background == ColorRef(string: "red") }, 1)
        click(button)
        XCTAssertEqual(top?.runtime.value(of: "saved"), .int(1))
        top?.show(["button": .record(["title": .string("Send"), "destructive": .bool(false), "enabled": .bool(false)])])
        draw()
        XCTAssertEqual([look("button"), look("enabled"), look("destructive")], [.string("Send"), .bool(true), .bool(false)])
        XCTAssertEqual(count(Desktop.card) { $0.background == ColorRef(string: "red") }, 0)
        top?.show(["ready": .bool(false), "button": .record(["enabled": .bool(true)])])
        draw()
        XCTAssertEqual([look("button"), look("destructive")], [.string("Save"), .bool(true)])
        XCTAssertEqual(look("enabled"), .bool(false))
        click(button)
        XCTAssertEqual(top?.runtime.value(of: "saved"), .int(1))
    }

    func testReturnRunsTheReturnKeyOfAModalAndStopsThere() throws {
        _ = try openModal("""
        meta returnKey = "send"
        state sent = 0
        state text = ""
        on send() { sent = sent + 1 }
        VStack(spacing: 0) {
            TextField("Text", text: $text).id("plain").frame(width: 200, height: 30)
            TextField("Text", text: $text).onTap { sent = 10 }.id("own").frame(width: 200, height: 30)
        }
        """)
        for (field, sent) in [(nil, 1), ("plain", 2), ("own", 10)] as [(String?, Int)] {
            if let field { try tap(field) }
            try press("enter")
            XCTAssertEqual(top?.runtime.value(of: "sent"), .int(sent))
        }
        _ = try openModal("Rect().frame(height: 60)")
        try press("enter")
        XCTAssertEqual(page?.runtime.value(of: "keys"), .int(0))
        XCTAssertNotNil(Desktop.card)
        let source = "meta returnKey = \"send\"\nstate sent = 0\non send() { sent = sent + 1 }\nRect().fillWidth().fillHeight().onTap { emit(\"open\", \"popover\") }.id(\"open\")"
        try write("page", source)
        try write("popover", "meta presentation = \"popover\"\n" + source)
        try start()
        try press("enter")
        try tap("open")
        try press("enter")
        XCTAssertEqual(Desktop.layers.map { $0.screen.runtime.value(of: "sent") }, [.int(2), .int(0)])
    }

    func testAModalTakesEscapeBeforeItCloses() throws {
        _ = try openModal("state text = \"\"\non key(name) { text = name }\nRect().frame(height: 60)")
        try press("escape")
        XCTAssertEqual(top?.runtime.value(of: "text"), .string("escape"))
        XCTAssertNotNil(Desktop.card)
        XCTAssertEqual(page?.runtime.value(of: "keys"), .int(0))
    }

    func testEscapeLeavesAFieldAndThenClosesTheModal() throws {
        _ = try openModal("state text = \"\"\nVStack { TextField(\"Text\", text: $text).id(\"field\") }")
        try tap("field")
        XCTAssertEqual(top?.holdsKeyboard, true)
        try press("escape")
        XCTAssertEqual(top?.holdsKeyboard, false)
        XCTAssertNotNil(Desktop.card)
        weak var closed: Screen?
        closed = top
        try press("escape")
        XCTAssertNil(Desktop.card)
        rest()
        XCTAssertNil(closed)
        XCTAssertNil(Desktop.card)
        XCTAssertTrue(isAtHome)
        XCTAssertEqual(page?.runtime.value(of: "keys"), .int(0))
        try press("left")
        XCTAssertEqual(page?.runtime.value(of: "keys"), .int(1))
    }

    func testAModalFindsAViewWhereItsMatrixDrawsIt() throws {
        _ = try openModal("""
        state taps = 0
        ZStack { Rect().frame(width: 40, height: 20).transform(matrix: [0, 1, -1, 0, 100, 0]).onTap { taps = taps + 1 }.id("moved") }.fillWidth().frame(height: 80)
        """)
        let place = try place("moved")
        XCTAssertEqual(place.size, CGSize(width: 20, height: 40))
        click(CGPoint(x: place.midX, y: place.minY + 2))
        click(CGPoint(x: place.midX - 100, y: place.midY))
        XCTAssertEqual(top?.runtime.value(of: "taps"), .int(1))
    }

    func testAModalTakesTheKeyboardAndThePointerFromThePage() throws {
        try write("page", """
        state text = ""
        state inside = false
        on go() { emit("open", "modal") }
        VStack(spacing: 0) {
            TextField("Text", text: $text).id("text").frame(width: 200, height: 30)
            Rect().frame(width: 60, height: 30).onHover { inside = hovering }.id("box")
        }
        """)
        try write("modal", "meta presentation = \"modal\"\nRect().frame(height: 60)")
        try start()
        try tap("text")
        let box = try place("box")
        move(to: CGPoint(x: box.midX, y: box.midY))
        XCTAssertNotNil(DocumentMenu.show([.string("One")], from: try XCTUnwrap(page), .init(picked: { _ in self.notes.append("closed") })))
        XCTAssertEqual([page?.holdsKeyboard, page?.runtime.value(of: "inside")?.isTruthy, page?.send("go")], [true, true, true])
        draw()
        XCTAssertNotNil(Desktop.card)
        XCTAssertEqual([page?.holdsKeyboard, page?.runtime.value(of: "inside")?.isTruthy], [false, false])
        XCTAssertEqual(notes, ["closed"])
    }

    func testAModalReceivesTheKeysWhereverThePointerIs() throws {
        for meta in ["", "meta acceptsFocus = false\n"] {
            let frame = try openModal(meta + "state pressed = \"\"\non key(name) { pressed = name }\nRect().frame(height: 60)")
            for (name, p) in [("left", CGPoint(x: frame.midX, y: frame.midY)), ("right", CGPoint(x: 1, y: 1))] {
                move(to: p)
                try press(name)
                XCTAssertEqual([top?.runtime.value(of: "pressed"), page?.runtime.value(of: "keys")], [.string(name), .int(0)], meta)
            }
        }
    }

    func testAPressBesideAModalClosesItAndNeverReachesThePage() throws {
        let source = "meta closeButton = true\nRect().frame(height: 60)", frame = try openModal(source)
        click(CGPoint(x: frame.midX, y: frame.minY + 28))
        XCTAssertNotNil(Desktop.card)
        click(CGPoint(x: frame.midX, y: frame.maxY + 40))
        XCTAssertNil(Desktop.card)
        XCTAssertEqual(page?.runtime.value(of: "clicks"), .int(0))
        try tap("open")
        click(CGPoint(x: frame.minX + 28, y: frame.minY + 28))
        XCTAssertNil(Desktop.card)
        click(CGPoint(x: frame.midX, y: frame.maxY + 40))
        XCTAssertEqual(page?.runtime.value(of: "clicks"), .int(1))
    }

    func testAPopoverOpensAtItsControlInsideTheWindow() throws {
        XCTAssertEqual(try openPopover(), CGRect(x: 12, y: 54, width: 200, height: 100))
        XCTAssertEqual(try openPopover(trailing: true), CGRect(x: 268, y: 54, width: 200, height: 100))
        XCTAssertEqual(try openPopover(low: true), CGRect(x: 12, y: 486, width: 200, height: 100))
        XCTAssertEqual(look("shadow"), .double(0.3))
        _ = try openPopover("meta background = \"clear\"")
        XCTAssertEqual([look("surface"), look("shadow")], [.string("#00000000"), .double(0)])
        _ = try openPopover("meta background = \"clear\"\nmeta popoverBackground = \"red\"")
        XCTAssertEqual(look("surface"), top.map { .string("#" + String($0.ink("red").packed, radix: 16)) })
        try "{\"direction\": \"rtl\"}".write(to: folder.appendingPathComponent("popover.mock.json"), atomically: true, encoding: .utf8)
        XCTAssertEqual(try openPopover(trailing: true), CGRect(x: 268, y: 54, width: 200, height: 100))
        XCTAssertEqual(try place("own").minX, 278)
        XCTAssertEqual(try openPopover(), CGRect(x: 12, y: 54, width: 200, height: 100))
    }

    func testAPopoverFollowsAReplacementAnchorInItsPage() throws {
        try write("page", """
        state on = false
        state visibility = "visible"
        on poke() { on = !on }
        on showAnchor(value) { visibility = value }
        ZStack {
            if visibility != "removed" {
                if on {
                    Rect().fill(.accent).frame(width: 40, height: 40).onTap { emit("open", "popover") }.id("anchor")
                } else {
                    Rect().fill(.text).frame(width: 40, height: 40).onTap { emit("open", "popover") }.id("anchor")
                }
            }
        }.hidden(visibility == "hidden")
        """)
        try write("popover", """
        meta presentation = "popover"
        meta width = 60
        meta height = 50
        meta autoclose = false
        Rect().fillWidth().fillHeight().onTap {}.id("anchor")
        """)
        try start()
        let source = try XCTUnwrap(page)
        let original = try XCTUnwrap(source.element(withId: "anchor"))
        let point = try source.tapPoint("anchor")
        click(point)
        let popover = try XCTUnwrap(Desktop.card)

        XCTAssertTrue(source.send("poke"))
        draw()
        let replacement = try XCTUnwrap(source.element(withId: "anchor"))
        XCTAssertFalse(replacement === original)
        XCTAssertFalse(LoomLazyAnchor.isAttached(original, in: source.runtime))
        XCTAssertEqual(try source.tapPoint("anchor"), point)
        XCTAssertTrue(Desktop.card === popover)

        XCTAssertTrue(source.send("showAnchor", [.string("hidden")]))
        draw()
        XCTAssertTrue(source.hasElement("anchor"))
        XCTAssertThrowsError(try source.tapPoint("anchor"))
        XCTAssertNil(Desktop.card)

        XCTAssertTrue(source.send("showAnchor", [.string("visible")]))
        draw()
        click(point)
        XCTAssertNotNil(Desktop.card)
        XCTAssertTrue(source.send("showAnchor", [.string("removed")]))
        draw()
        XCTAssertFalse(source.hasElement("anchor"))
        XCTAssertNil(Desktop.card)
        XCTAssertTrue(isAtHome)
    }

    func testUnderTheBarOfAWindowWithItsOwnFrameAPopoverStaysAtItsControl() throws {
        hold(DesktopStage.frameInset, { _, _ in 36 }) { DesktopStage.frameInset = $0 }
        let frame = try openPopover()
        XCTAssertEqual(frame, CGRect(x: 12, y: 54, width: 200, height: 100))
        XCTAssertEqual(Desktop.card?.screen.placement.apply(.zero), CGPoint(x: 12, y: 90))
        move(to: CGPoint(x: frame.midX, y: frame.maxY + 36 + 15))
        draw(after: 1)
        XCTAssertNotNil(Desktop.card)
        move(to: CGPoint(x: frame.midX, y: frame.maxY + 36 + 60))
        draw(after: 0.1)
        draw(after: 0.15)
        XCTAssertNil(Desktop.card)
        try tap("open")
        Desktop.documents?.leavePopovers(at: CGPoint(x: frame.midX, y: frame.maxY + 20))
        XCTAssertNotNil(Desktop.card)
        Desktop.documents?.leavePopovers(at: CGPoint(x: frame.midX, y: frame.minY + 10))
        XCTAssertNil(Desktop.card)
    }

    func testAPopoverClosesWhenThePointerLeaves() throws {
        let frame = try openPopover(), outside = CGPoint(x: frame.midX, y: frame.maxY + 60)
        for p in [CGPoint(x: frame.midX, y: frame.maxY + 15), CGPoint(x: 50, y: 25)] {
            move(to: p)
            draw(after: 1)
            XCTAssertNotNil(Desktop.card)
        }
        move(to: outside, held: true)
        draw(after: 1)
        XCTAssertNotNil(Desktop.card)
        move(to: outside)
        draw(after: 0.1)
        XCTAssertNotNil(Desktop.card)
        draw(after: 0.15)
        XCTAssertNil(Desktop.card)
        XCTAssertTrue(isAtHome)
        _ = try openPopover("meta autoclose = false")
        move(to: outside)
        draw(after: 1)
        XCTAssertNotNil(Desktop.card)
        size.width -= 40
        draw()
        XCTAssertNil(Desktop.card)
    }

    func testAPressBesideAPopoverClosesItAndReachesThePage() throws {
        for meta in ["", "meta autoclose = false"] {
            let frame = try openPopover(meta)
            click(CGPoint(x: frame.midX, y: frame.maxY + 10))
            XCTAssertNil(Desktop.card)
            XCTAssertEqual(page?.runtime.value(of: "clicks"), .int(1))
        }
        let frame = try openPopover()
        scroll(Float(frame.midX), Float(frame.maxY + 10), 0, -20, true)
        XCTAssertNil(Desktop.card)
        _ = try openPopover()
        try tap("text")
        XCTAssertNil(Desktop.card)
        XCTAssertEqual(page?.holdsKeyboard, true)
        _ = try openPopover()
        try tap("done")
        XCTAssertNil(Desktop.card)
        XCTAssertEqual(page?.runtime.value(of: "clicks"), .int(0))
    }

    func testAPopoverReportsAClickedStepWhenItCloses() throws {
        let frame = try openPopover(), below = CGPoint(x: frame.midX, y: frame.maxY + 60)
        XCTAssertTrue(Desktop.close())
        try write("popover", """
        meta presentation = "popover"
        meta width = 200
        meta height = 100
        state picks = []
        VStack(spacing: 0) {
            StepSlider(value: 0, steps: ["A", "B", "C"]).padding(h: 14, v: 12).fillWidth().onChange { picks = picks + [newValue] }.id("steps")
        }
        """)
        let ways: [() throws -> Void] = [{ self.move(to: below); self.draw(after: 0.25) }, { self.click(below) }, { try self.press("escape") }]
        for leave in ways {
            try tap("open")
            let popover = top, steps = try place("steps")
            click(CGPoint(x: steps.maxX - 14, y: steps.minY + 47))
            XCTAssertEqual(popover?.runtime.value(of: "picks"), .list([]))
            try leave()
            XCTAssertNil(Desktop.card)
            draw(after: 1)
            XCTAssertEqual(popover?.runtime.value(of: "picks"), .list([.int(2)]))
        }
    }

    private func openNested(_ depth: Int = 2, _ meta: String = "") throws -> [OpenedDocument] {
        let names = ["page", "first", "second", "third"], sizes = [CGSize.zero, CGSize(width: 200, height: 80), CGSize(width: 160, height: 120), CGSize(width: 60, height: 40)]
        for (i, name) in names.enumerated() {
            try write(name, (i == 0 ? "" : "meta presentation = \"popover\"\nmeta width = \(Int(sizes[i].width))\nmeta height = \(Int(sizes[i].height))\n") + (i == 1 ? meta : "") + """

            state clicks = 0
            on next(name) { emit("open", name) }
            ZStack(alignment: .topLeading) {
                Rect().fillWidth().fillHeight().onTap { clicks = clicks + 1 }
                Rect().frame(width: 40, height: 20).margin(leading: 10, top: 10).onTap { emit("open", "\(i < 3 ? names[i + 1] : "")") }.id("\(name)")
            }.fillWidth().fillHeight()
            """)
        }
        try write("other", "meta presentation = \"popover\"\nmeta width = 60\nmeta height = 40\nRect()")
        try write("modal", "meta presentation = \"modal\"\nRect().frame(height: 60)")
        try start()
        for name in names.prefix(depth) {
            try tap(name)
            draw(after: 0.1)
        }
        let cards = Array(Desktop.layers.dropFirst())
        guard cards.count == depth else { throw Failure("\(cards.count) of \(depth) popovers are open") }
        return cards
    }

    private func isOpen(_ cards: OpenedDocument...) -> Bool { Desktop.layers.dropFirst().elementsEqual(cards, by: ===) }

    func testAPopoverOpenedFromAPopoverLiesAtItsControl() throws {
        for meta in ["", "meta autoclose = false"] {
            let cards = try openNested(3, meta)
            XCTAssertEqual(cards.map { $0.screen.title }, ["first", "second", "third"], meta)
            for (name, card) in zip(["page", "first", "second"], cards) { XCTAssertEqual(card.box.minY, try place(name).maxY + 4, name) }
            draw(after: 1)
            XCTAssertTrue(isOpen(cards[0], cards[1], cards[2]))
            try press("escape")
            XCTAssertTrue(isOpen(cards[0], cards[1]))
            try press("escape")
            XCTAssertTrue(isOpen(cards[0]))
            try press("escape")
            XCTAssertTrue(isOpen())
        }
    }

    func testAPopoverReplacesTheOnesAboveItsOpener() throws {
        for (opener, next, meta, left) in [("first", "other", "", ["first", "other"]), ("page", "other", "", ["other"]), ("second", "modal", "", ["modal"]),
                                           ("page", "other", "meta autoclose = false", ["first", "other"]), ("second", "modal", "meta autoclose = false", ["first", "modal"])] {
            _ = try openNested(2, meta)
            XCTAssertEqual(Desktop.layers.first { $0.screen.title == opener }?.screen.send("next", [.string(next)]), true)
            draw()
            XCTAssertEqual(Desktop.layers.dropFirst().map(\.screen.title), left, "\(next) from \(opener) \(meta)")
        }
    }

    func testAPopoverClosesWithTheOneItWasOpenedFrom() throws {
        let cards = try openNested(3)
        XCTAssertTrue(Desktop.documents?.close(cards[1]) == true)
        draw()
        XCTAssertTrue(isOpen(cards[0]))
        try tap("first")
        XCTAssertEqual(Desktop.layers.count, 3)
        XCTAssertTrue(Desktop.documents?.close(cards[0]) == true)
        draw()
        XCTAssertTrue(isOpen())
    }

    func testAPressBesideNestedPopoversClosesOnlyThoseItMisses() throws {
        let cards = try openNested()
        click(CGPoint(x: cards[0].box.maxX - 5, y: cards[0].box.minY + 5))
        XCTAssertTrue(isOpen(cards[0]))
        XCTAssertEqual(cards[0].screen.runtime.value(of: "clicks"), .int(1))
        try tap("first")
        XCTAssertEqual(Desktop.layers.count, 3)
        click(CGPoint(x: size.width - 5, y: size.height - 5))
        XCTAssertTrue(isOpen())
        XCTAssertEqual(page?.runtime.value(of: "clicks"), .int(1))
    }

    func testAPopoverStaysWhileThePointerIsInTheOneOpenedFromIt() throws {
        let cards = try openNested()
        move(to: CGPoint(x: cards[1].box.midX, y: cards[1].box.maxY - 5))
        XCTAssertGreaterThan(cards[1].box.maxY - 5, cards[0].box.maxY + 30)
        draw(after: 1)
        XCTAssertTrue(isOpen(cards[0], cards[1]))
        move(to: CGPoint(x: cards[0].box.maxX - 5, y: cards[0].box.minY + 5))
        draw(after: 0.25)
        XCTAssertTrue(isOpen(cards[0]))
        draw(after: 1)
        XCTAssertTrue(isOpen(cards[0]))
        try tap("first")
        let next = try XCTUnwrap(Desktop.card)
        move(to: CGPoint(x: size.width - 5, y: size.height - 5))
        draw(after: 0.25)
        XCTAssertFalse(isOpen(cards[0], next))
        draw(after: 0.25)
        XCTAssertTrue(isOpen())
    }

    func testAModalReplacesThePopoverThatOpensIt() throws {
        _ = try openPopover("on key(name) { text = name }\non next() { emit(\"open\", \"modal\") }")
        try write("modal", "meta presentation = \"modal\"\nRect().frame(height: 60)")
        try press("escape")
        XCTAssertEqual(top?.runtime.value(of: "text"), .string("escape"))
        XCTAssertEqual(top?.send("next"), true)
        draw()
        XCTAssertEqual([Desktop.layers.count, Desktop.card is DocumentCard ? 1 : 0], [2, 1])
        try press("escape")
        XCTAssertTrue(isAtHome)
    }

    func testAMenuInAPopoverComesFirst() throws {
        let frame = try openPopover("meta acceptsFocus = true"), outside = CGPoint(x: frame.midX, y: frame.maxY + 60)
        func showMenu() throws { XCTAssertNotNil(DocumentMenu.show([.string("One")], from: try XCTUnwrap(top), .init(picked: { _ in self.notes.append("closed") }))) }
        try showMenu()
        move(to: outside)
        draw(after: 1)
        XCTAssertNotNil(Desktop.card)
        try press("escape")
        try showMenu()
        click(outside)
        XCTAssertEqual(notes, ["closed", "closed"])
        XCTAssertNotNil(Desktop.card)
        try tap("own")
        let popover = top
        XCTAssertEqual(popover?.holdsKeyboard, true)
        try showMenu()
        XCTAssertTrue(Desktop.close())
        XCTAssertEqual(notes, ["closed", "closed", "closed"])
        XCTAssertEqual(popover?.holdsKeyboard, false)
    }

    func testAPopoverLeavesTheKeyboardToThePage() throws {
        for accepts in [false, true] {
            _ = try openPopover(accepts ? "meta acceptsFocus = true" : "")
            XCTAssertEqual(page?.focus(on: "text"), true)
            draw()
            try tap("own")
            Desktop.screen?.type("ac")
            try press("left")
            Desktop.screen?.type("b")
            draw()
            XCTAssertEqual([page, top].map { $0?.runtime.value(of: "text") }, accepts ? [.string(""), .string("abc")] : [.string("abc"), .string("")])
            try press("escape")
            XCTAssertNil(Desktop.card)
            XCTAssertEqual(page?.holdsKeyboard, !accepts)
            XCTAssertEqual(page?.focus(on: "text"), true)
            try Desktop.show(Screen(Options([path("popover")])), from: XCTUnwrap(page))
            XCTAssertEqual(page?.holdsKeyboard, !accepts)
        }
    }

    func testTheFirstFieldOfAModalTakesTheKeyboard() throws {
        let field = "TextField(\"Text\", text: $text).id(\"field\")"
        for (views, focused, typed) in [
            ("CodeField(count: 5, code: $text).id(\"code\")\n" + field, "code", "12345"),
            ("SearchField(\"Find\", text: $text).id(\"search\")\n" + field, "search", "12345"),
            ("TextField(\"Off\", text: $other).id(\"off\").disabled(true)\n" + field, "field", "12345"),
            ("if false { TextField(\"Gone\", text: $other).id(\"gone\") }\nTextField(\"Hidden\", text: $other).id(\"hidden\").hidden(true)\n" + field, "field", "12345"),
            ("TextField(\"Off\", text: $other).id(\"off\").disabled(true)", "", ""),
            ("Text(\"No field\")", "", ""),
        ] {
            _ = try openModal("state text = \"\"\nstate other = \"\"\nVStack { \(views)\nText(focusedField) }")
            XCTAssertEqual(top?.runtime.value(of: "$focusedField"), .string(focused), views)
            Desktop.screen?.type("12345")
            draw()
            XCTAssertEqual(["text", "other"].map { top?.runtime.value(of: $0) }, [.string(typed), .string("")], views)
        }
    }

    func testAModalCanOpenWithoutTheFocus() throws {
        for meta in ["autoFocus", "acceptsFocus"] {
            _ = try openModal("meta \(meta) = false\nstate text = \"\"\nTextField(\"Text\", text: $text).id(\"field\")")
            XCTAssertEqual(top?.holdsKeyboard, false, meta)
            XCTAssertEqual(top?.focus(on: "field"), true, meta)
        }
    }

    func testTheTypeFocusOfAModalComesBeforeItsFirstField() throws {
        for (meta, focused) in [("\"search\"", "search"), ("\"off\"", "first"), ("\"missing\"", "first"), ("\"search\"\nmeta autoFocus = false", "")] {
            _ = try openModal("""
            meta typeFocus = \(meta)
            state text = ""
            VStack {
                TextField("First", text: $text).id("first")
                TextField("Off", text: $text).id("off").disabled(true)
                SearchField("Find", text: $text).id("search")
                Text(focusedField)
            }
            """)
            XCTAssertEqual(top?.runtime.value(of: "$focusedField"), .string(focused), meta)
        }
    }

    func testAModalFocusesOnlyOnce() throws {
        _ = try openModal("state text = \"\"\nTextField(\"Text\", text: $text).id(\"field\")")
        XCTAssertEqual(top?.holdsKeyboard, true)
        top?.unfocus()
        draw(after: 1)
        XCTAssertEqual(top?.holdsKeyboard, false)
    }

    func testAPopoverFocusesItsFieldOnlyIfItAcceptsTheFocus() throws {
        for accepts in [false, true] {
            _ = try openPopover(accepts ? "meta acceptsFocus = true" : "")
            XCTAssertEqual([page, top].map { $0?.holdsKeyboard }, [false, accepts])
            try press("escape")
            XCTAssertEqual(page?.holdsKeyboard, false)
        }
    }

    func testOnlyADocumentOfTheSameFolderOpens() throws {
        try write("inner/page", "state name = \"\"\nRect().fillWidth().fillHeight().onTap { emit(\"open\", name) }.id(\"open\")")
        for name in ["outside", "inner/other", "inner/.hidden", "inner/components", "inner/other.default"] { try write(name, "Rect()") }
        try start("inner/page")
        for name in ["../outside", "./other", path("outside"), "other.loom", ".hidden", "components", "other.default", "missing", ""] {
            page?.show(["name": .string(name)])
            draw()
            try tap("open")
            XCTAssertEqual(Desktop.layers.count, 1, name)
            XCTAssertEqual(notes, ["cannot open \(name): its folder has no such document"])
            notes = []
        }
        page?.show(["name": .string("other")])
        draw()
        try tap("open")
        XCTAssertEqual(top?.title, "other")
        XCTAssertNil(Desktop.card)
        XCTAssertTrue(Desktop.layers.last is DocumentPage)
        draw(after: 0.5)
        try press("escape")
        draw(after: 0.5)
        XCTAssertTrue(isAtHome)
    }

    func testADocumentOpensWithWhatItRequires() throws {
        try write("page", """
        state peer = nil
        Rect().fillWidth().fillHeight().onTap { emit("open", "chat", ["peer": peer]) }.id("open")
        """)
        try write("chat", "requires peer, account\nstate peer = nil\nText(\"Chat \\(peer)\").onTap { emit(\"close\") }.id(\"done\")")
        try start()
        try tap("open")
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(notes, ["chat needs peer"])
        page?.show(["peer": .int(7)])
        draw()
        try tap("open")
        XCTAssertEqual(top?.runtime.value(of: "peer"), .int(7))
        draw(after: 0.5)
        try tap("done")
        XCTAssertEqual(Desktop.layers.count, 1)
        XCTAssertEqual(notes, ["chat needs peer"])
    }

    func testAnOpenedDocumentLooksLikeItsOpener() throws {
        try write("inner/parts", "component Badge(text) { Text(text).id(\"badge\") }")
        let strings = folder.appendingPathComponent("words.strings")
        try "\"Title\" = \"Titel\";\n\"Save\" = \"Sichern\";".write(to: strings, atomically: true, encoding: .utf8)
        try write("page", "Rect().fillWidth().fillHeight().onTap { emit(\"open\", \"modal\") }.id(\"open\")")
        try write("modal", "title \"Title\"\nmeta presentation = \"modal\"\nmeta button = \"Save\"\nVStack { Badge(text: \"New\") }")
        try start("page", ["--prelude", path("inner/parts"), "--strings", strings.path])
        page?.repaint(dark: true)
        let readings = StringsFiles.readings
        try tap("open")
        XCTAssertEqual(StringsFiles.readings, readings)
        XCTAssertNoThrow(try place("badge"))
        XCTAssertEqual([look("title"), look("button")], [.string("Titel"), .string("Sichern")])
        XCTAssertEqual([top, Desktop.card?.chrome?.screen].map { $0?.type.palette.isDark }, [true, true])
    }

    func testADocumentStartedByItselfIsShownAsACard() throws {
        try write("modal", "meta presentation = \"modal\"\nmeta width = 500\nRect().frame(height: 60)")
        try start("modal")
        XCTAssertEqual(Desktop.screen?.initialSize, CGSize(width: 580, height: 700))
        size = CGSize(width: 580, height: 700)
        draw()
        XCTAssertEqual(Desktop.card?.box, CGRect(x: 40, y: 320, width: 500, height: 60))
        try press("escape")
        click(CGPoint(x: 5, y: 5))
        XCTAssertNotNil(Desktop.card)
        try start("modal", ["--size", "300x200"])
        XCTAssertEqual(Desktop.screen?.initialSize, CGSize(width: 300, height: 200))
        try start("modal", ["--fixture"])
        XCTAssertNil(Desktop.card)
        XCTAssertEqual(Desktop.screen?.title, "modal")
        try write("popover", "meta presentation = \"popover\"\nmeta width = 900\nmeta height = 900\nRect()")
        try start("popover")
        XCTAssertEqual(Desktop.card?.box, CGRect(x: 12, y: 12, width: 556, height: 676))
    }

    func testAssistiveTechnologySeesOnlyTheModal() throws {
        _ = try openModal("title \"Name\"\nmeta closeButton = true\nmeta button = \"Save\"\nText(\"Body\")")
        XCTAssertEqual(Desktop.screen?.accessNodes().map(\.label), ["Name", "Close", "Save", "Body"])
        for (meta, labels) in [("", ["Name", "Body"]), ("meta header = false\n", ["Body"])] {
            _ = try openModal("title \"Name\"\n\(meta)Text(\"Body\")")
            XCTAssertEqual(Desktop.screen?.accessNodes().map(\.label), labels)
        }
        _ = try openPopover()
        let nodes = try XCTUnwrap(Desktop.screen?.accessNodes())
        XCTAssertEqual(nodes.filter { $0.element.style.id == "open" }.count, 1)
        XCTAssertEqual(nodes.filter { $0.element.style.id == "own" }.count, 1)
    }

    func testAssistiveTechnologySeesOnlyTheEditMenuOfACard() throws {
        for isModal in [true, false] {
            _ = isModal ? try openModal("meta closeButton = true\nstate text = \"\"\nVStack { TextField(\"Text\", text: $text).id(\"own\").frame(width: 200, height: 30) }")
                : try openPopover("meta acceptsFocus = true")
            let window = try XCTUnwrap(Desktop.screen), field = try place("own")
            let close = try XCTUnwrap(window.accessNodes().first { isModal ? $0.label == "Close" : $0.element.style.id == "done" })
            mouse(1, Float(field.midX), Float(field.midY), 1, 1, 0)
            draw()
            XCTAssertEqual(window.accessNodes().map(\.label), EditMenu.Command.editing.map { $0.title { _ in nil } })
            close.screen?.perform(close, .press, value: .nan, text: "")
            XCTAssertNotNil(Desktop.card)
            try press("escape")
            close.screen?.perform(close, .press, value: .nan, text: "")
            XCTAssertNil(Desktop.card)
        }
    }

    func testAScreenReaderSetsAMenuSliderWithoutLeavingTheFieldOfACard() throws {
        _ = try openPopover("meta acceptsFocus = true")
        try tap("own")
        var values: [Double] = []
        let row = Value.record(["title": .string("Speed"), "slider": .record(["max": .int(2), "value": .int(1)])])
        XCTAssertNotNil(DocumentMenu.show([row], from: try XCTUnwrap(top), .init(picked: { _ in }, slid: { _, _, value, _ in values.append(value) })))
        draw()
        let window = try XCTUnwrap(Desktop.screen), slider = try XCTUnwrap(window.accessNodes().first { $0.role == .slider })
        window.described = [Screen.Described(id: slider.id, part: slider.part): slider]
        window.perform(slider.id, part: slider.part, action: Access.Action.edit.rawValue, value: 1.5, text: "")
        XCTAssertEqual(values, [1.5])
        XCTAssertEqual(top?.holdsKeyboard, true)
    }

    func testStepsAndPicturesFindTheElementsOfACard() throws {
        let body = "state taps = 0\nVStack { Rect().fill(taps == 1 ? \"green\" : \"red\").frame(width: 70, height: 50).onTap { taps = taps + 1 }.id(\"box\") }"
        try write("plain", body)
        try write("modal", "meta presentation = \"modal\"\n" + body)
        let plain = try shot("plain", "--tap", "box", "--wait", "1", "--element", "box")
        let tree = folder.appendingPathComponent("tree.json")
        XCTAssertEqual(try shot("modal", "--tap", "box", "--wait", "1", "--element", "box", "--tree", tree.path), plain)
        let rows = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: tree)) as? [[String: Any]])
        XCTAssertEqual(rows.compactMap { $0["id"] as? String }, ["box"])
        XCTAssertEqual(plain[16..<24].map { $0 }, [0, 0, 0, 140, 0, 0, 0, 100])
        XCTAssertEqual(top?.runtime.value(of: "taps"), .int(1))
    }

    func testAClearPopoverDrawsNoBackgroundOfItsOwn() throws {
        let body = "meta presentation = \"popover\"\nmeta popoverBackground = \"red\"\nVStack { Rect().frame(width: 40, height: 40).padding(20).id(\"box\") }"
        try write("clear", "meta background = \"clear\"\n" + body)
        try write("red", "meta background = \"red\"\n" + body)
        try write("usual", body)
        let red = try shot("red", "--element", "box")
        for name in ["clear", "usual"] { XCTAssertEqual(try shot(name, "--element", "box"), red, name) }
    }

    func testDocumentsMayOpenAndCloseWhileTheStackChanges() throws {
        func names() -> [String] {
            draw()
            return Desktop.layers.map(\.screen.title)
        }
        let done = "on done() { emit(\"close\") }\n", opens = "Rect().frame(height: 60).onTap { emit(\"open\", \"next\") }.id(\"next\")"
        try write("next", "meta presentation = \"modal\"\nRect().frame(height: 80)")
        func showMenu() throws { XCTAssertNotNil(DocumentMenu.show([.string("One")], from: try XCTUnwrap(top), .init(picked: { _ in self.notes.append("\(Desktop.layers.count)") }))) }
        _ = try openModal(opens)
        try showMenu()
        try Desktop.show(Screen(Options([path("next")])), from: XCTUnwrap(top))
        draw()
        try showMenu()
        XCTAssertTrue(Desktop.close())
        XCTAssertEqual(notes, ["3", "2"])
        _ = try openModal("Rect().frame(height: 60).onHover { if !hovering { emit(\"close\") } }.onTap { emit(\"open\", \"next\") }.id(\"next\")")
        try tap("next")
        XCTAssertEqual(names(), ["page", "next"])
        try press("escape")
        XCTAssertEqual(names(), ["page"])
        _ = try openModal(done + "state text = \"\"\nTextField(\"Text\", text: $text).onFocus { if !focused { emit(\"open\", \"next\") } }.id(\"field\").frame(width: 200, height: 30)")
        try tap("field")
        XCTAssertEqual(top?.send("done"), true)
        XCTAssertEqual(names(), ["page", "next"])
        try press("escape")
        XCTAssertEqual(names(), ["page"])
        for (meta, left) in [("\"modal\"", ["page", "next"]), ("\"popover\"\nmeta autoclose = false", ["page"])] {
            try write("next", "meta presentation = \(meta)\nRect().frame(height: 80)")
            _ = try openModal(done + opens)
            let modal = top
            try tap("next")
            XCTAssertEqual(names(), ["page", "modal", "next"])
            XCTAssertEqual(modal?.send("done"), true)
            XCTAssertEqual(names(), left)
            try press("escape")
            XCTAssertEqual(names(), ["page"])
        }
    }

    private func writeFocusLibrary() throws {
        let library = #"[{"name":"ui","summary":"","functions":[{"name":"focus","summary":"","kind":"action","access":"user","parameters":["id","selectAll"],"parameterTypes":["string","bool"],"optional":1}]}]"#
        try "".write(to: folder.appendingPathComponent("inner/prelude.loom"), atomically: true, encoding: .utf8)
        try library.write(to: folder.appendingPathComponent("inner/TelegramLibraries.json"), atomically: true, encoding: .utf8)
    }

    func testAModalKeepsTheFieldThatOnAppearHasFocused() throws {
        try writeFocusLibrary()
        try write("page", #"Rect().frame(width: 60, height: 30).onTap { emit("open", "card") }.id("open")"#)
        try write("card", """
        import ui
        meta presentation = "modal"
        state text = ""
        VStack { TextField("First", text: $text).id("first"); TextField("Second", text: $text).id("second"); Text(focusedField) }.onAppear { ui.focus("second") }
        """)
        try start("page", ["--prelude", path("inner/prelude")])
        try tap("open")
        XCTAssertEqual(top?.runtime.value(of: "$focusedField"), .string("second"))
    }

    func testOnlyTheDocumentWithTheKeyboardTakesTheFocus() throws {
        let field = "import ui\nstate text = \"\"\non find() { ui.focus(\"field\") }\nTextField(\"Text\", text: $text).id(\"field\").frame(width: 200, height: 30)"
        try writeFocusLibrary()
        try write("page", field.replacingOccurrences(of: "TextField", with: "on start() { emit(\"open\", \"card\"); ui.focus(\"field\") }\nTextField"))
        for (meta, owner) in [("\"modal\"", 1), ("\"popover\"", 0), ("\"popover\"\nmeta acceptsFocus = true", 1)] {
            try write("card", field.replacingOccurrences(of: "import ui\n", with: "import ui\nmeta presentation = \(meta)\n"))
            try start("page", ["--prelude", path("inner/prelude")])
            XCTAssertEqual(page?.send("start"), true)
            draw()
            let documents = Desktop.layers.map(\.screen)
            for order in [documents, documents.reversed()] {
                for document in order {
                    XCTAssertTrue(document.send("find"))
                    draw()
                    draw()
                }
                XCTAssertEqual(documents.map(\.holdsKeyboard), [owner == 0, owner == 1], meta)
            }
            let session = try XCTUnwrap(documents[owner].painter.field?.session)
            Desktop.screen?.edit(0, session: session, range: nil, text: "abc", selected: nil)
            draw()
            XCTAssertEqual(documents.map { $0.runtime.value(of: "text") }, owner == 0 ? [.string("abc"), .string("")] : [.string(""), .string("abc")], meta)
            XCTAssertTrue(Desktop.close())
            draw()
            XCTAssertEqual(page?.holdsKeyboard, true, meta)
        }
    }

    func testAPopoverAndThePageDoNotTakeTheKeyboardFromEachOther() throws {
        let views = "VStack(spacing: 0) { TimePicker(time: [\"hours\": 9, \"minutes\": 5]).frame(width: 120, height: 30).id(\"time\")\nTextField(\"Text\", text: $text).id(\"field\").frame(width: 120, height: 30) }"
        for (owner, meta) in ["", "\nmeta acceptsFocus = true"].enumerated() {
            _ = try openPopover()
            try write("popover", "meta presentation = \"popover\"\(meta)\nstate text = \"\"\n" + views)
            try start()
            try tap("open")
            let documents = Desktop.layers.map(\.screen), expected = [owner == 0, owner == 1]
            XCTAssertTrue(documents[owner].focus(on: owner == 0 ? "text" : "field"))
            draw()
            XCTAssertEqual(documents.map(\.holdsKeyboard), expected)
            let window = try XCTUnwrap(Desktop.screen), fields = window.accessNodes().filter { $0.role == .field }
            window.described = Dictionary(uniqueKeysWithValues: fields.map { (Screen.Described(id: $0.id, part: $0.part), $0) })
            let other = try XCTUnwrap(fields.first { $0.screen !== documents[owner] })
            for action in [Access.Action.focus, .edit, .press] {
                window.perform(other.id, part: other.part, action: action.rawValue, value: 0, text: "a")
                XCTAssertEqual(documents.map(\.holdsKeyboard), expected)
            }
            let time = try place("time")
            var entered = false
            for x in stride(from: time.minX + 2, to: time.maxX, by: 6) {
                click(CGPoint(x: x, y: time.midY))
                entered = entered || documents[1].painter.timeEntry != nil
                XCTAssertEqual(documents[0].holdsKeyboard, owner == 0)
            }
            XCTAssertEqual(entered, owner == 1)
        }
    }

    func testEscapeEndsACompositionBeforeThePopover() throws {
        for accepts in [false, true] {
            _ = try openPopover(accepts ? "meta acceptsFocus = true" : "")
            let document = try XCTUnwrap(accepts ? top : page)
            XCTAssertTrue(document.focus(on: accepts ? "own" : "text"))
            draw()
            Desktop.screen?.edit(1, session: try XCTUnwrap(document.painter.field?.session), range: nil, text: "abc", selected: nil)
            draw()
            XCTAssertNotNil(document.painter.field?.edit.marked)
            try press("escape")
            XCTAssertNotNil(Desktop.card)
            XCTAssertNil(document.painter.field?.edit.marked)
            XCTAssertEqual(document.runtime.value(of: "text"), .string(""))
            try press("escape")
            XCTAssertNil(Desktop.card)
        }
    }

    func testTheKeysGoToTheOpenMenuOfAFieldInAPopover() throws {
        _ = try openPopover()
        let field = try place("own")
        click(CGPoint(x: field.midX, y: field.midY), button: 1)
        let document = try XCTUnwrap(top)
        XCTAssertNotNil(document.openMenu)
        XCTAssertEqual(Desktop.screen?.editing, true)
        try press("down")
        XCTAssertNotNil(document.openMenu?.selected)
        try press("escape")
        XCTAssertNil(document.openMenu)
        XCTAssertNotNil(Desktop.card)
    }

    func testOnlyTheUpperModalDimsThePage() throws {
        func dims() -> [Int] {
            Desktop.layers.dropFirst().map { $0.chrome?.runtime.value(of: "dimmed")?.asInt ?? 0 }
        }
        try write("next", "meta presentation = \"modal\"\nRect().frame(height: 80).onTap { emit(\"open\", \"popover\") }.id(\"more\")")
        try write("popover", "meta presentation = \"popover\"\nmeta autoclose = false\nRect()")
        _ = try openModal("Rect().frame(height: 60).onTap { emit(\"open\", \"next\") }.id(\"next\")")
        XCTAssertEqual(dims(), [1])
        try tap("next")
        draw(after: 1)
        XCTAssertEqual(dims(), [0, 1])
        try tap("more")
        XCTAssertEqual(dims(), [0, 1, 0])
        try press("escape")
        click(CGPoint(x: 5, y: 5))
        draw(after: 1)
        XCTAssertEqual(dims(), [1])
    }

    func testAPopoverIsAsHighAsTheLargerSideOfItsControl() throws {
        try write("page", "state y = 0\nVStack(spacing: 0) { Rect().frame(width: 60, height: 30).onTap { emit(\"open\", \"popover\") }.id(\"open\").margin(top: y)\nSpacer() }")
        size = CGSize(width: 480, height: 400)
        for (y, height, frame) in [(210, 100, CGRect(x: 140, y: 244, width: 200, height: 100)), (210, 300, CGRect(x: 140, y: 12, width: 200, height: 194)), (150, 300, CGRect(x: 140, y: 184, width: 200, height: 204))] {
            try write("popover", "meta presentation = \"popover\"\nmeta width = 200\nmeta height = \(height)\nZStack { Rect().id(\"own\").fillWidth().fillHeight() }")
            try start()
            page?.show(["y": .int(y)])
            draw()
            try tap("open")
            XCTAssertEqual(Desktop.card?.box, frame)
            XCTAssertEqual(try place("own"), frame)
        }
    }

    func testAHeaderWithNothingToShowTakesNoClicks() throws {
        let row = "Rect().frame(height: 30).fillWidth().onTap { taps = taps + 1 }", rows = "ScrollView { VStack(spacing: 0) { for i in range(0, 40) { \(row) } } }"
        for (meta, body, y, taps) in [("meta header = true\n", row, 57, 1), ("meta header = true\nmeta headerEdge = false\n", row, 57, 1), ("meta header = true\nmeta headerEdge = false\n", rows, 10, 1),
                                      ("meta header = true\n", rows, 10, 0), ("title \"Rows\"\nmeta headerEdge = false\n", rows, 10, 0), ("meta closeButton = true\n", rows, 10, 0)] as [(String, String, CGFloat, Int)] {
            let frame = try openModal(meta + "state taps = 0\n" + body)
            scroll(Float(frame.midX), Float(frame.midY), 0, -40, true)
            draw()
            click(CGPoint(x: frame.midX, y: frame.minY + y))
            XCTAssertEqual(top?.runtime.value(of: "taps"), .int(taps), meta + body)
        }
    }

    func testACoveredPopoverClosesAfterTheWindowChangedItsSize() throws {
        try write("modal", "meta presentation = \"modal\"\nRect().frame(height: 60)")
        _ = try openPopover("meta autoclose = false\non next() { emit(\"open\", \"modal\") }")
        XCTAssertEqual(top?.send("next"), true)
        draw()
        size.width -= 40
        draw()
        XCTAssertEqual(Desktop.layers.count, 3)
        try press("escape")
        XCTAssertTrue(isAtHome)
    }

    private func landing(_ document: Screen?, _ keys: String...) -> [Double?] {
        let fields = document?.runtime.value(of: "arrival")?.fields
        return keys.map { fields?[$0]?.asDouble }
    }

    func testADocumentLaunchesAFlightWithAnEvent() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        try write("page", """
        state arrival = nil
        state rows = []
        ZStack(alignment: .topLeading) {
            for m in slice(rows, 0, 20) key m.id {
                Rect().frame(width: m.w, height: 32).margin(leading: 200, top: 100).flightTarget("send", hold: 0.3).onFlight { arrival = mergeRecord(landing, ["k": m.id]) }
            }
            Rect().frame(width: 120, height: 40).cornerRadius(8).margin(leading: 20, top: 500).flightSource("send")
                .onTap { emit("launchFlight", "send", ["parks": true]); rows = rows + [["id": 7, "w": 140]] }.id("send")
            Rect().frame(width: 40, height: 40).margin(leading: 20, top: 560).onTap { emit("launchFlight", "send", ["timeout": 5]) }.id("wait")
            Rect().frame(width: 40, height: 40).margin(leading: 80, top: 560).onTap { emit("launchFlight", "missing") }.id("miss")
        }.fillWidth().fillHeight()
        """)
        try start()
        try tap("miss")
        XCTAssertNil(page?.flights)
        try tap("send")
        XCTAssertEqual(landing(page, "k", "x", "y", "w", "h", "r"), [7, -180, 400, 120, 40, 8])
        XCTAssertEqual(page?.isFlightLanding("send"), true)
        draw(after: 0.4)
        XCTAssertEqual(page?.isFlightLanding("send"), false)
        try tap("wait")
        draw(after: 2)
        XCTAssertEqual(page?.isFlightPending("send"), true)
        draw(after: 4)
        XCTAssertEqual(page?.isFlightPending("send"), false)
    }

    func testAViewFliesFromThePageIntoTheDocumentThatOpens() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        for presentation in ["meta presentation = \"modal\"\nmeta width = 300\nmeta height = 200\n", ""] {
            try write("page", """
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 60, height: 40).margin(leading: 20, top: 500).flightSource("photo").onTap { emit("launchFlight", "photo"); emit("open", "next") }.id("photo")
            }.fillWidth().fillHeight()
            """)
            try write("next", presentation + """
            state arrival = nil
            ZStack(alignment: .topLeading) { Rect().frame(width: 120, height: 80).flightTarget("photo", hold: 0.3).onFlight { arrival = landing }.id("large") }.fillWidth().fillHeight()
            """)
            try start()
            try tap("photo")
            XCTAssertEqual(Desktop.layers.count, 2)
            if presentation.isEmpty { draw(after: 0.03) }
            let place = try place("large")
            XCTAssertEqual(landing(top, "x", "y", "w", "h"), [presentation.isEmpty ? 20 : 20 - Double(place.minX), 500 - Double(place.minY - (Desktop.card?.rise ?? 0)), 60, 40], presentation)
            XCTAssertEqual(top?.isFlightLanding("photo"), true)
            draw(after: 0.5)
            XCTAssertEqual(top?.isFlightLanding("photo"), false)
            try press("escape")
            draw(after: 0.5)
            XCTAssertTrue(isAtHome)
        }
    }
}
