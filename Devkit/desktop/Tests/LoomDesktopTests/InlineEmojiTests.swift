@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class InlineEmojiTests: OpenStageTestCase {
    private final class Media: LoomHostedArtwork {
        let tint: LoomColor
        var playback: [Bool] = []

        init(_ tint: LoomColor) {
            self.tint = tint
            super.init()
            layer.contents = InlineEmojiTests.solid([255, 0, 0, 255])
        }

        override func playbackChanged() { playback.append(isPlayable) }
    }

    private final class Source: LoomImageSource {
        var media: [Media] = []
        var late: [(LoomPixelImage?, Bool) -> Void] = []

        func handles(_ name: String) -> Bool { name == "emoji:42" || name == "emoji:late" }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            if name == "emoji:late" { late.append(update) } else { update(InlineEmojiTests.solid([0, 255, 0, 255]), false) }
            return nil
        }

        func inlineMedia(_ id: String, size: CGSize, tint: LoomColor) -> LoomInlineMedia? {
            guard id.hasPrefix("play") else { return nil }
            media.append(Media(tint))
            return media.last
        }
    }

    private static let green = [0, 255, 0], blue = [0, 0, 255], paper = [255, 255, 255]

    private static func solid(_ bgra: [UInt8], height: Int = 2) -> LoomPixelImage? {
        LoomPixelImage(width: 2, height: height, bytesPerRow: 8, pixels: (0..<2 * height).flatMap { _ in bgra })
    }

    private let size = CGSize(width: 200, height: 120), source = Source(), registry = LoomHostText(limit: 4, keepsTextForRegistration: true)

    private func hostText(_ id: String, spoiler: Bool = false, tint: LoomColor? = nil) throws -> Value {
        let range = NSRange(location: 0, length: 1)
        let layout = try XCTUnwrap(LoomHostTextLayout(lines: [], origins: [], size: CGSize(width: 60, height: 20), lineHeight: 20, string: "*", paletteIdentity: 0, supported: true,
                                                      spoilers: spoiler ? [(range, CGRect(x: 30, y: 0, width: 20, height: 20))] : [], emojis: [(range, id, CGRect(x: 30, y: 0, width: 20, height: 20))],
                                                      inlineMediaTint: tint))
        return LoomHostText.spans(id: "text", generation: registry.register("text", layout.withFixedColors()), text: "*")
    }

    private func show(_ page: String, text: Value = .null, theme: LoomTheme = .light) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("state text = nil\n" + page), context: LoomUIContext(theme: theme, localize: { $0 }), initialState: ["text": text],
                            frame: CGRect(origin: .zero, size: size), images: source, trust: .app, hostTextRegistry: registry)
        window = LoomViewWindow(size: size)
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Emoji")
        stage.show()
        draw()
        return view
    }

    private func draw() {
        stageFrames(size, step: 0.5)
    }

    private func screenshot(after steps: [() -> Void] = []) throws -> TestPNG.Picture {
        try XCTUnwrap(TestPNG.decode(captureData(size, frame: { _ in self.draw() }, step: { index in
            guard index < steps.count else { return false }
            steps[index]()
            return true
        })))
    }

    private func color(_ picture: TestPNG.Picture, _ point: CGPoint) -> [Int] {
        let color = picture.rgb(Int(point.x), Int(point.y))
        return [color.r, color.g, color.b]
    }

    private func middle(_ view: LoomView, _ id: String) throws -> CGPoint {
        let rect = view.rect(of: try XCTUnwrap(view.element(id: id)))
        XCTAssertGreaterThan(rect.width, 8)
        return CGPoint(x: rect.midX, y: rect.midY)
    }

    private func span(_ emoji: String, spoiler: Bool = false) -> String { ##"VStack(alignment: "leading") { Text { Span("W").emoji("\##(emoji)")\##(spoiler ? ".spoiler()" : "") }.font(size: 20).id("span") }.background("#ffffff").fillWidth().fillHeight()"## }

    private let host = ##"VStack(alignment: "leading") { Text(spans: text).id("host") }.background("#ffffff").fillWidth().fillHeight()"##

    private func emojiCenter(_ view: LoomView) throws -> CGPoint {
        let rect = view.rect(of: try XCTUnwrap(view.element(id: "host")))
        XCTAssertEqual(rect.size, CGSize(width: 60, height: 20))
        return CGPoint(x: rect.minX + 40, y: rect.midY)
    }

    func testAnEmojiThatTheHostKnowsIsDrawnInASpanAndInATextOfTheHost() throws {
        let spans = try show(span("42")), inSpan = try middle(spans, "span")
        XCTAssertEqual(color(try screenshot(), inSpan), Self.green)
        let hosted = try show(host, text: try hostText("42")), inHost = try emojiCenter(hosted), picture = try screenshot()
        XCTAssertEqual(color(picture, inHost), Self.green)
        XCTAssertEqual(color(picture, CGPoint(x: inHost.x - 20, y: inHost.y)), Self.paper)
    }

    func testOnlyAClipCutsAnEmojiAtTheFrameOfItsText() throws {
        for (frame, expected) in [(".frame(height: 8)", Self.green), (".frame(height: 8).clip()", Self.paper), (".frame(height: 0)", Self.paper)] {
            let spans = try show(span("42").replacingOccurrences(of: ".font(size: 20)", with: ".font(size: 40)" + frame))
            let inSpan = spans.rect(of: try XCTUnwrap(spans.element(id: "span")))
            XCTAssertEqual(color(try screenshot(), CGPoint(x: inSpan.midX, y: inSpan.minY + 24)), expected, frame)
            let hosted = try show(host.replacingOccurrences(of: #".id("host")"#, with: frame + #".id("host")"#), text: try hostText("42"))
            let inHost = hosted.rect(of: try XCTUnwrap(hosted.element(id: "host")))
            XCTAssertEqual(color(try screenshot(), CGPoint(x: inHost.minX + 40, y: inHost.minY + 16)), expected, frame)
        }
    }

    func testAnEmojiThatNobodyKnowsLeavesItsPlaceEmpty() throws {
        var theme = LoomTheme.light
        theme.images = { $0 == "7" ? Self.solid([0, 255, 0, 255]) : nil }
        for id in ["7", "7:8"] {
            let view = try show(span(id), theme: theme), place = try middle(view, "span")
            XCTAssertEqual(color(try screenshot(), place), Self.paper, id)
        }
    }

    func testNothingOfAnEmojiIsSeenBelowAClosedSpoiler() throws {
        func isColored(_ picture: TestPNG.Picture) -> Bool {
            stride(from: 0, to: picture.rgba.count, by: 4).contains { at in
                let color = picture.rgba[at ..< at + 3]
                return (color.max() ?? 0) - (color.min() ?? 0) > 60
            }
        }
        for id in ["42", "play"] {
            _ = try show(span(id, spoiler: true))
            XCTAssertFalse(isColored(try screenshot()), id)
            _ = try show(host, text: try hostText(id, spoiler: true))
            XCTAssertFalse(isColored(try screenshot()), id)
        }
        XCTAssertEqual(source.media.map(\.playback), [[], []])
    }

    func testAnOpenedSpoilerShowsItsEmojiAndKeepsTheOthers() throws {
        let view = try show(##"VStack(alignment: "leading") { Text { Span("W").emoji("play.1").spoiler(); Span("W").emoji("play.2") }.font(size: 20).id("span") }.background("#ffffff").fillWidth().fillHeight()"##)
        let text = try XCTUnwrap(view.element(id: "span")), screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertEqual(source.media.map(\.playback), [[], [true]])
        screen.type.spoilers.reveal(text)
        for _ in 0..<4 { draw() }
        XCTAssertEqual(source.media.map(\.playback), [[true], [true]])
        let rect = view.rect(of: text)
        XCTAssertEqual(color(try screenshot(), CGPoint(x: rect.minX + rect.width / 4, y: rect.midY)), Self.blue)
    }

    func testAnOpenedSpoilerShowsAPictureEmojiAndKeepsTheOthers() throws {
        let view = try show(##"VStack(alignment: "leading") { Text { Span("W").emoji("42").spoiler(); Span("W").emoji("42") }.font(size: 20).id("span") }.background("#ffffff").fillWidth().fillHeight()"##)
        let text = try XCTUnwrap(view.element(id: "span")), screen = try XCTUnwrap(view.surface as? Screen), rect = view.rect(of: text)
        let first = CGPoint(x: rect.minX + 8, y: rect.midY), second = CGPoint(x: rect.minX + 30, y: rect.midY)
        var picture = try screenshot()
        XCTAssertNotEqual(color(picture, first), Self.green)
        XCTAssertEqual(color(picture, second), Self.green)
        screen.type.spoilers.reveal(text)
        for _ in 0..<6 { draw() }
        picture = try screenshot()
        XCTAssertEqual(color(picture, first), Self.green)
        XCTAssertEqual(color(picture, second), Self.green)
    }

    func testAPlayingEmojiTakesTheInkThatTheHostNames() throws {
        let red = LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1), view = try show(host, text: try hostText("play", tint: red)), place = try emojiCenter(view)
        XCTAssertEqual(color(try screenshot(), place), Self.blue)
        XCTAssertEqual(source.media.map(\.tint), [red])
        _ = try show(host.replacingOccurrences(of: #".id("host")"#, with: ##".color("#00ff00").id("host")"##), text: try hostText("play"))
        XCTAssertEqual(source.media.last?.tint, LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1))
    }

    func testAPlayingEmojiTakesTheTintOfTheButtonBelowThePointer() throws {
        let view = try show(##"VStack { Button { Text { Span("W").emoji("play") }.font(size: 20).color("#00ff00").hoverTint("#ff0000") }.onTap {}.id("button") }.fillWidth().fillHeight()"##)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.painter.hoverContent = try XCTUnwrap(view.element(id: "button"))
        draw()
        XCTAssertEqual(source.media.map(\.tint), [LoomColor.loomSRGB(red: 0, green: 1, blue: 0, alpha: 1), LoomColor.loomSRGB(red: 1, green: 0, blue: 0, alpha: 1)])
    }

    func testAPictureThatArrivesLateIsShown() throws {
        let empty = try middle(try show(span("late")), "span")
        XCTAssertEqual(color(try screenshot(), empty), Self.paper)
        let place = try middle(try show(span("late")), "span")
        XCTAssertEqual(source.late.count, 2)
        XCTAssertEqual(color(try screenshot(after: [{ self.source.late.last?(Self.solid([0, 255, 0, 255]), false) }]), place), Self.green)
    }

    func testAWatchedPictureOfTheThemeIsShownWhenItArrivesAndWhenItChanges() throws {
        let names: Set = ["late:1", "late:2"]
        names.forEach(LoomImageNames.watch)
        defer { names.forEach(LoomImageNames.unwatch) }
        var theme = LoomTheme.light, album: [String: LoomPixelImage] = [:]
        album["late:1"] = Self.solid([255, 0, 0, 255], height: 8)
        theme.images = { album[$0] }
        let page = ##"""
            VStack(alignment: "leading") {
                Text { Span("W").emoji("late:1") }.font(size: 20).id("changes")
                Text { Span("W").emoji("late:2") }.font(size: 20).id("arrives")
                Text(spans: text).id("host")
            }.background("#ffffff").fillWidth().fillHeight()
            """##
        let view = try show(page, text: try hostText("late:1"), theme: theme)
        let changes = try middle(view, "changes"), arrives = try middle(view, "arrives"), inHost = try emojiCenter(view)
        let picture = try screenshot(after: [{
            for name in names { album[name] = Self.solid([0, 255, 0, 255], height: 8) }
            LoomImageNames.invalidate(names)
        }])
        for place in [changes, arrives, inHost, CGPoint(x: inHost.x - 8, y: inHost.y)] { XCTAssertEqual(color(picture, place), Self.green) }
    }

    private let rows = ##"""
        ScrollView {
            VStack(alignment: "leading", spacing: 0) {
                for i in range(3) key i { HStack { Text { Span("W").emoji("play") }.font(size: 20) }.frame(height: 30) }
                Rect().frame(width: 10, height: 400)
            }
        }.background("#ffffff").fillWidth().fillHeight().id("feed")
        """##

    func testAPlaceholderOverAnEmojiLeavesWhenItIsToldTo() throws {
        _ = try show(rows)
        let page = """
            state leaving = false
            on leave() {
                leaving = true
                after(0.2) { emit("gone") }
            }
            Rect().fill("#00ff00").fillWidth().fillHeight().keyframes(opacity: [0.2, 0.6, 0.2], duration: 1.5, repeat: true)
            """
        let host = LoomLayerHost(document: try LoomCompiler.compile(page), size: CGSize(width: 20, height: 20), trust: .app)
        var isGone = false
        host.onEmit = { name, _ in if name == "gone" { isGone = true } }
        try XCTUnwrap(source.media.first).layer.addSublayer(host.layer)
        for _ in 0..<3 { draw() }
        XCTAssertTrue(host.handle("leave"))
        host.updateNow()
        _ = RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.3))
        XCTAssertFalse(isGone, "the time of the document stands while its window draws nothing")
        for _ in 0..<2 { draw() }
        XCTAssertTrue(isGone)
    }

    func testARecordedRowShowsTheNextFrameOfItsEmoji() throws {
        let view = try show(rows), media = try XCTUnwrap(source.media.first), screen = try XCTUnwrap(view.surface as? Screen)
        var texts: [Element] = []
        view.runtime.root.forEachDescendant { if $0.kind == .text { texts.append($0) } }
        let row = view.rect(of: try XCTUnwrap(texts.first))
        let change = {
            XCTAssertGreaterThan(screen.painter.replayed, 0)
            media.layer.contents = Self.solid([0, 255, 0, 255])
        }
        let picture = try screenshot(after: [() -> Void](repeating: {}, count: 6) + [change])
        XCTAssertEqual(color(picture, CGPoint(x: row.midX, y: row.midY)), Self.green)
        XCTAssertEqual(color(picture, CGPoint(x: row.midX, y: row.midY + 30)), Self.blue)
        XCTAssertEqual(source.media.map(\.playback), [[true], [true], [true]])
    }

    func testAnEmojiStopsWhenItsRowIsScrolledAway() throws {
        let view = try show(rows)
        draw()
        XCTAssertEqual(source.media.map(\.playback), [[true], [true], [true]])
        view.scroll(try XCTUnwrap(view.element(id: "feed")), toOffset: 40, animated: false)
        draw()
        XCTAssertEqual(source.media.map(\.playback), [[true, false], [true], [true]])
    }
}
