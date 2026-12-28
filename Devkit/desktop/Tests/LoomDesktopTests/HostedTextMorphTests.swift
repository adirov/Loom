@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
@_spi(LoomDesktop) import LoomUI
import XCTest

final class HostedTextMorphTests: DesktopStageTextTestCase {
    private let size = CGSize(width: 320, height: 520), registry = LoomHostText(limit: 16, keepsTextForRegistration: true)
    private let red = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
    private var view: LoomView?, revision = 0

    override func tearDown() {
        view = nil
        LoomView.makeSurface = nil
        super.tearDown()
    }

    private func label(_ text: String, size: CGFloat = 20) -> LoomCoreTextBackend.Label { LoomCoreTextBackend.Label(text, font: .systemFont(ofSize: size), color: .black) }

    private func layout(_ text: String, size: CGFloat = 20, width: CGFloat = 1000, lineLimit: Int? = nil) throws -> LoomHostTextLayout {
        try XCTUnwrap(label(text, size: size).layout(width: width, lineLimit: lineLimit)).withFixedColors()
    }

    private func spans(_ layout: LoomHostTextLayout) -> Value {
        revision += 1
        let id = "chat/message.v\(revision)"
        return LoomHostText.spans(id: id, generation: registry.register(id, layout), text: layout.string as String)
    }

    private func open(_ layout: LoomHostTextLayout, _ modifiers: String = "") throws -> Screen {
        let source = "state text = nil\nVStack(spacing: 0, alignment: .leading) { Text(spans: text).contentTransition(\"textMorph\")\(modifiers).id(\"text\"); Spacer() }.fillWidth().fillHeight()"
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans(layout)],
                            frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: registry)
        self.view = view
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNotNil(screen.type.hosted(try XCTUnwrap(view.element(id: "text"))))
        return screen
    }

    private func change(_ screen: Screen, to layout: LoomHostTextLayout, at time: Double) {
        view?.runtime.set("text", spans(layout))
        screen.frame(size, scale: 1, time: time)
    }

    private func shown() throws -> ShownContent {
        try XCTUnwrap((XCTUnwrap(view?.element(id: "text")).renderObject as? Look)?.changes)
    }

    private func place(_ unit: Int, in side: HostedLetters) throws -> CGPoint {
        let frame = try XCTUnwrap(side.text.hosted.frames(NSRange(location: unit, length: 1)).first)
        return CGPoint(x: side.text.origin.x + frame.minX, y: side.text.origin.y + frame.minY)
    }

    private func words(_ count: Int, _ word: String = "word") -> String { (0..<count).map { "\(word)\($0)" }.joined(separator: " ") }

    func testKeptLettersStartWhereTheyStoodAndNewOnesFadeIn() throws {
        let screen = try open(layout("at nine"))
        change(screen, to: try layout("at about nine"), at: 1)
        let morph = try XCTUnwrap(shown().hostedMorph), start = morph.letters.steps(at: 1)
        XCTAssertEqual(morph.letters.new.letters, LoomTextMorph.letters(of: "at about nine"))
        XCTAssertEqual(start.count, 6)
        for step in start {
            let unit = morph.letters.new.letters[step.letter].units.lowerBound, from = try place(unit < 2 ? unit : unit - 6, in: morph.old), to = try place(unit, in: morph.new)
            XCTAssertTrue(step.isNew)
            XCTAssertEqual(step.pose.opacity, 1)
            XCTAssertEqual(Double(to.x) + step.pose.x, Double(from.x), accuracy: 1)
            XCTAssertEqual(Double(to.y) + step.pose.y, Double(from.y), accuracy: 0.01)
        }
        XCTAssertLessThan(try XCTUnwrap(start.last).pose.x, -20)
        let middle = morph.letters.steps(at: 1.2)
        XCTAssertEqual(middle.count, 11)
        XCTAssertEqual(middle.filter { $0.pose.opacity > 0 && $0.pose.opacity < 1 }.count, 5)
        screen.frame(size, scale: 1, time: 1.2)
        XCTAssertNotNil(try shown().hostedMorph)
        screen.frame(size, scale: 1, time: 1.5)
        XCTAssertNil(try shown().hostedMorph)
    }

    #if os(Linux) || os(Windows)
    func testOnlyRegisteredTextUsesTheAppLayout() throws {
        hold(RustHostedPage.isOn, false) { RustHostedPage.isOn = $0 }
        let document = try LoomCompiler.compile("state text = []\nScrollView { VStack { Text(spans: text); Spacer().frame(height: 600) } }")
        let hint = try XCTUnwrap(LoomCoreTextBackend.Label("Reply", font: .systemFont(ofSize: 24), color: red).layout(width: 200)).withFixedColors()
        let text = LoomHostText.spans(id: "hint", generation: 0, text: "Reply")
        registry.register("other", hint)
        func draw(_ rust: Bool, _ theme: LoomTheme, _ scale: Double) throws -> Data {
            RustHostedPage.isOn = rust
            if rust { registry.unregister("hint") } else { registry.register("hint", hint) }
            view = LoomView(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: ["text": text],
                                frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: registry)
            let screen = try XCTUnwrap(view?.surface as? Screen)
            func frame() throws -> Data { try captureData(size, scale) { screen.frame(self.size, scale: $0, time: 1) } }
            if rust {
                _ = try frame()
                XCTAssertTrue(screen.drawsRustPage)
                registry.register("hint", hint)
            }
            return try frame()
        }
        for (theme, scale) in [(LoomTheme.light, 1.0), (.dark, 1.0), (.light, 1.5), (.dark, 1.5)] {
            XCTAssertEqual(try draw(false, theme, scale), try draw(true, theme, scale))
        }
    }
    #endif

    func testEveryStyledPieceGivesItsOwnLetters() throws {
        func styled(_ name: String, _ rest: String = " сказал: да") throws -> LoomHostTextLayout {
            let spans = [LoomCoreTextBackend.Label.Span(name, font: .systemFont(ofSize: 20, weight: .bold), color: red), LoomCoreTextBackend.Label.Span(rest, font: .systemFont(ofSize: 20), color: .black)]
            return try XCTUnwrap(LoomCoreTextBackend.Label(spans: spans).layout(width: 90)).withFixedColors()
        }
        let screen = try open(styled("Ira"))
        change(screen, to: try styled("Irina"), at: 1)
        let morph = try XCTUnwrap(shown().hostedMorph), text = morph.letters.new
        XCTAssertGreaterThan(morph.new.lineCount, 1)
        XCTAssertEqual(text.letters, LoomTextMorph.letters(of: "Irina сказал: да"))
        for (index, letter) in text.letters.enumerated() {
            let frame = try XCTUnwrap(morph.new.text.hosted.frames(NSRange(letter.units)).first).offsetBy(dx: morph.new.text.origin.x, dy: morph.new.text.origin.y)
            XCTAssertEqual(text.center(of: index).x, frame.midX, accuracy: 1)
            XCTAssertTrue((frame.minY...frame.maxY).contains(text.center(of: index).y))
        }
        let kept = morph.letters.steps(at: 1).filter { $0.isNew && $0.pose.opacity == 1 }
        XCTAssertGreaterThanOrEqual(kept.count, 9)
        change(screen, to: try styled("שלום", "!"), at: 2)
        XCTAssertEqual(try XCTUnwrap(shown().hostedMorph).letters.new.letters, LoomTextMorph.letters(of: "שלום!"))
    }

    func testAnInterruptedMorphGoesOnFromTheShownLetters() throws {
        let screen = try open(layout("Follow"), ".frame(width: 200)")
        change(screen, to: try layout("Following"), at: 1)
        let first = try XCTUnwrap(shown().hostedMorph).letters
        change(screen, to: try layout("Follow"), at: 1.15)
        let leaving = try XCTUnwrap(shown().hostedMorph).letters.steps(at: 1.15).filter { !$0.isNew }.map(\.pose.opacity)
        XCTAssertEqual(leaving, first.steps(at: 1.15).suffix(3).map(\.pose.opacity))
        XCTAssertTrue(leaving.allSatisfy { $0 > 0 && $0 < 1 })
    }

    func testOneChangedWordOfALongMessageLeavesTheRestInPlace() throws {
        let head = words(70), tail = words(70, "tail"), string = "\(head) new \(tail)", start = head.utf16.count + 1
        let screen = try open(layout("\(head) old \(tail)", size: 10, width: 280))
        change(screen, to: try layout(string, size: 10, width: 280), at: 1)
        let morph = try XCTUnwrap(shown().hostedMorph), letters = morph.letters.new.letters, steps = morph.letters.steps(at: 1)
        XCTAssertGreaterThan(morph.new.lineCount, 10)
        XCTAssertLessThan(steps.count, 40)
        let kept = steps.filter { $0.isNew && letters[$0.letter].units.count > 1 }, covered = kept.reduce(into: Set<Int>()) { $0.formUnion(letters[$1.letter].units) }
        XCTAssertTrue(string.utf16.enumerated().allSatisfy { covered.contains($0.offset) || (start - 1..<start + 4).contains($0.offset) || $0.element == 0x20 })
        XCTAssertEqual(kept.filter { letters[$0.letter].units.upperBound <= start }.map(\.pose), [.rest])
        for step in kept {
            let unit = letters[step.letter].units.lowerBound, from = try place(unit, in: morph.old), to = try place(unit, in: morph.new)
            XCTAssertEqual(step.pose.opacity, 1)
            XCTAssertEqual(Double(to.x) + step.pose.x, Double(from.x), accuracy: 1)
            XCTAssertEqual(Double(to.y) + step.pose.y, Double(from.y), accuracy: 0.01)
        }
        screen.frame(size, scale: 1, time: 1.6)
        XCTAssertNil(try shown().hostedMorph)
    }

    func testALongMessageThatIsReplacedChangesLineByLine() throws {
        let screen = try open(layout(words(130), size: 10, width: 280))
        change(screen, to: try layout(words(130, "other"), size: 10, width: 280), at: 1)
        let morph = try XCTUnwrap(shown().hostedMorph), steps = morph.letters.steps(at: 1.13)
        XCTAssertNil(morph.letters.fillOpacities(at: 1))
        XCTAssertEqual([morph.letters.old.letters.count, morph.letters.new.letters.count], [morph.old.lineCount, morph.new.lineCount])
        let leaving = steps.filter { !$0.isNew }.map(\.pose.opacity), entering = steps.filter(\.isNew).map(\.pose.opacity)
        XCTAssertEqual(leaving, leaving.sorted())
        XCTAssertEqual(leaving.last, 1)
        XCTAssertEqual(entering, entering.sorted(by: >))
        XCTAssertFalse(entering.isEmpty)
    }

    func testAShortenedExcerptKeepsItsLettersAndItsEllipsis() throws {
        let rest = " title of a message " + words(200)
        let screen = try open(layout("A long" + rest, width: 150, lineLimit: 1))
        change(screen, to: try layout("Another long" + rest, width: 150, lineLimit: 1), at: 1)
        let morph = try XCTUnwrap(shown().hostedMorph), letters = morph.letters
        XCTAssertNotNil(letters.fillOpacities(at: 1))
        XCTAssertGreaterThanOrEqual(letters.steps(at: 1).filter { $0.isNew && $0.pose.opacity == 1 }.count, 4)
        let rested = letters.steps(at: 1.6), mark = letters.new.letters.count - 1
        XCTAssertEqual(rested.map(\.pose), Array(repeating: .rest, count: letters.new.letters.count))
        XCTAssertEqual(letters.new.frame(of: mark).minX, letters.new.letters.indices.map { letters.new.frame(of: $0).minX }.max())
    }

    func testBoxesThatTheMacDoesNotSplitChangeAtOnce() throws {
        let first = NSRange(location: 0, length: 2), box = CGRect(x: 0, y: 0, width: 20, height: 20), old = try layout("at nine"), new = try layout("at about nine")
        for (from, to) in [(old.withSpoilers([(first, box)], color: .black), new), (old, new.withSpoilers([(first, box)], color: .black)), (old, new.withEmojis([(first, "1", box)]))] {
            let screen = try open(from)
            change(screen, to: to, at: 1)
            XCTAssertNil(try shown().hostedMorph)
        }
        let lines = try XCTUnwrap(label("at nine").hostLayout(lines: old.lines, origins: old.origins, size: old.size, lineHeight: old.lineHeight, paletteIdentity: 0, lineFills: [[(box, red)]]))
        XCTAssertEqual([old, lines, old.withHighlight([box], color: red), old.withFills([(box, red)])].map(\.splitsLetters), [true, false, false, true])
    }

    func testReducedMotionAndANewLayoutOfTheSameTextDoNotMorph() throws {
        let previous = LoomStandardLibrary.reduceMotionOverride
        defer { LoomStandardLibrary.reduceMotionOverride = previous }
        let screen = try open(layout("at nine"))
        change(screen, to: try layout("at nine", size: 22), at: 1)
        XCTAssertNil(try shown().hostedMorph)
        change(screen, to: try layout("at about nine"), at: 2)
        XCTAssertNotNil(try shown().hostedMorph)
        change(screen, to: try layout("at about nine"), at: 2.1)
        XCTAssertNil(try shown().hostedMorph)
        LoomStandardLibrary.reduceMotionOverride = true
        change(screen, to: try layout("at nine"), at: 3)
        XCTAssertNil(try shown().hostedMorph)
    }

    private func picture(from old: LoomHostTextLayout, to new: LoomHostTextLayout, at time: Double) throws -> TestPNG.Picture {
        let stage = try PaintStage("state text = \"old\"\nVStack(spacing: 0, alignment: .leading) { Text(spans: [[\"text\": text]]).contentTransition(\"textMorph\"); Spacer() }.fillWidth().fillHeight()", CGSize(width: 200, height: 120))
        let texts = [old, new].enumerated().map { HostedText($0.element, generation: UInt64($0.offset + 1), palette: stage.painter.palette) }
        var shown = texts[0]
        stage.painter.type.hostedText = { _ in shown }
        stage.painter.changingNodes = stage.session.runtime.document.contentTransitionNodes
        stage.before = { [unowned stage] time in
            guard time > 0 else { return }
            shown = texts[1]
            stage.session.runtime.set("text", .string("new"))
        }
        return try XCTUnwrap(TestPNG.decode(stage.shot(0, 1, time)))
    }

    private func columns(_ picture: TestPNG.Picture) -> [Int] { (0..<picture.width).filter { x in (0..<picture.height).contains { isDark(picture.rgb(x, $0)) } } }
    private func rows(_ picture: TestPNG.Picture) -> [Int] { (0..<picture.height).filter { y in (0..<picture.width).contains { isDark(picture.rgb($0, y)) } } }
    private func isDark(_ color: (r: Int, g: Int, b: Int)) -> Bool { color.r < 100 && color.g < 100 && color.b < 100 }

    func testAMessageIsDrawnOnItsWayToItsNewWords() throws {
        let old = try layout("at nine"), new = try layout("at about nine")
        func end(_ from: LoomHostTextLayout, _ to: LoomHostTextLayout, at time: Double) throws -> Int { try XCTUnwrap(columns(picture(from: from, to: to, at: time)).last) }
        let before = try end(new, old, at: 3), after = try end(old, new, at: 3)
        XCTAssertGreaterThan(after, before + 30)
        XCTAssertLessThanOrEqual(abs(try end(old, new, at: 1) - before), 1)
        let middle = try end(old, new, at: 1.04)
        XCTAssertGreaterThan(middle, before + 3)
        XCTAssertLessThan(middle, after - 3)
    }

    func testAMarkUnderTheOldTextFadesAway() throws {
        let old = try layout("at nine").withFills([(CGRect(x: 0, y: 2, width: 40, height: 3), red)]), new = try layout("at about nine")
        func reds(at time: Double) throws -> Int {
            let picture = try picture(from: old, to: new, at: time)
            return stride(from: 0, to: picture.rgba.count, by: 4).filter { picture.rgba[$0] > 200 && picture.rgba[$0 + 1] < 80 && picture.rgba[$0 + 2] < 80 }.count
        }
        XCTAssertGreaterThan(try reds(at: 1), 80)
        XCTAssertEqual(try reds(at: 3), 0)
    }

    func testLeavingLinesAreCutAtTheNewFrame() throws {
        let old = try layout("one two three", width: 50), new = try layout("one"), rows = rows(try picture(from: old, to: new, at: 1))
        XCTAssertGreaterThan(old.lines.count, 1)
        XCTAssertFalse(rows.isEmpty)
        XCTAssertLessThan(try XCTUnwrap(rows.last), Int(new.size.height.rounded(.up)))
    }
}
