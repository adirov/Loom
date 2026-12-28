import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomNavigation
@testable import LoomRenderer
import XCTest

final class CardMotionTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        size = CGSize(width: 400, height: 400)
        LoomStandardLibrary.reduceMotionOverride = false
    }

    private func click(_ x: Float, _ y: Float) {
        for kind: UInt32 in 0...2 { mouse(kind, x, y, 0, 1, 0) }
    }

    private func start(_ kind: String, _ content: String = "Rect().fillWidth().fillHeight().onTap { taps = taps + 1 }") throws {
        try write("page", """
        state taps = 0
        state keys = 0
        on key(name) { keys = keys + 1 }
        on next() { emit("open", "next") }
        VStack(spacing: 0, alignment: .leading) {
            Rect().fill("#ff0000").frame(width: 60, height: 30).onTap { emit("open", "card") }
            Rect().fillWidth().fillHeight().onTap { taps = taps + 1 }
        }
        """)
        try write("card", """
        meta presentation = "\(kind)"
        meta width = 280
        meta height = 120
        state taps = 0
        state keys = 0
        on key(name) { keys = keys + 1 }
        \(content)
        """)
        try start()
    }

    private func open(_ kind: String, _ content: String = "Rect().fillWidth().fillHeight().onTap { taps = taps + 1 }") throws -> OpenedDocument {
        try start(kind, content)
        click(30, 15)
        draw()
        draw()
        return try XCTUnwrap(Desktop.card)
    }

    private func count(_ name: String, _ screen: Screen?) -> Value? { screen?.runtime.value(of: name) }

    private func opacity(_ card: OpenedDocument) -> Double { (card as? DocumentPopover)?.body.shownOpacity ?? card.look("dimmed")?.asDouble ?? -1 }

    func testAModalRisesToItsPlace() throws {
        let card = try open("modal"), rest = card.box
        var last = card.rise
        for _ in 0..<3 {
            draw(after: 0.05)
            XCTAssertLessThan(card.rise, last)
            last = card.rise
        }
        draw(after: 0.1)
        XCTAssertEqual(card.rise, 0)
        XCTAssertEqual(card.box, rest)
    }

    func testAPopoverOnlyAppears() throws {
        let card = try open("popover")
        XCTAssertEqual(opacity(card), 0)
        for (after, shown) in [(0.05, 0.01..<0.99), (0.05, 0.5..<0.999), (0.15, 1..<1.01)] {
            draw(after: after)
            XCTAssertTrue(shown.contains(opacity(card)), "\(opacity(card))")
            XCTAssertEqual(card.rise, 0)
        }
    }

    func testBothFadeWhereTheyAre() throws {
        for kind in ["modal", "popover"] {
            let card = try open(kind)
            draw(after: 1)
            Desktop.close()
            for after in [0, 0.05, 0.05, 0.05] {
                draw(after: after)
                XCTAssertEqual(Desktop.leaving, 1, kind)
                XCTAssertEqual(card.rise, 0, kind)
            }
            draw(after: 0.11)
            XCTAssertEqual(Desktop.leaving, 0, kind)
        }
    }

    func testReducedMotionMovesNothing() throws {
        LoomStandardLibrary.reduceMotionOverride = true
        for kind in ["modal", "popover"] {
            let card = try open(kind)
            for after in [0, 0.05, 0.3] {
                draw(after: after)
                XCTAssertEqual(card.rise, 0, kind)
            }
            Desktop.close()
            rest()
            XCTAssertEqual(Desktop.leaving, 0, kind)
        }
    }

    func testFramesAreAskedForOnlyDuringTheMotion() throws {
        for kind in ["modal", "popover"] {
            _ = try open(kind)
            XCTAssertTrue(LoomHostMotion.isRunning, kind)
            rest()
            XCTAssertFalse(LoomHostMotion.isRunning, kind)
            let previous = LoomHostMotion.onNeedsWindowFrame
            LoomHostMotion.onNeedsWindowFrame = { _ in XCTFail("The resting \(kind) asked for another frame") }
            draw()
            LoomHostMotion.onNeedsWindowFrame = previous
            Desktop.close()
            draw(after: 0.05)
            XCTAssertTrue(LoomHostMotion.isRunning, kind)
            rest()
            XCTAssertFalse(LoomHostMotion.isRunning, kind)
        }
    }

    func testAnOpeningCardTakesTheKeysAtOnce() throws {
        for kind in ["modal", "popover"] {
            let card = try open(kind)
            for after in [0, 0.02, 0.5] {
                draw(after: after)
                try press("down")
            }
            XCTAssertEqual([count("keys", card.screen), count("keys", page)], kind == "modal" ? [.int(3), .int(0)] : [.int(0), .int(3)])
        }
    }

    func testAClosingCardTakesNeitherClicksNorKeys() throws {
        for kind in ["modal", "popover"] {
            let card = try open(kind)
            draw(after: 1)
            Desktop.close()
            for after in [0, 0.05, 0.1] {
                draw(after: after)
                click(Float(card.box.midX), Float(card.box.midY))
                try press("down")
            }
            XCTAssertEqual([count("taps", card.screen), count("keys", card.screen)], [.int(0), .int(0)], kind)
            XCTAssertEqual([count("taps", page), count("keys", page)], [.int(3), .int(3)], kind)
        }
    }

    func testACardClosedWhileItOpensGoesOnFromWhatIsShown() throws {
        let card = try open("popover")
        draw(after: 0.05)
        let shown = opacity(card)
        Desktop.close()
        draw()
        XCTAssertEqual(opacity(card), shown, accuracy: 0.004)
        draw(after: 0.05)
        XCTAssertLessThan(opacity(card), shown)
    }

    func testADocumentOpenedAgainLiesAboveItsFadingCard() throws {
        for kind in ["popover", "modal"] {
            let old = try open(kind)
            draw(after: 1)
            Desktop.close()
            draw(after: 0.05)
            click(30, 15)
            draw(after: 0.05)
            let new = try XCTUnwrap(Desktop.card)
            XCTAssertFalse(new === old)
            XCTAssertEqual(Desktop.leaving, kind == "modal" ? 0 : 1)
            rest()
            click(Float(new.box.midX), Float(new.box.midY))
            draw(after: 1)
            XCTAssertEqual([old, new].map { count("taps", $0.screen) }, [.int(0), .int(1)], kind)
            XCTAssertEqual(Desktop.leaving, 0)
            XCTAssertTrue(Desktop.card === new)
        }
    }

    func testAPopoverReplacedByAnotherLeavesAtOnce() throws {
        for (kind, departures) in [("popover", 0), ("modal", 1)] {
            try write("next", "meta presentation = \"\(kind)\"\nRect().frame(width: 60, height: 60)")
            let old = try open("popover")
            draw(after: 1)
            XCTAssertEqual(page?.send("next"), true)
            draw()
            XCTAssertEqual(Desktop.card?.screen.meta("presentation")?.asString, kind)
            XCTAssertFalse(Desktop.card === old)
            XCTAssertEqual(Desktop.leaving, departures, kind)
        }
    }

    func testAModalClosesWithTheOneClosingAboveIt() throws {
        _ = try open("modal", "Rect().fillWidth().fillHeight().onTap { emit(\"open\", \"card\") }")
        rest()
        click(200, 200)
        rest()
        XCTAssertEqual(Desktop.layers.count, 3)
        Desktop.close()
        draw(after: 0.05)
        Desktop.close()
        draw()
        XCTAssertEqual([Desktop.layers.count, Desktop.leaving], [1, 2])
        rest()
        XCTAssertEqual(Desktop.leaving, 0)
    }

    func testAModalIsWholeWhileItFades() throws {
        func shot(_ title: String, corner: Int, wait: String) throws -> Data {
            try write("page", "Rect().fill(\"#ff0000\").frame(width: 60, height: 30).onTap { emit(\"open\", \"card\") }")
            try write("card", "title \"\(title)\"\nmeta presentation = \"modal\"\nmeta width = 280\nmeta height = 160\nZStack(alignment: .bottomLeading) { Rect().fill(\"#00a000\").fillWidth().fillHeight(); Rect().fill(\"#0000ff\").frame(width: \(corner), height: \(corner)) }")
            return try picture(["--click", "30,15"] + Array(repeating: ["--wait", "0.02"], count: 4).flatMap { $0 } + ["--wait", wait], cards: 0)
        }
        for wait in ["0.02", "1"] {
            let whole = try shot("Title", corner: 0, wait: wait)
            XCTAssertNotEqual(try shot("Other", corner: 0, wait: wait), whole, wait)
            XCTAssertEqual(try shot("Title", corner: 4, wait: wait), whole, wait)
            XCTAssertNotEqual(try shot("Title", corner: 40, wait: wait), whole, wait)
        }
    }

    func testAClosingCardKeepsItsProtection() throws {
        _ = try open("popover", "Rect().fillWidth().fillHeight().preventsCapture()")
        draw(after: 1)
        XCTAssertEqual(Desktop.screen?.showsGuarded, true)
        Desktop.close()
        draw()
        XCTAssertEqual(Desktop.screen?.showsGuarded, true)
        draw(after: 0.3)
        XCTAssertEqual(Desktop.screen?.showsGuarded, false)
    }

    private func picture(_ steps: [String], cards: Int, hidden: Bool = false, prepare: @escaping (Screen) -> Void = { _ in }) throws -> Data {
        let file = folder.appendingPathComponent("picture.png"), ahead = Desktop.ahead
        var shown = 0
        Desktop.draw = { _ in
            PressFades.areInstant = false
            for layer in Desktop.layers { prepare(layer.screen) }
            let time = LoomHostMotion.now()
            Desktop.documents?.arrange(in: self.size, scale: 1, time: time)
            Desktop.stage?.arrange(in: self.size, scale: 1, time: time)
            let leaving = Desktop.leaving
            shown = hidden ? 0 : leaving
            if hidden, leaving > 0 { Desktop.documents?.window.root.subviews.last?.isHidden = true }
            Desktop.screen?.frame(self.size, scale: 1, time: time)
        }
        defer { (Desktop.draw, Desktop.ahead) = (nil, ahead) }
        let options = try Options([path("page"), "--size", "400x400"] + steps + ["--shot", file.path])
        Desktop.endDocuments()
        let screen = try Desktop.start(with: Screen(options)), start = LoomHostMotion.latest - Desktop.ahead
        LoomHostMotion.now = { start + Desktop.ahead }
        XCTAssertTrue(try Desktop.run(screen, options))
        XCTAssertEqual(shown, cards, steps.joined(separator: " "))
        return try Data(contentsOf: file)
    }

    func testAClosingCardPaintsOnlyItself() throws {
        func closing(_ content: String, after seconds: String, cards: Int) throws -> Data {
            try start("popover", "meta background = \"clear\"\n" + content)
            return try picture(["--click", "30,15", "--wait", "1", "--click", "390,390", "--wait", seconds], cards: cards)
        }
        let empty = try closing("Spacer()", after: "1", cards: 0), card = "Rect().fill(\"#00ff00\").fillWidth().fillHeight()"
        XCTAssertEqual(try closing("Spacer()", after: "0.05", cards: 1), empty)
        XCTAssertNotEqual(try closing(card, after: "0.05", cards: 1), empty)
        XCTAssertEqual(try closing(card, after: "1", cards: 0), empty)
    }

    func testAnEditMenuLiesAboveAClosingPopover() throws {
        LoomStandardLibrary.reduceMotionOverride = true
        let form = """
        state text = ""
        ZStack(alignment: .topLeading) {
            TextField("Text", text: $text).fillWidth().fillHeight()
            Rect().frame(width: 20, height: 20).onTap { emit("open", "small") }.id("open").offset(x: 100, y: 20)
        }.fillWidth().fillHeight()
        """
        try write("small", "meta presentation = \"popover\"\nmeta width = 40\nmeta height = 40\nmeta background = \"#00ff00\"\nSpacer()")
        for (height, menu) in [(nil, "70,10"), (120, "90,150"), (360, "90,75")] as [(Int?, String)] {
            try write("form", "meta presentation = \"modal\"\nmeta width = 360\nmeta height = \(height ?? 0)\nmeta header = false\n" + form)
            try write("page", height == nil ? form : "Rect().fillWidth().fillHeight().onTap { emit(\"open\", \"form\") }.id(\"page\")")
            let steps = (height == nil ? [] : ["--tap", "page", "--wait", "1"]) + ["--tap", "open", "--wait", "1", "--menu", menu, "--wait", "0.05"]
            XCTAssertEqual(try picture(steps, cards: 0), try picture(steps, cards: 0, hidden: true), menu)
        }
    }

    func testFloatingPinsStayAtTheirRowsBehindACardAndInIt() throws {
        let list = "ScrollView { List(spacing: 0) { for row in range(40) key row { Rect().fill(row % 2 == 0 ? \"#dddddd\" : \"#ffffff\").frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()"
        let hosts = "Media(\"list\").fillWidth().fillHeight(); Media(\"pins\").fillWidth().fillHeight()", pin = "Rect().fill(\"#c00000\").frame(height: 20).fillWidth()"
        func pins(_ places: String...) -> String { "ZStack(alignment: .topLeading) { \(places.map { pin + $0 }.joined(separator: "; ")) }.fillWidth().fillHeight()" }
        let floating = pins(".rowPin(from: 0, to: 9, line: 8)", ".rowPin(from: 10, to: 19, line: 8)"), still = pins(".offset(y: 8)", ".offset(y: 70)")
        func shot(_ steps: [String], cards: Int, _ pins: String) throws -> Data {
            var lists: [Screen] = []
            func open(_ source: String) throws -> Screen { try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:]) }
            return try picture(steps, cards: cards) { document in
                if document.embedded == nil, let rows = try? open(list), let over = try? open(pins) {
                    lists.append(rows)
                    document.embedded = { $0 == "list" ? rows : over }
                    over.pinRows(to: rows)
                }
                for rows in lists { rows.runtime.lazyForEaches.first?.verticalListPlace?.scroll.scrollOffset.y = 430 }
            }
        }
        try write("page", "ZStack(alignment: .topLeading) { \(hosts); Rect().fill(\"#0000ff\").frame(width: 60, height: 30).onTap { emit(\"open\", \"card\") }.margin(top: 300) }.fillWidth().fillHeight()")
        for kind in ["modal", "popover"] {
            try write("card", "meta presentation = \"\(kind)\"\nmeta width = 280\nmeta height = 120\nZStack(alignment: .topLeading) { \(hosts) }.fillWidth().fillHeight()")
            for (cards, waits) in [(0, ["0.05"]), (0, ["0.1"]), (0, ["1"]), (1, ["1", "0.05"]), (1, ["1", "0.1"])] {
                let steps = ["--wait", "0.1", "--click", "30,315", "--wait", waits[0]] + waits.dropFirst().flatMap { ["--click", "390,390", "--wait", $0] }
                XCTAssertEqual(try shot(steps, cards: cards, floating), try shot(steps, cards: cards, still), "\(kind) \(waits)")
            }
        }
    }

    func testTheDimmingOfAClosingModalFollowsTheWindow() throws {
        let card = try open("modal")
        draw(after: 1)
        let chrome = try XCTUnwrap(card.chrome)
        Desktop.close()
        draw()
        size = CGSize(width: 500, height: 600)
        draw(after: 0.05)
        XCTAssertEqual(Desktop.leaving, 1)
        XCTAssertEqual(chrome.frame.size, size)
    }

    func testAPictureAndACardOfItsOwnDoNotMove() throws {
        PressFades.areInstant = true
        for kind in ["modal", "popover"] {
            let card = try open(kind)
            XCTAssertEqual(card.rise, 0)
            XCTAssertFalse(LoomHostMotion.isRunning)
            Desktop.close()
            draw()
            XCTAssertEqual(Desktop.leaving, 0)
        }
        PressFades.areInstant = false
        for options in [[], ["--fixture"]] {
            try start("card", options)
            XCTAssertEqual(Desktop.card?.rise, options.isEmpty ? 0 : nil)
            XCTAssertFalse(LoomHostMotion.isRunning)
        }
    }
}
