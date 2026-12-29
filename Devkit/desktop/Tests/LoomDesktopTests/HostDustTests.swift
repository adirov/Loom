import CLoomHost
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class HostDustTests: LayerWindowTestCase {
    private let dust = SpoilerDust.make()
    private let word = CGRect(x: 60, y: 40, width: 80, height: 20)

    override func setUp() {
        super.setUp()
        size = CGSize(width: 200, height: 100)
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
    }

    override func tearDown() {
        super.tearDown()
        LoomDustLayer.drawsSpecks = nil
        LoomHostMotion.now = { LoomHostClock.now }
    }

    private func cover(_ words: [CGRect]) {
        let area = words.reduce(Float(0)) { $0 + Float($1.width * $1.height) }
        SpoilerDust.update(dust, rect: CGRect(origin: .zero, size: size), color: .loomSRGB(red: 1, green: 0, blue: 0, alpha: 1), wordRects: words, birthRate: area * Float(SpoilerDustPlan.wordDensity))
    }

    private func show() throws {
        let page = LoomView(document: try LoomCompiler.compile("Media(\"dust\").frame(width: 200, height: 100)"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: .zero, size: size), trust: .app)
        page.backgroundToken = "clear"
        let artwork = LoomHostedArtwork(dust, playsMedia: false)
        page.hostedLayers = { $0.kind == .media ? artwork : nil }
        try show(page)
    }

    private func show(_ view: LoomHostView) throws {
        try openWindow("Dust", with: view)
        draw()
    }

    private func draw(after seconds: Double = 0.1) { stageFrames(size, step: seconds) }

    private func pixels() throws -> LoomPixelImage {
        let screen = try XCTUnwrap(stage.screen.canCapture(stage.screen.runtime.root) ? stage.screen : nil)
        let background = screen.paintsBackground
        defer { screen.paintsBackground = background }
        screen.paintsBackground = false
        var image: LoomPixelImage?
        _ = try paintedData(size) { [size] _ in
            image = PictureSheet.image(size, scale: 1, with: screen.painter) { screen.frame(size, scale: 1, time: screen.clock.advanced, on: $0) }
        }
        if RustHostedPage.rustOnly { XCTAssertTrue(screen.drawsRustPage) }
        return try XCTUnwrap(image)
    }

    private func ink(_ image: LoomPixelImage, in area: CGRect) -> Int {
        (0 ..< image.height).reduce(0) { sum, y in
            sum + (0 ..< image.width).filter { x in area.contains(CGPoint(x: x, y: y)) && image.pixels[y * image.bytesPerRow + x * 4 + 3] > 0 }.count
        }
    }

    private var asks: Bool { (stage.screen.drawsRustPage ? stage.screen : stage.screen.nested.values.first ?? stage.screen).painter.wake.map { $0 <= Dust.frame } == true }

    func testDustOfAHostedLayerMovesOnlyWhileItIsNotFrozen() throws {
        cover([word])
        try show()
        let first = try pixels()
        XCTAssertGreaterThan(ink(first, in: word), 300)
        XCTAssertEqual(ink(first, in: CGRect(origin: .zero, size: size)), ink(first, in: word.insetBy(dx: -11, dy: -11)))
        XCTAssertTrue(asks)
        draw()
        XCTAssertNotEqual(try pixels().pixels, first.pixels)

        SpoilerDust.freeze(dust, true)
        draw()
        let still = try pixels()
        XCTAssertFalse(asks)
        draw(after: 3)
        XCTAssertEqual(try pixels().pixels, still.pixels)

        SpoilerDust.freeze(dust, false)
        draw(after: 0)
        XCTAssertTrue(asks)
        draw()
        XCTAssertNotEqual(try pixels().pixels, still.pixels)
    }

    func testAHiddenOrUncoveredLayerAsksForNoFrames() throws {
        cover([word])
        try show()
        XCTAssertTrue(asks)
        dust.isHidden = true
        draw()
        XCTAssertFalse(asks)
        dust.isHidden = false
        draw()
        XCTAssertTrue(asks)
        cover([])
        draw()
        XCTAssertTrue(asks, "the last particles live for a second")
        draw(after: 1.1)
        XCTAssertFalse(asks)
        XCTAssertEqual(ink(try pixels(), in: CGRect(origin: .zero, size: size)), 0)
    }

    func testALayerWithoutWordsIsNotDrawn() throws {
        func drawn(onlyDust: Bool = false) throws -> Int {
            if stage.screen.drawsRustPage { return Int(loom_host_page_dust_count(try XCTUnwrap(stage.screen.hostedPage?.handle))) }
            return try XCTUnwrap(stage.screen.nested.values.first).painter.layers.values.flatMap(\.parts).filter { !onlyDust || $0.dust != nil }.count
        }
        cover([])
        try show()
        XCTAssertEqual(try drawn(), 0)
        XCTAssertEqual(ink(try pixels(), in: CGRect(origin: .zero, size: size)), 0)
        XCTAssertFalse(asks)
        cover([word])
        draw()
        XCTAssertEqual(try drawn(onlyDust: true), 1)
        XCTAssertTrue(asks)
    }

    func testANewWordLeavesTheParticlesOfTheOthers() throws {
        let other = CGRect(x: 4, y: 4, width: 40, height: 14)
        cover([word])
        SpoilerDust.freeze(dust, true)
        try show()
        let near = word.insetBy(dx: -11, dy: -11), before = try pixels()
        XCTAssertEqual(ink(before, in: other), 0)
        XCTAssertGreaterThan(ink(before, in: word), 300)
        cover([other, word])
        draw()
        let after = try pixels()
        XCTAssertGreaterThan(ink(after, in: other), 100)
        for y in Int(near.minY) ..< Int(near.maxY) {
            let row = y * before.bytesPerRow, part = row + Int(near.minX) * 4 ..< row + Int(near.maxX) * 4
            XCTAssertEqual(Array(before.pixels[part]), Array(after.pixels[part]), "\(y)")
        }
    }

    func testALayerOutsideADocumentMovesToo() throws {
        cover([word])
        try show(LoomLayerView(dust))
        let first = try pixels()
        XCTAssertGreaterThan(ink(first, in: word), 300)
        XCTAssertTrue(asks)
        draw()
        XCTAssertNotEqual(try pixels().pixels, first.pixels)
    }

    func testACaptureShowsTheDustOverTheWordOnly() throws {
        cover([CGRect(x: 60, y: 70, width: 80, height: 20)])
        SpoilerDust.freeze(dust, true)
        dust.contentsScale = 1
        let picture = try XCTUnwrap(dust.picture)
        XCTAssertEqual([picture.width, picture.height], [200, 100])
        XCTAssertEqual(ink(picture, in: CGRect(x: 0, y: 0, width: 200, height: 58)), 0)
        XCTAssertGreaterThan(ink(picture, in: CGRect(x: 60, y: 70, width: 80, height: 20)), 300)
        XCTAssertTrue(dust.picture === picture)
    }
}
