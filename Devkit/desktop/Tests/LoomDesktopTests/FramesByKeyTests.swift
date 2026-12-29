#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

private final class Frames: LoomFrameSource {
    var log: [String] = []
    var count = 1

    func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) {
        log.append("open \(key)")
        reply(key == "gone" ? nil : LoomFrameInfo(width: 20, height: 20, frames: count, rate: 30))
    }

    func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
        log.append("\(first)+\(count) \(width)x\(height)")
        let row = width * 4 + 8
        reply(LoomFrameBytes(rowBytes: row, data: (0..<row * height * count).map { $0 % 4 == 2 || $0 % 4 == 3 ? 255 : 0 }))
    }

    func close(_ key: String) { log.append("close \(key)") }
}

final class FramesByKeyTests: DesktopStageTestCase {
    private static let size = CGSize(width: 40, height: 40)
    private let source = Frames()
    private var time = 0.0

    override func setUp() {
        super.setUp()
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        LoomFrames.source = source
    }

    override func tearDown() {
        LoomFrames.source = nil
        super.tearDown()
    }

    private func view(_ body: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("state shown = true\nstate back = \"#000000\"\n" + body), frame: CGRect(origin: .zero, size: Self.size), trust: .app)
        view.backgroundToken = "clear"
        return view
    }

    private func draw(_ screen: Screen) {
        for _ in 0..<3 {
            time += 0.01
            screen.frame(Self.size, scale: 1, time: time)
            screen.sendMediaEvents()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        }
    }

    private func pixels(_ screen: Screen) throws -> [UInt8] {
        let picture = try captureData(Self.size, 1, frame: { scale in
            self.time += 0.01
            screen.frame(Self.size, scale: scale, time: self.time)
        }) { step in
            screen.sendMediaEvents()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            return step < 4
        }
        return try capturedPixels(picture, byteCount: Int(Self.size.width * Self.size.height) * 4) { read in _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() } }
    }

    private func middle(_ pixels: [UInt8]) -> [UInt8] {
        let at = (20 * Int(Self.size.width) + 20) * 4
        return Array(pixels[at..<at + 4])
    }

    func testARustPageShowsThePictureOfAKeyFromItsSource() throws {
        let view = try view("ZStack { if shown { Media(\"frames:a:loop\").frame(width: 20, height: 20) } }.fillWidth().fillHeight().background(back)")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
        XCTAssertEqual(source.log, ["open a", "0+1 20x20"])
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 255, 255])
        view.runtime.set("shown", .bool(false))
        draw(screen)
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 0, 255])
        XCTAssertFalse(source.log.contains("close a"))
        Thread.sleep(forTimeInterval: 2.1)
        view.runtime.set("back", .string("#010101"))
        _ = try pixels(screen)
        XCTAssertTrue(source.log.contains("close a"), "\(source.log)")
        XCTAssertEqual(source.log.filter { $0 == "open a" }.count, 1)
    }

    func testAPictureMovesInAWindowThatNeverBecomesKey() throws {
        source.count = 60
        func asked(_ key: String, takesKey: Bool) throws -> String? {
            let view = try view("Media(\"frames:\(key):loop\").frame(width: 20, height: 20)")
            let window = LoomPresentedWindow(size: Self.size)
            window._canBecomeKey = takesKey
            window.root.addSubview(view)
            source.log = []
            draw(try XCTUnwrap(view.surface as? Screen))
            return source.log.first { $0.contains("+") }
        }
        XCTAssertEqual(try asked("still", takesKey: true), "0+1 40x40")
        XCTAssertEqual(try asked("menu", takesKey: false), "0+4 40x40")
    }

    func testAKeyWaitsForTheSource() throws {
        LoomFrames.source = nil
        let view = try view("Media(\"frames:late:loop\").frame(width: 20, height: 20)")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        LoomFrames.source = source
        draw(screen)
        XCTAssertTrue(source.log.contains("open late"), "\(source.log)")
    }

    func testFiveHundredEqualPicturesAreOneOpenAndOneBatch() throws {
        let view = try view("ZStack { for i in range(500) key i { Media(\"frames:b:loop\").frame(width: 20, height: 20) } }.fillWidth().fillHeight()")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        XCTAssertEqual(source.log.filter { !$0.hasPrefix("close") }, ["open b", "0+1 20x20"])
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 255, 255])
    }

    func testAPictureIsClippedAndScrolledAsARectInItsPlaceIs() throws {
        func take(_ child: String) throws -> [[UInt8]] {
            let view = try view("ScrollView { VStack(spacing: 0) { Spacer().frame(height: 10); \(child).frame(width: 20, height: 20); Spacer().frame(height: 60) } }.frame(width: 30, height: 24).background(\"#000000\")")
            let screen = try XCTUnwrap(view.surface as? Screen)
            draw(screen)
            var all = [try pixels(screen)]
            for distance in [-17.0, -40.0] {
                _ = screen.scroll(CGPoint(x: 20, y: 20), dx: 0, dy: distance, precise: true)
                draw(screen)
                all.append(try pixels(screen))
            }
            XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
            return all
        }
        let picture = try take("Media(\"frames:c:loop\")"), rect = try take("Rect().fill(\"#ff0000\")")
        XCTAssertEqual(Set(rect).count, rect.count)
        for (step, (a, b)) in zip(picture, rect).enumerated() { XCTAssertTrue(a == b, "scroll \(step)") }
    }
}
#endif
