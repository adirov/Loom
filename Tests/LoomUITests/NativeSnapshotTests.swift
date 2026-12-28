import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class SnapshotMedia: LoomNativeSnapshotControl {
    let view = NSView()
    var snapshots: [LoomElementSnapshot?] = []
    init() { view.wantsLayer = true }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    func snapshotChanged(_ snapshot: LoomElementSnapshot?) { snapshots.append(snapshot) }
}

final class NativeSnapshotTests: XCTestCase {
    func testDetachedSnapshotSamplesElapsedKeyframesWithoutAnotherUpdate() throws {
        let doc = try LoomCompiler.compile(##"Rect().fill("#ff0000").frame(width: 20, height: 20).keyframes(width: [2, 20], opacity: [0, 1], duration: 1)"##)
        let view = LoomView(document: doc, frame: CGRect(x: 0, y: 0, width: 20, height: 20), trust: .app)
        view.rustPage?.clock = { Date().timeIntervalSince1970 + 2 }
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), 16, 10), [255, 0, 0, 255])
        XCTAssertEqual(view.frameClock?.subscriberCount ?? 0, 0)
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> [UInt8] {
        let i = (y * image.width + x) * 4, out = bytes(image)
        return Array(out[i..<(i + 4)])
    }

    func testDetachedSnapshotIncludesTheLastPageUpdate() throws {
        let view = LoomView(document: try LoomCompiler.compile("state ink = \"#ff0000\"\nRect().fill(ink).frame(width: 20, height: 20)"), frame: CGRect(x: 0, y: 0, width: 20, height: 20), trust: .app)
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), 10, 10), [255, 0, 0, 255])
        view.set("ink", "#0000ff"); view.updateNow()
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), 10, 10), [0, 0, 255, 255])
    }

    func testCompilerKeepsSnapshotSourcesAsLayers() throws {
        let document = try LoomCompiler.compile("""
        HStack {
            VStack { Text("1") }.id("amount")
            Media("diamond").snapshotSource(["amount"], padding: 2).frame(width: 40, height: 40)
        }
        """, trust: .app)
        XCTAssertNotNil(document.meta["shaderTextureLayers"])
        XCTAssertThrowsError(try LoomCompiler.compile("Media(\"d\").snapshotSource(padding: 2)", trust: .app))
    }

    @MainActor func testMediaReceivesSnapshotOfNamedElementsAndRefreshesWhenTheyChange() throws {
        let document = try LoomCompiler.compile("""
        state color = "#FF0000"
        state shown = true
        ZStack(alignment: .topLeading) {
            Rect().fill(color).frame(width: 20, height: 10).offset(x: 30, y: 40).id("swatch")
            if shown {
                Media("diamond").snapshotSource(["swatch"], padding: 2).frame(width: 100, height: 100).offset(x: 10, y: 10)
            } else {
                Media("diamond").frame(width: 100, height: 100).offset(x: 10, y: 10)
            }
        }
        """, trust: .app)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 200, height: 200), trust: .app), control = SnapshotMedia()
        view.media = { _, _ in control }
        let window = makeWindow(view, deferred: true)
        defer { window.close() }
        func update() {
            view.updateNow()
            for _ in 0..<4 { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        }
        update()
        let first = try XCTUnwrap(control.snapshots.last ?? nil)
        XCTAssertEqual(first.rect.origin.x, 18, accuracy: 0.5)
        XCTAssertEqual(first.rect.origin.y, 28, accuracy: 0.5)
        XCTAssertEqual(first.rect.width, 24, accuracy: 0.5)
        XCTAssertEqual(first.rect.height, 14, accuracy: 0.5)
        let image = try XCTUnwrap(first.image)
        XCTAssertEqual(image.width, Int(24 * first.scale))
        let centre = pixel(image, image.width / 2, image.height / 2)
        XCTAssertGreaterThan(centre[0], 200)
        XCTAssertLessThan(centre[2], 40)
        XCTAssertEqual(pixel(image, 0, 0)[3], 0, "padding is transparent")
        let count = control.snapshots.count
        update()
        XCTAssertEqual(control.snapshots.count, count, "an unchanged source is not captured again")
        view.runtime.set("color", .string("#0000FF"))
        update()
        let blue = try XCTUnwrap(control.snapshots.last??.image)
        let p = pixel(blue, blue.width / 2, blue.height / 2)
        XCTAssertGreaterThan(p[2], 200)
        XCTAssertLessThan(p[0], 40)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testTextSourceIsCapturedOnTheManualClockAndFollowsItsText() throws {
        let document = try LoomCompiler.compile("""
        state amount = "1"
        HStack(spacing: 10) {
            Text(amount).font(size: 22, weight: "bold").foreground("#FFFFFF").id("integral")
            Media("diamond").snapshotSource(["integral"], padding: 2).frame(width: 60, height: 60)
        }.background("#000000")
        """, trust: .app)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 240, height: 80), trust: .app, rendersInitially: false), control = SnapshotMedia()
        view.media = { _, _ in control }
        let window = makeWindow(frame: view.frame, style: [.titled])
        view.adoptBacking(of: window)
        window.contentView = view
        defer { window.close() }
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        clock.advance()
        let one = try XCTUnwrap(control.snapshots.last ?? nil), oneImage = try XCTUnwrap(one.image)
        func lit(_ image: CGImage) -> Int {
            let out = bytes(image)
            return stride(from: 3, to: out.count, by: 4).filter { out[$0] > 128 }.count
        }
        XCTAssertGreaterThan(lit(oneImage), 10, "the glyph is drawn in the first frame's capture")
        view.runtime.set("amount", .string("1,250"))
        clock.advance()
        let wide = try XCTUnwrap(control.snapshots.last ?? nil)
        XCTAssertGreaterThan(wide.rect.width, one.rect.width + 20, "a longer amount widens the captured rect")
        XCTAssertGreaterThan(lit(try XCTUnwrap(wide.image)), lit(oneImage) * 2)
    }
    #endif
}
