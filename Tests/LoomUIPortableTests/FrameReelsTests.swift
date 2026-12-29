#if !os(Android)
import Foundation
import XCTest
@testable import LoomUI

final class FrameReelsTests: XCTestCase {
    private final class Source: LoomFrameSource {
        let side: Int, total: Int
        init(side: Int, total: Int) { (self.side, self.total) = (side, total) }

        func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) {
            reply(LoomFrameInfo(width: side, height: side, frames: total, rate: 30))
        }

        func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
            let size = width * 4 * height
            var data = [UInt8](repeating: 0, count: size * count)
            for number in 0..<count {
                let index = first + number * step
                (data[number * size], data[number * size + 1]) = (UInt8(index & 255), UInt8(index >> 8))
            }
            reply(LoomFrameBytes(rowBytes: width * 4, data: data))
        }

        func close(_ key: String) {}
    }

    private func walk(_ name: String, side: Int, frames: Int, wanted: Int) -> [Int] {
        let source = Source(side: side, total: frames)
        LoomFrames.source = source
        defer { LoomFrames.source = nil }
        let reels = LoomReels<Int> { bytes, _, height, count in
            (0..<count).map { number in
                let at = number * bytes.rowBytes * height
                return Int(bytes.data[at]) | Int(bytes.data[at + 1]) << 8
            }
        }
        let element = reels.element()
        defer { reels.forget(element) }
        var seen: [Int] = [], number = 0, started = Date()
        while seen.count < wanted {
            if number > 0 { RunLoop.main.run(until: started.addingTimeInterval(Double(seen.count) / 30 + 1.0 / 60)) }
            var shown = reels.show(element, name: name, width: side, height: side, isShown: true, isReduced: false)
            let limit = Date().addingTimeInterval(10)
            while shown.pictures.isEmpty, Date() < limit {
                reels.pump()
                RunLoop.main.run(until: Date().addingTimeInterval(0.002))
                shown = reels.show(element, name: name, width: side, height: side, isShown: true, isReduced: false)
            }
            guard !shown.pictures.isEmpty, shown.seconds > 0 else {
                XCTFail("\(name) stands after \(seen.count) frames")
                return seen
            }
            if shown.piece == 0 { return (0..<wanted).map { shown.pictures[$0 % shown.pictures.count] } }
            if number == 0 { started = Date().addingTimeInterval(-shown.elapsed) }
            XCTAssertEqual(shown.number, number)
            seen += shown.pictures.prefix(shown.piece)
            reels.pump()
            number += 1
        }
        return Array(seen.prefix(wanted))
    }

    func testALoopLongerThanTheRoomOfTheHostPlaysEveryFrame() {
        XCTAssertEqual(walk("frames:long:loop", side: 8, frames: 1025, wanted: 1060), (0..<1060).map { $0 % 1025 })
    }

    func testALoopOfLargeFramesPlaysEveryFrame() {
        XCTAssertEqual(walk("frames:large:loop", side: 1280, frames: 6, wanted: 14), (0..<14).map { $0 % 6 })
    }
}
#endif
