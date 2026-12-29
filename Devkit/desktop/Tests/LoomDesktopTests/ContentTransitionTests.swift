@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest
import CLoomHost

func paintedImages(_ names: [String], _ draw: () throws -> Void) rethrows -> [Drawn] {
    for (index, name) in names.enumerated() { loom_host_watch_image(UInt32(index + 1), name) }
    defer { loom_host_watch_image(0, "") }
    try draw()
    return (0..<UInt32.max).lazy.map(loom_host_painted_image).prefix { $0.tag != 0 }.map {
        Drawn(name: names[Int($0.tag) - 1], alpha: $0.alpha, rect: CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height))
    }
}

final class ContentTransitionTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }

    private final class Stage: PaintStage {
        init(_ source: String, reduced: Bool = false, line: UInt = #line) throws {
            try super.init(source, CGSize(width: 200, height: 100), paper: .clear, trust: .app, visibleRowsOnly: true)
            painter.type.edges = { _, bytes in bytes.map { Double($0) * 10 } }
            painter.changingNodes = session.runtime.document.contentTransitionNodes
            painter.reducesMotion = reduced
            XCTAssertNil(paint(at: 0), line: line)
        }

        func paint(at time: Double) -> Double? {
            painter.type.sweep()
            return frame(time)
        }

        func shown() throws -> ShownContent {
            var found: ShownContent?
            session.runtime.root.forEachDescendant { found = found ?? ($0.renderObject as? Look)?.changes }
            return try XCTUnwrap(found)
        }
    }

    func testACounterRollsOnlyItsChangedDigitAndThenRests() throws {
        let stage = try Stage("state n = 128\nVStack { Text(\"\\(n)\").counter() }")
        XCTAssertNil(stage.paint(at: 1))
        XCTAssertEqual(stage.painter.contentSteps, 0)
        stage.set("n", 129)
        XCTAssertEqual(try XCTUnwrap(stage.paint(at: 2)), 1.0 / 60, accuracy: 1e-9)
        XCTAssertNotNil(stage.paint(at: 2.2))
        let glyphs = try XCTUnwrap(stage.shown().roll).glyphs(at: 2.2)
        XCTAssertEqual(glyphs.filter { $0.pose != .rest }.map(\.text), ["8", "9"])
        XCTAssertGreaterThan(glyphs[glyphs.count - 1].pose.offset, 0)
        XCTAssertNil(stage.paint(at: 2.5))
        XCTAssertNil(try stage.shown().roll)
        let steps = stage.painter.contentSteps
        for frame in 0..<100 { XCTAssertNil(stage.paint(at: 3 + Double(frame) / 60)) }
        XCTAssertEqual(stage.painter.contentSteps, steps)
    }

    func testACounterStaysOnOneWholeLine() throws {
        func size(_ modifiers: String, width: Int = 40) throws -> CGSize {
            let stage = try Stage("ZStack { VStack { Text(\"1234 5678 9012 3456\")\(modifiers) }.frame(width: \(width)) }")
            var text: Element?
            stage.session.runtime.root.forEachDescendant { if $0.kind == .text { text = $0 } }
            let placed = stage.painter.type.placed(try XCTUnwrap(text))
            XCTAssertEqual(placed.string, "1234 5678 9012 3456")
            return placed.block.size
        }
        let line = try size(".counter()", width: 200)
        for modifiers in [".counter()", ".counter().lineLimit(1)", ".counter().lineLimit(3)"] {
            XCTAssertEqual(try size(modifiers), line, modifiers)
        }
        XCTAssertGreaterThan(try size("").height, line.height)
    }

    func testAnEmptyCounterIsEmpty() throws {
        let stage = try Stage("VStack { Text(\"\").counter() }")
        var text: Element?
        stage.session.runtime.root.forEachDescendant { if $0.kind == .text { text = $0 } }
        XCTAssertEqual(stage.painter.type.placed(try XCTUnwrap(text)).string, "")
        let screen = try open("VStack { Text(\"\").counter() }")
        XCTAssertEqual(screen.accessNodes().count, 0)
    }

    func testAChangeDuringASwapStartsAgainFromTheLastText() throws {
        let stage = try Stage("state text = \"one\"\nVStack { Text(text).contentTransition(\"fade\") }")
        stage.set("text", "two")
        XCTAssertNotNil(stage.paint(at: 1))
        XCTAssertNotNil(stage.paint(at: 1.1))
        XCTAssertEqual(try stage.shown().swap?.old.placed.string, "one")
        stage.set("text", "three")
        XCTAssertNotNil(stage.paint(at: 1.1))
        XCTAssertEqual(try stage.shown().swap?.old.placed.string, "two")
        XCTAssertEqual(try stage.shown().swap?.progress(at: 1.1), 0)
        XCTAssertNotNil(stage.paint(at: 1.3))
        XCTAssertNil(stage.paint(at: 1.4))
        XCTAssertNil(try stage.shown().swap)
    }

    func testAConditionalTransitionKnowsTheTextShownBeforeIt() throws {
        let stage = try Stage("state text = \"one\"\nstate moves = false\nVStack { Text(text).contentTransition(moves ? \"push\" : \"\") }")
        stage.set("text", "two")
        XCTAssertNil(stage.paint(at: 1))
        stage.set("text", "three")
        stage.set("moves", true)
        XCTAssertNotNil(stage.paint(at: 2))
        XCTAssertEqual(try stage.shown().swap?.old.placed.string, "two")
    }

    func testAStreamKeepsTheSharedWordsAndRevealsTheRest() throws {
        let stage = try Stage("state text = \"Reading a very long file\"\nVStack(align: .start) { Text(text).contentTransition(\"stream\") }.fillWidth()")
        stage.set("text", "Reading the web")
        XCTAssertNotNil(stage.paint(at: 1))
        let stream = try XCTUnwrap(stage.shown().stream), left = try XCTUnwrap(stream.old).placed.origin.x
        XCTAssertNil(try stage.shown().swap)
        XCTAssertEqual(stream.old?.placed.string, "Reading a very long file")
        XCTAssertEqual(try XCTUnwrap(stream.old).suffix.minX, left + 80)
        XCTAssertEqual(stream.visiblePrefix(at: 1.1), left + 80)
        let canvas = Canvas(), before = stream.strips(at: 1.1, on: canvas)
        XCTAssertEqual(before.count, 1)
        XCTAssertEqual(before.first?.area.right, Double(left) + 80)
        let during = stream.strips(at: 1.3, on: canvas)
        XCTAssertEqual(during.first?.alpha, 1)
        XCTAssertGreaterThan(try XCTUnwrap(during.first).area.right, Double(left) + 80)
        XCTAssertTrue(zip(during, during.dropFirst()).allSatisfy { $0.alpha > $1.alpha && $0.area.right == $1.area.left })
        XCTAssertNil(stage.paint(at: 2))
        XCTAssertNil(try stage.shown().stream)
    }

    func testATextWithABackgroundStreamsToo() throws {
        let stage = try Stage("state text = \"Reading a very long file\"\nVStack { Text(spans: [[\"text\": text, \"background\": \"#2060c0\"]]).contentTransition(\"stream\").animation(0.8) }.fillWidth()")
        stage.set("text", "Reading the web")
        XCTAssertNotNil(stage.paint(at: 1))
        let stream = try XCTUnwrap(stage.shown().stream), left = try XCTUnwrap(stream.old).placed.origin.x
        XCTAssertGreaterThan(stream.visiblePrefix(at: 1.1), left)
        XCTAssertEqual(stream.old?.origin, try stage.shown().frame.origin)
        XCTAssertGreaterThan(try XCTUnwrap(stream.old).suffix.maxX, try stage.shown().frame.width)
        XCTAssertGreaterThan(stream.visiblePrefix(at: 1.3), stream.visiblePrefix(at: 1.1))
        XCTAssertNil(stage.paint(at: 2))
        XCTAssertNil(try stage.shown().stream)
    }

    func testAnInterruptedStreamGoesOnFromWhatIsShown() throws {
        let stage = try Stage("state text = \"one\"\nVStack(align: .start) { Text(text).contentTransition(\"stream\") }.fillWidth()")
        stage.set("text", "two words that are long")
        XCTAssertNotNil(stage.paint(at: 1))
        XCTAssertNotNil(stage.paint(at: 1.25))
        let shown = try XCTUnwrap(stage.shown().stream).visiblePrefix(at: 1.25)
        stage.set("text", "two words that are longer")
        XCTAssertNotNil(stage.paint(at: 1.25))
        let stream = try XCTUnwrap(stage.shown().stream)
        XCTAssertNil(stream.old)
        XCTAssertEqual(stream.plan.wait, 0)
        XCTAssertEqual(stream.visiblePrefix(at: 1.25), shown)
    }

    func testAStreamedNumberFadesAndRightToLeftTextStartsOver() throws {
        let number = try Stage("state n = 5\nVStack { Text(\"\\(n) files\").contentTransition(\"stream\") }")
        number.set("n", 6)
        XCTAssertNotNil(number.paint(at: 1))
        XCTAssertNil(try number.shown().stream)
        XCTAssertNotNil(try number.shown().swap)
        XCTAssertNil(number.paint(at: 1.15))
        let mixed = try Stage("state text = \"a \u{5d0} b\"\nVStack { Text(text).contentTransition(\"stream\") }")
        mixed.set("text", "a \u{5d0} c")
        XCTAssertNotNil(mixed.paint(at: 1))
        XCTAssertEqual(try mixed.shown().stream?.visiblePrefix(at: 1), -2)
        mixed.painter.reducesMotion = true
        mixed.set("text", "a \u{5d0} d")
        XCTAssertNil(mixed.paint(at: 1.1))
    }

    func testReducedMotionStopsNumbersAndLeavesTheRestToTheDocument() throws {
        let stage = try Stage("state n = 1\nVStack { Text(\"\\(n)\").counter() Text(\"\\(n)\").contentTransition(\"pushNumeric\") }", reduced: true)
        stage.set("n", 2)
        XCTAssertNil(stage.paint(at: 1))
        let push = try Stage("state n = 1\nVStack { Text(\"\\(n)\").contentTransition(\"push\") }", reduced: true)
        push.set("n", 2)
        XCTAssertNotNil(push.paint(at: 1))
        XCTAssertEqual(try push.shown().swap?.transition.move, .push(from: .bottom))
    }

    func testAChangedTextTakesItsWholeViewAlong() throws {
        for modifiers in [
            "", ##".background("#d0e0ff").cornerRadius(6).border(on ? "#2e7d32" : "#ff3b30", 2)"##, ##".shadow(color: "#ff0000", radius: 3, x: 0, y: 2, opacity: 1)"##, ".rotation(30)", ".scale(1.5)", ".opacity(0.5)",
            ##".foreground(on ? "#ff3b30" : "#34c759")"##, ".offset(x: on ? 20 : -20)",
        ] {
            for (name, progress) in [("push", 0.25), ("pushUp", 0.75)] {
                let transition = try XCTUnwrap(LoomContentTransition.text(name, from: "One", to: "Two", reducesMotion: false))
                try SwapPicture.assertMoves("Text(on ? \"Two\" : \"One\").fontSize(16).frame(width: 40, height: 24)\(modifiers).contentTransition(\"\(name)\")", transition, by: CGSize(width: 40, height: 24), at: progress)
            }
        }
    }

    func testAChangedTextLeavesFromItsOldPlaceInARowThatGrows() throws {
        for name in ["push", "pushUp"] {
            let transition = try XCTUnwrap(LoomContentTransition.text(name, from: "One", to: "Two", reducesMotion: false))
            let row = "HStack(spacing: 0) { Text(on ? \"Two\" : \"One\").fontSize(16).frame(width: 40, height: 24).contentTransition(\"\(name)\") Rect().fill(\"#ffffff00\").frame(width: on ? 50 : 10, height: 10) }"
            try SwapPicture.assertMoves(row, transition, by: CGSize(width: 40, height: 24), at: 0.75)
        }
    }

    func testAChangedTextLeavesAsItLookedLast() throws {
        let source = """
        state text = "one"
        state lead = 0
        state tone = 1.0
        state ink = "#ff0000"
        VStack(align: .start) { HStack(spacing: 0) { Rect().frame(width: lead, height: 10) HStack { Text(text).foreground(ink).opacity(tone).contentTransition("push") } } }.fillWidth()
        """
        for (name, value, lead, tone, ink) in [("lead", 30, 30, 1, 0xff0000), ("tone", 0.5, 0, 0.5, 0xff0000), ("ink", "#00ff00", 0, 1, 0x00ff00)] as [(String, Value, CGFloat, Double, UInt32)] {
            let stage = try Stage(source)
            stage.set(name, value)
            XCTAssertNil(stage.paint(at: 1))
            for (name, value) in ["text": "two", "lead": 60, "tone": 0.25, "ink": "#0000ff"] as [String: Value] { stage.set(name, value) }
            XCTAssertNotNil(stage.paint(at: 2))
            let old = try XCTUnwrap(stage.shown().swap).old, look = old.look.moving(below: .zero)
            XCTAssertEqual(look.frame.minX, lead, name)
            XCTAssertEqual(look.opacity, tone, name)
            XCTAssertEqual(old.placed.content.tint, Ink(rgb: ink), name)
        }
    }

    func testAnEmptiedTextFadesInItsPlace() throws {
        let transition = try XCTUnwrap(LoomContentTransition.text("push", from: "One", to: "", reducesMotion: false))
        try SwapPicture.assertMoves(#"Text(on ? "" : "One").fontSize(16).frame(width: 40, height: 24).contentTransition("push")"#, transition, by: CGSize(width: 40, height: 0), at: 0.75)
    }

    func testAFadeMixesBothPictures() throws {
        let fade = try XCTUnwrap(LoomContentTransition.text("fade", from: "a", to: "b", reducesMotion: false))
        for (old, new, modifiers) in [("Total 124", "Total 125", ""), ("One", "Eleven", ##".padding(6).background(on ? "#ffd0d0" : "#d0e0ff")"##), ("One", "", "")] {
            try SwapPicture.assertMixes("Text(on ? \"\(new)\" : \"\(old)\").fontSize(16)\(modifiers).contentTransition(\"fade\")", fade)
        }
        let crossfade = try XCTUnwrap(LoomContentTransition.image(0.4, from: .plain, to: .plain, hosted: false))
        try SwapPicture.assertMixes(##"Image(on ? "new" : "old").frame(width: 40, height: 40).background("#d0e0ff").crossfade(0.4, hosted: true)"##, crossfade)
    }

    func testATextThatIsDrawnTwiceKeepsItsSwap() throws {
        let stage = try Stage("state text = \"one\"\nVStack { VStack { Text(text).contentTransition(\"push\") }.replicate(2, x: 40) }")
        stage.set("text", "two")
        XCTAssertNotNil(stage.paint(at: 1))
        XCTAssertNotNil(stage.paint(at: 1.1))
        XCTAssertEqual(try stage.shown().swap?.old.placed.string, "one")
    }

    func testATextOutsideTheWindowSwapsWithoutFrames() throws {
        let stage = try Stage("state text = \"one\"\nVStack { Text(text).contentTransition(\"push\").offset(x: 400) }")
        stage.set("text", "two")
        XCTAssertNil(stage.paint(at: 1))
        XCTAssertNotNil(try stage.shown().swap)
        XCTAssertNil(stage.paint(at: 2))
        XCTAssertNil(try stage.shown().swap)
    }

    func testACounterKeepsItsPlaceWhenItsViewMovesAgain() throws {
        let stage = try Stage("""
        state n = 128
        VStack { Text("\\(n)").counter().frame(width: n == 129 ? 40 : 20).animation(duration: 1, curve: "linear") }.fillWidth()
        """)
        stage.set("n", 129)
        XCTAssertNotNil(stage.paint(at: 1))
        XCTAssertNotNil(stage.paint(at: 1.1))
        stage.set("n", 127)
        XCTAssertNotNil(stage.paint(at: 1.1))
        XCTAssertEqual(try XCTUnwrap(stage.shown().roll).glyphs(at: 1.1).first { $0.text == "1" }?.x, 0)
    }

    func testACounterThatMovedRollsInItsNewPlace() throws {
        let stage = try Stage("state n = 128\nstate lead = 0\nHStack(spacing: 0) { Rect().frame(width: lead, height: 10) Text(\"\\(n)\").counter() }")
        stage.set("lead", 30)
        XCTAssertNil(stage.paint(at: 1))
        stage.set("n", 129)
        XCTAssertNotNil(stage.paint(at: 2))
        XCTAssertEqual(try XCTUnwrap(stage.shown().roll).glyphs(at: 2).first { $0.text == "1" }?.x, 0)
    }

    func testTextThatWasNotOnTheScreenDoesNotAnimate() throws {
        let stage = try Stage("state n = 1\nstate shown = true\nVStack { Text(\"\\(n)\").counter().opacity(shown ? 1 : 0) }")
        stage.set("shown", false)
        XCTAssertNil(stage.paint(at: 1))
        stage.set("n", 2)
        stage.set("shown", true)
        XCTAssertNil(stage.paint(at: 2))
    }

    func testARecycledRowDoesNotAnimateFromItsOldText() throws {
        let stage = try Stage("""
        state rows = range(0, 400)
        VStack { ScrollView { List { for row in rows { Text("row \\(row)").contentTransition("fade").frame(height: 20) } } }.frame(width: 200, height: 100) }
        """)
        var list: Element?
        stage.session.runtime.root.forEachDescendant { if $0.kind.isScroll { list = $0 } }
        let scroll = try XCTUnwrap(list)
        var rows: [ObjectIdentifier: Set<String>] = [:]
        for frame in 1...20 {
            scroll.scrollOffset.y = CGFloat(frame) * 90
            XCTAssertNil(stage.paint(at: Double(frame) / 60), "\(frame)")
            scroll.forEachDescendant { if $0.kind == .text { rows[ObjectIdentifier($0), default: []].insert($0.style.rawText) } }
        }
        XCTAssertTrue(rows.values.contains { $0.count > 1 })
    }

    func testAPlainScreenFollowsNothing() throws {
        let stage = try Stage("state n = 1\nVStack { Text(\"\\(n)\") Image(\"icon.a\") }")
        stage.set("n", 2)
        XCTAssertNil(stage.paint(at: 1))
        XCTAssertEqual(stage.painter.contentSteps, 0)
        stage.session.runtime.root.forEachDescendant { XCTAssertNil(($0.renderObject as? Look)?.changes) }
    }

    private func layers(_ screen: Screen, at time: Double) -> [Drawn] {
        paintedImages(["a", "b", "wide", "tall"]) { screen.frame(screen.initialSize, scale: 1, time: time) }
            .map { Drawn(name: $0.name, alpha: ($0.alpha * 100).rounded() / 100, rect: CGRect(origin: .zero, size: $0.rect.size)) }
    }

    private func image(repeated: Bool = false) throws -> Screen {
        let image = #"Image(on ? "b" : "a").crossfade(0.3, hosted: true).frame(width: 20, height: 20)"#
        let view = repeated ? "VStack { \(image) }.replicate(2, x: 30)" : image
        let screen = try make("state on = false\nVStack { \(view) }")
        screen.images.wear(icons: nil, pictures: { ($0 == "a" ? [255, 0, 0, 255] : [0, 0, 255, 255], 1, 1) })
        return screen
    }

    func testAnImageFadesToItsNewName() throws {
        let screen = try image()
        func painted(at time: Double) -> [String] { layers(screen, at: time).map { "\($0.name) \($0.alpha)" } }
        XCTAssertEqual(painted(at: 0), ["a 1.0"])
        screen.show(["on": true])
        XCTAssertEqual(painted(at: 1), ["a 1.0"])
        XCTAssertEqual(painted(at: 1.075), ["a 1.0", "b 1.0"])
        screen.show(["on": false])
        XCTAssertEqual(painted(at: 1.075), ["b 1.0"])
        XCTAssertEqual(painted(at: 1.195), ["b 1.0", "a 1.0"])
        XCTAssertEqual(painted(at: 1.5), ["a 1.0"])
    }

    func testAnImageThatIsDrawnTwiceKeepsItsFade() throws {
        let screen = try image(repeated: true)
        _ = layers(screen, at: 0)
        screen.show(["on": true])
        _ = layers(screen, at: 1)
        XCTAssertEqual(layers(screen, at: 1.1).map(\.name), ["a", "b", "a", "b"])
    }

    func testCrossfadingSymbolsKeepTheirOwnSize() throws {
        let folder = try temporaryFolder()
        for (name, width, height) in [("wide", 24, 12), ("tall", 12, 24)] {
            let svg = "<svg width=\"\(width)\" height=\"\(height)\" viewBox=\"0 0 \(width) \(height)\"><path d=\"M0 0H\(width)V\(height)H0Z\" fill=\"#00aa44\"/></svg>"
            try Data(svg.utf8).write(to: folder.appendingPathComponent("\(name).svg"))
        }
        let page = folder.appendingPathComponent("page.loom")
        let source = """
        state tall = false
        ZStack { Image(tall ? "tall" : "wide").symbol(size: 12).frame(width: 40, height: 40).crossfade(0.3) }
        """
        try Data(source.utf8).write(to: page)
        let screen = try Screen(Options([page.path, "--icons", folder.path, "--size", "60,60"]))
        let wide = Drawn(name: "wide", alpha: 1, rect: CGRect(x: 0, y: 0, width: 12, height: 6))
        let tall = Drawn(name: "tall", alpha: 1, rect: CGRect(x: 0, y: 0, width: 6, height: 12))
        XCTAssertEqual(layers(screen, at: 0), [wide])
        screen.show(["tall": true])
        XCTAssertEqual(layers(screen, at: 1), [wide])
        XCTAssertEqual(layers(screen, at: 1.15), [wide, tall])
        XCTAssertEqual(layers(screen, at: 1.4), [tall])
    }

    func testLayoutAndAccessibilityUseTheNewTextAtOnce() throws {
        let screen = try open("state text = \"one\"\nVStack { Text(text).contentTransition(\"push\").frame(width: 200, height: 100) }")
        screen.show(["text": "two"])
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(screen.accessNodes().map(\.label), ["two"])
        let hit = try XCTUnwrap(screen.hit(CGPoint(x: 100, y: 50)) { $0.kind == .text })
        XCTAssertEqual(screen.type.placed(hit.element).string, "two")
    }
}
