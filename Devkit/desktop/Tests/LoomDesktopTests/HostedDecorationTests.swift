#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI
import XCTest

final class HostedDecorationTests: DesktopStageTextTestCase {
    private let red = LoomColor(red: 1, green: 0, blue: 0), green = LoomColor(red: 0, green: 1, blue: 0), pale = LoomColor(red: 1, green: 0.8, blue: 0.8)
    private let registry = LoomHostText(limit: 1, keepsTextForRegistration: true), edge: CGFloat = 8

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
    }

    override func tearDown() {
        LoomView.makeSurface = nil
        super.tearDown()
    }

    private func layout(fills: [(rect: CGRect, color: LoomColor)] = [], backgroundFills: [(rect: CGRect, color: LoomColor)] = [], _ decoration: LoomHostTextDecoration? = nil) throws -> LoomHostTextLayout {
        let label = LoomCoreTextBackend.Label("Quoted", font: .systemFont(ofSize: 20)), text = try XCTUnwrap(label.layout(width: 1000))
        return try XCTUnwrap(LoomHostTextLayout(lines: text.lines, origins: text.origins, size: text.size, lineHeight: text.lineHeight, string: label.string, paletteIdentity: 0, supported: true,
                                                fills: fills, backgroundFills: backgroundFills, decoration: decoration)).withFixedColors()
    }

    private func spans(_ layout: LoomHostTextLayout) -> Value {
        LoomHostText.spans(id: "text", generation: registry.register("text", layout), text: layout.string as String)
    }

    private func view(_ layout: LoomHostTextLayout, padding: CGFloat = 8, room: CGFloat = 8) throws -> LoomView {
        let source = """
        state text = nil
        state ink = "#000000"
        state fade = 1
        VStack(spacing: 0, alignment: .leading) { Text(spans: text).foreground(ink).opacity(fade).selectable().id("text").padding(\(room)) Spacer() }.padding(\(padding - room)).frame(width: 120, height: 60)
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans(layout)],
                            frame: CGRect(x: 0, y: 0, width: 120, height: 60), trust: .app, hostTextRegistry: registry)
        view.backgroundToken = "clear"
        return view
    }

    private func pixels(_ image: LoomPixelImage?, _ rect: CGRect, scale: CGFloat = 1) throws -> [[UInt8]] {
        let image = try XCTUnwrap(image), area = CGRect(x: (rect.minX + edge) * scale, y: (rect.minY + edge) * scale, width: rect.width * scale, height: rect.height * scale)
        return (Int(area.minY) ..< Int(area.maxY)).flatMap { y in
            (Int(area.minX) ..< Int(area.maxX)).map { x in Array(image.pixels[y * image.bytesPerRow + x * 4 ..< y * image.bytesPerRow + x * 4 + 4]) }
        }
    }

    private func isDark(_ pixel: [UInt8]) -> Bool { pixel[3] > 200 && pixel[0 ..< 3].allSatisfy { $0 < 60 } }

    func testABoxAndABarLieUnderTheLettersAndAMarkOverThem() throws {
        let size = try layout().size, box = CGRect(x: -6, y: -4, width: size.width + 12, height: size.height + 8), bar = CGRect(x: -6, y: -4, width: 3, height: size.height + 8)
        let mark = CGRect(x: 3, y: 0, width: 4, height: size.height), parts = [(box, pale), (bar, red)]
        let text = try layout(LoomHostTextDecoration(bounds: box) { [green] context, _, letters in
            for (rect, color) in parts {
                context.setFillColor(color)
                context.fill(rect)
            }
            letters()
            context.setFillColor(green)
            context.fill(mark)
        })
        for scale: CGFloat in [1, 2] {
            let image = try view(text).snapshotImage(scale: scale)
            XCTAssertTrue(try pixels(image, bar, scale: scale).allSatisfy { $0 == [0, 0, 255, 255] })
            XCTAssertTrue(try pixels(image, mark, scale: scale).allSatisfy { $0 == [0, 255, 0, 255] })
            XCTAssertTrue(try pixels(image, CGRect(x: -3, y: -4, width: size.width, height: 3), scale: scale).allSatisfy { $0 == [204, 204, 255, 255] })
            let letters = try pixels(image, CGRect(x: 7, y: 0, width: size.width - 7, height: size.height), scale: scale)
            XCTAssertTrue(letters.contains(where: isDark))
            XCTAssertTrue(letters.allSatisfy { $0[3] == 255 })
            XCTAssertTrue(try pixels(image, CGRect(x: box.maxX, y: -8, width: 10, height: 30), scale: scale).allSatisfy { $0[3] == 0 })
        }
    }

    func testAFoldedQuoteHasRoundCornersAndItsLettersFade() throws {
        let box = CGRect(origin: .zero, size: try layout().size)
        func image(fades: Bool) throws -> LoomPixelImage? {
            try view(layout(LoomHostTextDecoration(bounds: box) { [pale] context, _, letters in
                context.saveGState()
                context.addPath(CGPath(roundedRect: box, cornerWidth: 6, cornerHeight: 6, transform: nil))
                context.clip()
                context.setFillColor(pale)
                context.fill(box)
                context.beginTransparencyLayer(auxiliaryInfo: nil)
                letters()
                if fades {
                    context.setBlendMode(.destinationIn)
                    context.setFillColor(LoomColor(red: 0, green: 0, blue: 0, alpha: 0.5))
                    context.fill(box)
                }
                context.endTransparencyLayer()
                context.restoreGState()
            })).snapshotImage(scale: 2)
        }
        for (fades, darkest) in [(false, 0), (true, 102)] {
            let image = try image(fades: fades), greens = try pixels(image, box.insetBy(dx: 0, dy: 1), scale: 2).filter { $0[3] == 255 }.map { Int($0[1]) }
            XCTAssertTrue(try pixels(image, CGRect(x: 0, y: 0, width: 1, height: 1), scale: 2).allSatisfy { $0[3] == 0 })
            XCTAssertTrue(try pixels(image, CGRect(x: 8, y: 0, width: 4, height: 1), scale: 2).allSatisfy { $0 == [204, 204, 255, 255] })
            XCTAssertEqual(try XCTUnwrap(greens.min()), darkest, accuracy: 3)
        }
    }

    func testADecoratedTextHasThePixelsOfAPlainOne() throws {
        let dot = CGRect(x: 4, y: -4, width: 4, height: 4), plain = try layout(fills: [(dot, green)])
        let decorated = try layout(LoomHostTextDecoration(bounds: dot) { [green] context, _, letters in
            letters()
            context.setFillColor(green)
            context.fill(dot)
        })
        for scale: CGFloat in [1, 1.25, 1.5, 2] {
            let direct = try XCTUnwrap(view(plain).snapshotImage(scale: scale)), kept = try XCTUnwrap(view(decorated).snapshotImage(scale: scale))
            XCTAssertTrue(try pixels(kept, dot, scale: scale).allSatisfy { $0 == [0, 255, 0, 255] })
            XCTAssertEqual(zip(direct.pixels, kept.pixels).filter { abs(Int($0) - Int($1)) > 2 }.count, 0, "\(scale)")
        }
        func rows(_ padding: CGFloat, from first: Int) throws -> [ArraySlice<UInt8>] {
            let image = try XCTUnwrap(view(decorated, padding: padding).snapshotImage(scale: 1.25))
            return (first ..< first + 70).map { image.pixels[$0 * image.bytesPerRow + first * 4 ..< $0 * image.bytesPerRow + (first + 140) * 4] }
        }
        XCTAssertEqual(try rows(9, from: 1), try rows(8, from: 0))
    }

    func testMarksWithoutADecorationLieOverAndUnderTheLetters() throws {
        let size = try layout().size, over = CGRect(x: 0, y: 0, width: 20, height: size.height), whole = CGRect(origin: .zero, size: size)
        let image = try view(layout(fills: [(over, green)], backgroundFills: [(whole, pale)])).snapshotImage(scale: 1)
        XCTAssertTrue(try pixels(image, over).allSatisfy { $0 == [0, 255, 0, 255] })
        let rest = try pixels(image, CGRect(x: 20, y: 0, width: size.width - 20, height: size.height))
        XCTAssertTrue(rest.contains(where: isDark))
        XCTAssertTrue(rest.contains([204, 204, 255, 255]))
    }

    func testMarksOutsideTheFrameAreCutAtTheMarginOfLoomUI() throws {
        let size = try layout().size, box = CGRect(x: -6, y: -6, width: size.width + 12, height: size.height + 12)
        let boxed = try layout(LoomHostTextDecoration(bounds: box) { [green] context, _, _ in
            context.setFillColor(green)
            context.fill(box)
        })
        for text in [boxed, try layout(fills: [(box, green)])] {
            let image = try view(text, room: 0).snapshotImage(scale: 2)
            XCTAssertTrue(try pixels(image, CGRect(x: -2, y: -3, width: size.width, height: size.height), scale: 2).allSatisfy { $0 == [0, 255, 0, 255] })
            for outside in [CGRect(x: -8, y: -8, width: 6, height: 40), CGRect(x: -8, y: -8, width: 100, height: 5), CGRect(x: (size.width + 3).rounded(.up), y: -8, width: 4, height: 40)] {
                XCTAssertTrue(try pixels(image, outside, scale: 2).allSatisfy { $0[3] == 0 })
            }
        }
    }

    func testAClipAndASceneOfADecorationKeepTheirPlace() throws {
        let ink = LoomContextInk(document: try LoomCompiler.compile("VStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 30, height: 6) Rect().fill(\"#0000ff\").frame(width: 30, height: 6) }"))
        ink.prepare(state: [:], size: CGSize(width: 30, height: 12), theme: .light)
        let size = try layout().size, half = CGRect(x: 0, y: 0, width: 30, height: size.height)
        let text = try layout(LoomHostTextDecoration(bounds: .zero) { context, _, letters in
            context.clip(to: half)
            letters()
            context.translateBy(x: 10, y: 0)
            ink.draw(in: context, dirtyRect: context.boundingBoxOfClipPath, flipped: true)
        })
        for scale: CGFloat in [1, 2] {
            let image = try view(text).snapshotImage(scale: scale)
            XCTAssertTrue(try pixels(image, CGRect(x: 0, y: 0, width: 10, height: size.height), scale: scale).contains(where: isDark))
            XCTAssertTrue(try pixels(image, CGRect(x: 10, y: 0, width: 20, height: 6), scale: scale).allSatisfy { $0 == [0, 0, 255, 255] })
            XCTAssertTrue(try pixels(image, CGRect(x: 10, y: 6, width: 20, height: 6), scale: scale).allSatisfy { $0 == [255, 0, 0, 255] })
            XCTAssertTrue(try pixels(image, CGRect(x: 30, y: 0, width: 40, height: size.height), scale: scale).allSatisfy { $0[3] == 0 })
        }
    }

    func testATextFarBelowTheTopOfItsElementIsDrawn() throws {
        let source = "state text = nil\nZStack(alignment: .topLeading) { Text(spans: text).foreground(\"#000000\").frame(height: 3000).offset(y: -1480) }.frame(width: 120, height: 60)"
        let text = spans(try layout(LoomHostTextDecoration(bounds: .zero) { _, _, letters in letters() }))
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": text],
                            frame: CGRect(x: 0, y: 0, width: 120, height: 60), trust: .app, hostTextRegistry: registry)
        XCTAssertTrue(try pixels(view.snapshotImage(scale: 1), CGRect(x: -8, y: -8, width: 120, height: 60)).contains(where: isDark))
    }

    func testAPictureIsKeptUntilTheTextOrItsInkChanges() throws {
        var drawn = 0
        let decoration = LoomHostTextDecoration(bounds: .zero) { _, _, letters in
            drawn += 1
            letters()
        }
        let view = try view(layout(decoration)), first = try XCTUnwrap(view.snapshotImage(scale: 1))
        XCTAssertEqual(drawn, 1)
        XCTAssertEqual(view.snapshotImage(scale: 1)?.pixels, first.pixels)
        XCTAssertEqual(drawn, 1)
        view.runtime.set("ink", .string("#ff0000"))
        let image = view.snapshotImage(scale: 1)
        XCTAssertEqual(drawn, 2)
        XCTAssertTrue(try pixels(image, CGRect(x: 0, y: 0, width: 60, height: 24)).contains([0, 0, 255, 255]))
        view.runtime.set("text", spans(try layout(decoration)))
        XCTAssertEqual(view.snapshotImage(scale: 1)?.pixels, image?.pixels)
        XCTAssertEqual(drawn, 3)
        view.runtime.set("fade", .double(0.5))
        XCTAssertNotEqual(view.snapshotImage(scale: 1)?.pixels, image?.pixels)
        XCTAssertEqual(drawn, 3)
    }

    func testReplayedRowsShowTheSameDecoratedTexts() throws {
        let size = try layout().size, box = CGRect(x: -3, y: -2, width: size.width + 6, height: size.height + 4)
        let text = try layout(LoomHostTextDecoration(bounds: box) { [pale] context, _, letters in
            context.setFillColor(pale)
            context.fill(box)
            letters()
        })
        let source = "ScrollView { VStack(spacing: 0) { for i in range(12) key i { HStack { Text(spans: [[\"text\": \"Quoted\"]]) }.padding(5).background(\"surface\") } } }.fillWidth().fillHeight()"
        func feed(reusesRows: Bool) throws -> (picture: Data, replayed: Int) {
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 100, height: 100), state: [:])
            let hosted = HostedText(text, generation: 1, palette: screen.painter.palette), file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
            defer { try? FileManager.default.removeItem(at: file) }
            screen.type.hostedText = { _ in hosted }
            screen.painter.reusesRows = reusesRows
            XCTAssertTrue(try Desktop.run(screen, Options(["rows.loom", "--scale", "1"] + (0 ..< 6).flatMap { _ in ["--scroll", "50,50,0,-7"] } + ["--shot", file.path])))
            let handle = try XCTUnwrap(screen.hostedPage?.handle)
            XCTAssertEqual(loom_host_page_kept_picture(handle, 0).count > 0, reusesRows)
            return (try Data(contentsOf: file), screen.replayedRows)
        }
        let painted = try feed(reusesRows: false), replayed = try feed(reusesRows: true), shown = try XCTUnwrap(TestPNG.decode(painted.picture)).rgba
        XCTAssertEqual(painted.replayed, 0)
        XCTAssertGreaterThan(replayed.replayed, 0)
        XCTAssertEqual(replayed.picture, painted.picture)
        XCTAssertTrue(stride(from: 0, to: shown.count, by: 4).contains { shown[$0 ..< $0 + 3] == [255, 204, 204] })
    }
}
#endif
