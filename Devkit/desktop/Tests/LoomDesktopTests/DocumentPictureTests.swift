@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class DocumentPictureTests: DesktopStageTestCase {
    private func ink(_ body: String, _ size: CGSize = CGSize(width: 40, height: 20), images: [String: LoomPixelImage] = [:]) throws -> LoomContextInk {
        let ink = LoomContextInk(document: try LoomCompiler.compile(body))
        ink.prepare(state: [:], size: size, theme: .light, images: images)
        return ink
    }

    func testTokenChipsFollowAnAffineTransformInPictures() throws {
        let size = CGSize(width: 220, height: 92)
        for scale in 1...2 {
            let stage = try PaintStage("""
            state query = ""
            TokenField("Find", text: $query, tokens: [["id": 1, "title": "A"], ["id": 2, "title": "Hello"]])
                .frame(width: 176, height: 60).transform(matrix: [0.9, 0.14, -0.1, 0.8, 5, 4])
            """, size)
            let data = try captureData(size, Double(scale), frame: { scale in
                stage.painter.scale = CGFloat(scale)
                stage.frame(1)
            })
            let picture = try XCTUnwrap(TestPNG.decode(data))
            let chip = picture.rgb(30 * scale, 11 * scale)
            let outside = picture.rgb(10 * scale, 11 * scale)
            XCTAssertGreaterThan(chip.b - chip.r, 100)
            XCTAssertLessThan(abs(outside.b - outside.r), 10)
        }
    }

    func testPicturesMeasureTheirOwnTextOnAnyThread() throws {
        let lock = NSLock()
        var all: [[CGSize]] = []
        DispatchQueue.concurrentPerform(iterations: 24) { _ in
            let ink = try? ink("""
            import text
            ZStack {
                let font = ["size": 20, "weight": "bold", "design": "rounded"]
                let size = text.measure("AC", font, nil, 1)
                let edges = text.ink("AC", font)
                Rect().frame(width: size[0] ?? 0, height: size[1] ?? 0).id("box")
                Rect().frame(width: edges[2] ?? 0, height: edges[3] ?? 0).id("ink")
            }
            """, CGSize(width: 100, height: 100))
            let measured = ["box", "ink"].map { ink?.geometry(of: $0)?.frame.size ?? .zero }
            lock.lock()
            all.append(measured)
            lock.unlock()
        }
        let first = try XCTUnwrap(all.first)
        XCTAssertGreaterThan(first[0].width, 20)
        XCTAssertGreaterThan(first[1].width, 15)
        XCTAssertLessThan(first[1].height, first[0].height)
        XCTAssertEqual(all, Array(repeating: first, count: 24))
    }

    func testAPictureDrawsTheNamedLabelAtTheTextOriginInTheDocumentColor() throws {
        let size = CGSize(width: 72, height: 40)
        let ink = try ink("""
        ZStack(alignment: .topLeading) {
            Text("").color("captionInk").frame(width: 60, height: 24).id("caption").offset(x: 6, y: 10)
        }.frame(width: 72, height: 40)
        """, size)
        let font = LoomFont.systemFont(ofSize: 16)
        var run = LoomCoreTextBackend.Label.Span("ep", font: font)
        run.underline = true
        let styled = LoomCoreTextBackend.Label(spans: [.init("R", font: font), run, .init("ly", font: font)])
        let reply = LoomCoreTextBackend.Label("Reply", font: font, color: .black)
        for scale in [1, 2] {
            func picture(_ label: LoomCoreTextBackend.Label, _ color: UInt32) throws -> LoomPixelImage {
                var theme = LoomTheme.light
                theme.colors["captionInk"] = LoomTheme.rgb(color)
                ink.prepare(state: [:], size: size, theme: theme, images: [:], labels: ["caption": label])
                return try XCTUnwrap(ink.renderedImage(scale: CGFloat(scale)))
            }
            let send = try picture(.init("Send", font: font), 0xff0000)
            let red = try picture(reply, 0xff0000)
            let green = try picture(reply, 0x00ff00)
            let underlined = try picture(styled, 0xff0000)
            XCTAssertFalse(send.pixels == red.pixels)
            XCTAssertFalse(red.pixels == green.pixels)
            XCTAssertFalse(underlined.pixels == red.pixels)
            let inked = stride(from: 0, to: red.pixels.count, by: 4).filter { red.pixels[$0 + 3] > 0 }
            XCTAssertFalse(inked.isEmpty)
            XCTAssertTrue(inked.allSatisfy { red.pixels[$0 + 2] > 0 && green.pixels[$0 + 1] > 0 })
            XCTAssertTrue(inked.allSatisfy { $0 % red.bytesPerRow >= 6 * scale * 4 && $0 / red.bytesPerRow >= 10 * scale })
        }
    }

    func testContextPaintDrawsTheSameLabelInAPartialRegion() throws {
        let ink = try ink(#"Text("").frame(width: 40, height: 20).id("caption")"#)
        let label = LoomCoreTextBackend.Label("Send", font: .systemFont(ofSize: 14))
        ink.prepare(state: [:], size: ink.size, theme: .light, images: [:], labels: ["caption": label])
        let region = CGRect(x: 4, y: 2, width: 20, height: 14)
        let backend = try XCTUnwrap(LoomPictureBackends.current as? LoomContextPictureBackend)
        let tile = try XCTUnwrap(backend.image(of: ink.scene, region: region, scale: 2))
        let full = try XCTUnwrap(ink.renderedImage(scale: 2))
        XCTAssertEqual([tile.width, tile.height], [40, 28])
        XCTAssertTrue(tile.pixels.contains(255))
        for y in 0 ..< tile.height {
            let start = (y + 4) * full.bytesPerRow + 8 * 4
            XCTAssertTrue(tile.pixels[y * tile.bytesPerRow ..< (y + 1) * tile.bytesPerRow].elementsEqual(full.pixels[start ..< start + tile.bytesPerRow]))
        }
    }

    func testLabelRunsKeepTheirPositionWithPaddingAndOnAnotherThread() throws {
        @Sendable func picture(_ padding: Int) throws -> LoomPixelImage {
            let size = CGSize(width: 120, height: 48)
            let ink = try self.ink("""
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Text("").padding(\(padding)).frame(width: 100, height: 30).id("caption").offset(x: 4, y: 2)
                }.frame(width: 110, height: 36).offset(x: 6, y: 8)
            }.frame(width: 120, height: 48)
            """, size)
            let font = LoomFont.systemFont(ofSize: 16)
            var end = LoomCoreTextBackend.Label.Span("x", font: font)
            end.underline = true
            let label = LoomCoreTextBackend.Label(spans: [.init("WWWW", font: font), end])
            ink.prepare(state: [:], size: size, theme: .light, images: [:], labels: ["caption": label])
            return try XCTUnwrap(ink.renderedImage(scale: 2))
        }
        let expected = try picture(0)
        XCTAssertTrue(expected.pixels.contains(255))
        XCTAssertTrue(try picture(5).pixels == expected.pixels)
        let done = expectation(description: "drawn off main")
        Thread.detachNewThread {
            let other = try? picture(0)
            XCTAssertTrue(other?.pixels == expected.pixels)
            done.fulfill()
        }
        wait(for: [done], timeout: 20)
    }

    func testOnlyAMatchingLabelReplacesTheDocumentText() throws {
        let ink = try ink("Text(\"Go\").frame(width: 40, height: 20).id(\"title\")")
        let fallback = try XCTUnwrap(ink.attachmentImage())
        let size = fallback.size
        ink.prepare(state: [:], size: size, theme: .light, fonts: [:], labels: ["title": .empty])
        let empty = try XCTUnwrap(ink.attachmentImage())
        ink.prepare(state: [:], size: size, theme: .light, fonts: [:], labels: ["other": .empty])
        let expected = try XCTUnwrap(fallback.cgImage)
        XCTAssertTrue(ink.attachmentImage()?.cgImage?.pixels == expected.pixels)
        ink.prepare(state: [:], size: size, theme: .light)
        XCTAssertTrue(ink.attachmentImage()?.cgImage?.pixels == expected.pixels)
        XCTAssertTrue(expected.pixels.contains(255))
        XCTAssertTrue(try XCTUnwrap(empty.cgImage).pixels.allSatisfy { $0 == 0 })
    }

    func testADocumentPictureReadsBothParticleSources() throws {
        let page = try ink("""
        HStack(spacing: 0) {
            Particles(birthRate: 1, lifetime: 2, size: 8, color: "#ff0000").frame(width: 20, height: 20)
            Rect().fill("#0000ff").frame(width: 20, height: 20).particles(birthRate: 1, lifetime: 2, size: 8, color: "#00ff00")
        }
        """)
        let image = try XCTUnwrap(page.renderedImage(scale: 2))
        XCTAssertEqual(pixel(image, 20, 20), [0, 0, 255, 255])
        XCTAssertEqual(pixel(image, 60, 20), [0, 255, 0, 255])
        XCTAssertEqual(pixel(image, 42, 2), [255, 0, 0, 255])
        XCTAssertEqual(pixel(image, 2, 2), [0, 0, 0, 0])
    }

    func testADocumentBecomesAPicture() throws {
        let stamp = try XCTUnwrap(LoomPixelImage.made(width: 2, height: 2, bytesPerRow: 8, pixels: (0 ..< 4).flatMap { _ in [255, 0, 0, 255] as [UInt8] }))
        let source = "ZStack(alignment: .topLeading) { Rect().fill(\"#ff0000\").frame(width: 20, height: 20); Path(\"M0 0h1v1h-1zM20 0h20v10h-20zM39 19h1v1h-1z\").fill(\"#00ff00\").frame(width: 40, height: 20); Image(\"stamp\").frame(width: 10, height: 10).offset(x: 30, y: 10) }.frame(width: 40, height: 20)"
        let image = try XCTUnwrap(ink(source, images: ["stamp": stamp]).renderedImage(scale: 2))
        XCTAssertEqual([image.width, image.height], [80, 40])
        XCTAssertEqual(pixel(image, 20, 20), [0, 0, 255, 255])
        XCTAssertEqual(pixel(image, 60, 10), [0, 255, 0, 255])
        XCTAssertEqual(pixel(image, 70, 30), [255, 0, 0, 255])
        XCTAssertEqual(pixel(image, 50, 30), [0, 0, 0, 0])
    }

    func testALargePictureKeepsWhatIsDrawnWithACuttingBlend() throws {
        let line = "for i in [1] { Path(\"M0 5L40 5\").contentMode(\"original\").border(\"#ff0000\", width: 4).frame(width: 40, height: 20).blend(\"copy\") }"
        for scale in [1, 100] {
            let image = try XCTUnwrap(ink("ZStack(alignment: .topLeading) { \(line) }.frame(width: 40, height: 20)").renderedImage(scale: CGFloat(scale)))
            XCTAssertEqual(pixel(image, 20 * scale, 5 * scale), [0, 0, 255, 255])
            XCTAssertEqual(pixel(image, 20 * scale, 15 * scale), [0, 0, 0, 0])
        }
    }

    func testAPictureIsTheSameFromAnotherThreadAndDrawnOverAnEarlierOne() throws {
        let words = "Text(\"Ag\").fontSize(12).color(\"#0000ff\").frame(width: 40, height: 20)"
        let first = try XCTUnwrap(ink(words).renderedImage(scale: 2))
        XCTAssertTrue(first.pixels.contains(255))
        let done = expectation(description: "drawn"), body = words
        var other: LoomPixelImage?
        Thread.detachNewThread {
            other = (try? self.ink(body))?.renderedImage(scale: 2)
            done.fulfill()
        }
        wait(for: [done], timeout: 20)
        XCTAssertEqual(other?.pixels.filter { $0 > 0 }.count, first.pixels.filter { $0 > 0 }.count)
        XCTAssertTrue(other?.pixels == first.pixels)
        let paper = try XCTUnwrap(ink("Rect().fill(\"#ffffff\").frame(width: 40, height: 20)").renderedImage(scale: 2))
        let both = try XCTUnwrap(ink(words).renderedImage(scale: 2, over: paper))
        XCTAssertEqual(pixel(both, 0, 0), [255, 255, 255, 255])
        XCTAssertNotEqual(both.pixels, paper.pixels)
        XCTAssertNil(try ink(words).renderedImage(scale: 1, over: paper))
    }
}
