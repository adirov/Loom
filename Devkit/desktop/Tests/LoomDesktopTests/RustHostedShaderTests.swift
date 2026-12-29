#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedShaderTests: WindowStageTestCase {
    override var size: CGSize { CGSize(width: 96, height: 64) }

    override func setUp() {
        super.setUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
    }

    private func redSnapshot() throws -> LoomPixelImage {
        let red: [UInt8] = [220, 30, 20, 255]
        let pixels = (0 ..< 96 * 64).flatMap { _ in red }
        return try XCTUnwrap(LoomPixelImage.of(rgba: pixels, width: 96, height: 64))
    }

    private func dissolve(rust: Bool) throws -> [TestPNG.Picture] {
        RustHostedPage.isOn = rust
        let document = try LoomCompiler.compile("""
        meta structuralAnimation = 0
        state since = 0.0
        state covered = true
        on start(at) {
            since = at
            covered = false
            after(0.38 + 0.6) { emit("finished") }
        }
        ZStack(alignment: .topLeading) {
            Image("snapshot").frame(width: 96, height: 64)
                .layerEffect("scatter", [2, 0, 480000], [0.38, 0.16, 0.18, 9], [-1, 0],
                             [125, 0.35, -0.3, -0.45], [-1500, -870, 0.8, 3.9], [0.32, 0.6, 0.3, 0],
                             [1.5, 0.25, 0.22, 0.35], [0.96, 0.09],
                             animated: true, clock: ["since": since > 0 ? since : 1000000000000.0])
                .id("effect")
            Image("snapshot").frame(width: 96, height: 64).opacity(covered ? 1 : 0).id("still")
        }.frame(width: 96, height: 64).background("#ffffff")
        """)
        // Separate captures can invalidate the snapshot ID held by DesktopStage.
        // Images.beginFrame reloads theme pictures when the image session changes.
        let snapshot = try redSnapshot()
        var theme = LoomTheme.light
        theme.imageScale = 1
        theme.images = { $0 == "snapshot" ? snapshot : nil }
        let host = LoomLayerHost(document: document, theme: theme, size: size, trust: .app, rendersInitially: false)
        let screen = try XCTUnwrap(host.view.surface as? Screen)
        var time = 0.125, events: [String] = []
        screen.clock.uptime = { 5000 + time }
        host.onEmit = { name, _ in events.append(name) }
        host.updateNow()
        XCTAssertEqual(host.shownShaderFrames(id: "effect"), 0)

        func shot(_ wait: Double, frames: Int) throws -> TestPNG.Picture {
            time += wait
            let data = try captureData(size, frame: { screen.frame(self.size, scale: $0, time: time) })
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            XCTAssertEqual(host.shownShaderFrames(id: "effect"), frames, "rust=\(rust) time=\(time)")
            XCTAssertEqual(host.shownShaderFrames(id: "still"), 0)
            return try XCTUnwrap(TestPNG.decode(data))
        }

        let held = try shot(0, frames: 1)
        time += 0.0625
        XCTAssertEqual(host.shownShaderFrames(id: "effect"), 1)
        XCTAssertTrue(host.handle("start", [.double(screen.clock.media)]))
        host.updateNow()
        XCTAssertEqual(host.shownShaderFrames(id: "effect"), 1)
        let uncovered = try shot(0, frames: 2)
        let moving = try shot(0.25, frames: 3)
        if rust { XCTAssertEqual(screen.hostedPage?.isMoving, true) }
        let last = try shot(0.6875, frames: 4)
        XCTAssertTrue(events.isEmpty)
        let ended = try shot(0.0625, frames: 5)
        if rust { XCTAssertEqual(screen.hostedPage?.isMoving, false) }
        XCTAssertEqual(events, ["finished"])
        return [held, uncovered, moving, last, ended]
    }

    func testTheFirstCoveredFrameStartsTheThemeDissolveAndItFinishes() throws {
        let swift = try dissolve(rust: false), rust = try dissolve(rust: true)
        for (at, pair) in zip(swift, rust).enumerated() {
            let most = zip(pair.0.rgba, pair.1.rgba).map { abs(Int($0) - Int($1)) }.max() ?? 255
            XCTAssertLessThanOrEqual(most, 3, "picture \(at)")
        }
        func white(_ picture: TestPNG.Picture) -> Int {
            stride(from: 1, to: picture.rgba.count, by: 4).filter { picture.rgba[$0] > 250 }.count
        }
        XCTAssertTrue(swift[0].rgb(48, 32) == (220, 30, 20))
        XCTAssertEqual(white(swift[0]), 0)
        XCTAssertTrue(swift[0].rgba == swift[1].rgba)
        let moving = white(swift[2]), ended = white(swift[4])
        XCTAssertGreaterThan(moving, 0)
        XCTAssertLessThan(moving, ended)
        XCTAssertEqual(ended, Int(size.width * size.height))
    }

    func testRustCountsTheHostedSnapshotOnlyWhenTheEffectHasContent() throws {
        let document = try LoomCompiler.compile("""
        meta structuralAnimation = 0
        state picture = "snapshot"
        Image(picture).frame(width: 96, height: 64)
            .layerEffect("scatter", [2], [0.5], animated: true, clock: ["since": 1000000000000.0])
            .id("effect")
        """)
        let images = LoomSnapshotImages()
        images.set(try redSnapshot(), for: "snapshot")
        let host = LoomLayerHost(document: document, size: size, images: images, trust: .app)
        let screen = try XCTUnwrap(host.view.surface as? Screen)
        screen.clock.uptime = { 0 }
        var frames: [Int] = []
        let data = try captureData(size, frame: { scale in
            screen.frame(self.size, scale: scale, time: 1 + Double(frames.count) / 60)
        }, step: { at in
            XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
            frames.append(host.shownShaderFrames(id: "effect"))
            if at < 2 {
                host.set("picture", .string(at == 0 ? "" : "snapshot"))
                host.updateNow()
            }
            return at < 3
        })
        XCTAssertEqual(frames, [1, 1, 2, 3])
        let shown = try XCTUnwrap(TestPNG.decode(data))
        XCTAssertTrue(shown.rgb(48, 32) == (220, 30, 20))
    }

    private func counts(rust: Bool) throws -> [[Int]] {
        RustHostedPage.isOn = rust
        let document = try LoomCompiler.compile("""
        state on = true
        state hidden = false
        HStack(spacing: 0) {
            for i in [7, 42] key i {
                Rect().fill("#c02020").frame(width: 32, height: 32)
                    .layerEffect(i == 7 || on ? "scatter" : null, [4], [0.5], [1, 0], [40], null, [0.2, 0.3],
                                 animated: true, clock: ["name": "shared", "speed": 0])
                    .opacity(i == 42 && hidden ? 0 : 1).id("tile" + str(i))
            }
            Rect().fill("#208040").frame(width: 32, height: 32).layerEffect("grayscale", [1]).id("static")
        }
        """)
        let host = LoomLayerHost(document: document, size: size, trust: .app)
        let screen = try XCTUnwrap(host.view.surface as? Screen)
        screen.clock.uptime = { 0 }
        var frames: [[Int]] = []
        _ = try captureData(size, frame: { screen.frame(self.size, scale: $0, time: 1 + Double(frames.count) / 60) }, step: { at in
            XCTAssertEqual(screen.drawsRustPage, rust, screen.fallbackReason ?? "")
            frames.append(["tile7", "tile42", "static", "missing"].map { host.shownShaderFrames(id: $0) })
            if (1...4).contains(at) {
                if at <= 2 { host.set("hidden", .bool(at == 1)) }
                else { host.set("on", .bool(at == 4)) }
                host.updateNow()
            }
            return at < 5
        })
        return frames
    }

    func testReusingAPictureCountsEachEffectAndRemovingOneResetsOnlyItsCount() throws {
        let swift = try counts(rust: false)
        XCTAssertEqual(swift, [[1, 1, 0, 0], [2, 2, 0, 0], [3, 2, 0, 0], [4, 3, 0, 0], [5, 0, 0, 0], [6, 1, 0, 0]])
        XCTAssertEqual(try counts(rust: true), swift)
    }
}
#endif
