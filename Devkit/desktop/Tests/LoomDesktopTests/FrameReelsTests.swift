#if os(Linux) || os(Windows)
import LoomCore
@testable import LoomUI
import XCTest

final class FrameReelsTests: XCTestCase {
    private final class Numbered: LoomFrameSource {
        var log: [String] = []

        func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) {
            log.append("open \(key)")
            reply(key == "gone" ? nil : LoomFrameInfo(width: 512, height: 512, frames: 180, rate: 30, tintable: true))
        }

        func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
            log.append("\(first)+\(count)")
            let data = (0..<count).flatMap { number in [UInt8](repeating: UInt8(first + number * step), count: width * height * 4) }
            reply(LoomFrameBytes(rowBytes: width * 4, data: data))
        }

        func close(_ key: String) { log.append("close \(key)") }
    }

    private let source = Numbered()
    private let reels = LoomReels<Int> { frames, width, height, count in (0..<count).map { Int(frames.data[$0 * width * height * 4]) } }

    override func setUp() { LoomFrames.source = source }

    override func tearDown() { LoomFrames.source = nil }

    private func settled(_ element: UInt64, _ name: String, side: Int, isShown: Bool = true) -> LoomReels<Int>.Shown {
        var events: [Value] = []
        for _ in 0..<600 {
            var shown = reels.show(element, name: name, width: side, height: side, isShown: isShown, isReduced: false)
            events += shown.events
            if !shown.pictures.isEmpty || events.contains(LoomMediaPlaybackEvent.failed()) {
                shown.events = events
                return shown
            }
            reels.pump()
            _ = RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
        }
        XCTFail("nothing arrived for \(name): \(source.log)")
        return .init()
    }

    func testALoopArrivesWholeWithItsPicturesInOrder() {
        let element = reels.element()
        let shown = settled(element, "frames:whole:loop", side: 8)
        XCTAssertEqual(shown.pictures, Array(0..<180))
        XCTAssertEqual([shown.piece, shown.passes, shown.length], [0, 0, 180])
        XCTAssertEqual(shown.events, [LoomMediaPlaybackEvent.loaded(frames: 180)])
        reels.forget(element)
    }

    func testARangeTooLargeArrivesAsTwoPieces() {
        let element = reels.element()
        let shown = settled(element, "frames:large:loop", side: 512)
        XCTAssertEqual(shown.pictures, Array(0..<16))
        XCTAssertEqual([shown.piece, shown.number, shown.length], [8, 0, 180])
        XCTAssertLessThanOrEqual(reels.held, 64)
        reels.forget(element)
    }

    func testAColourIsMadeOnceAndTheNextCallHasIt() {
        let element = reels.element()
        let shown = settled(element, "frames:tinted:loop:tint:from=0:to=3", side: 8)
        var made = 0
        XCTAssertNil(reels.coloured(shown, "red") { made += 1; return $0 + 1000 })
        for _ in 0..<200 where reels.coloured(shown, "red", { $0 }) == nil {
            _ = RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
        }
        XCTAssertEqual(reels.coloured(shown, "red") { $0 }, [1000, 1001, 1002, 1003])
        XCTAssertEqual(made, 4)
        reels.forget(element)
    }

    func testOnlyCurrentTintsOfSharedPicturesStay() {
        let a = reels.element(), b = reels.element()
        defer { reels.forget(a); reels.forget(b) }
        let name = "frames:shared:loop:tint:from=0:to=3"
        let first = settled(a, name, side: 8), second = settled(b, name, side: 8)
        func painted(_ shown: LoomReels<Int>.Shown, _ tint: Int) -> [Int]? {
            for _ in 0..<200 {
                if let ready = reels.coloured(shown, String(tint), { $0 + tint }) { return ready }
                _ = RunLoop.main.run(mode: .default, before: Date(timeIntervalSinceNow: 0.002))
            }
            return nil
        }
        XCTAssertEqual(painted(first, 1), [1, 2, 3, 4])
        XCTAssertEqual(painted(second, 2), [2, 3, 4, 5])
        for tint in 3...100 {
            _ = reels.coloured(first, String(tint)) { $0 + tint }
        }
        XCTAssertEqual(painted(first, 100), [100, 101, 102, 103])
        XCTAssertEqual(painted(second, 2), [2, 3, 4, 5])
        XCTAssertEqual(reels.tintedCount, 8)
        XCTAssertEqual(painted(first, 2), [2, 3, 4, 5])
        XCTAssertEqual(reels.tintedCount, 4)
    }

    func testAKeyThatCannotBeOpenedIsTold() {
        let element = reels.element()
        XCTAssertEqual(settled(element, "frames:gone:loop", side: 8).events, [LoomMediaPlaybackEvent.failed()])
        reels.forget(element)
    }
}
#endif
