@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore
import XCTest

final class VoiceBlobTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 100, height: 100) }

    private func wakes(_ body: String, at times: [Double], reduceMotion: Bool = false) throws -> [Double?] {
        let stage = try PaintStage("VStack(spacing: 0) { \(body) }", size, paper: .clear, trust: .app, visibleRowsOnly: true)
        stage.painter.reducesMotion = reduceMotion
        return times.map { stage.frame($0) }
    }

    private func blob(_ arguments: String) -> String { "VoiceBlob(\(arguments)).frame(width: 100, height: 100)" }

    func testAVisibleSpeakingBlobAsksForTheNextFrame() throws {
        XCTAssertEqual(try wakes(blob("level: 0.5, animated: true"), at: [0, 1, 60]), [VoiceBlob.frame, VoiceBlob.frame, VoiceBlob.frame])
    }

    func testAnIdleBlobAsksForNoFrames() throws {
        XCTAssertEqual(try wakes(blob("level: 0.5, animated: false"), at: [0, 1]), [nil, nil])
    }

    func testASettledCircleAsksForNoFrames() throws {
        XCTAssertEqual(try wakes(blob("level: 1, animated: true, blobs: [[0.5, 1], [0, 0], [0, 0]]"), at: [0, 0.5, 3]), [VoiceBlob.frame, VoiceBlob.frame, nil])
    }

    func testABlobOutsideTheWindowAsksForNoFrames() throws {
        let below = "Rect().frame(width: 100, height: 110); " + blob("level: 0.5, animated: true")
        XCTAssertEqual(try wakes("ScrollView { \(below) }.frame(width: 100, height: 100)", at: [0, 1]), [nil, nil])
        XCTAssertEqual(try wakes(blob("level: 0.5, animated: true") + ".hidden(true)", at: [0, 1]), [nil, nil])
    }

    func testReducedMotionAsksForNoFrames() throws {
        XCTAssertEqual(try wakes(blob("level: 0.5, animated: true"), at: [0, 1], reduceMotion: true), [nil, nil])
    }

    private func shot(_ body: String, wait: Double = 1, state: [String: Value] = [:]) throws -> Data {
        let screen = try make(body, state)
        return try pictureData(screen, ["--wait", String(wait)])
    }

    func testTheDocumentsReducedMotionHoldsTheBlobStill() throws {
        let body = blob("level: 0.5, animated: true") + ".opacity(env.reduceMotion ? 1 : 0.9)", still: [String: Value] = ["env.reduceMotion": .bool(true)]
        XCTAssertEqual(try shot(body, wait: 1, state: still), try shot(body, wait: 2, state: still))
        XCTAssertNotEqual(try shot(body, wait: 1), try shot(body, wait: 2))
    }

    func testTheBlobIsDrawnInItsColor() throws {
        let empty = try shot(blob("level: 1, animated: false"))
        let red = try shot(blob("level: 1, animated: true") + ".color(\"#ff0000\")")
        XCTAssertNotEqual(red, empty)
        XCTAssertNotEqual(red, try shot(blob("level: 1, animated: true") + ".color(\"#0000ff\")"))
    }

    func testSilentWavesAndFixedCirclesDoNotScheduleFrames() throws {
        let silent = blob("level: 0, animated: true, blobs: [[0, 0], [0, 1], [0, 1]]")
        let fixed = blob("level: 1, animated: true, blobs: [[0.5, 0.5], [0, 0], [0, 0]]")
        XCTAssertEqual(try wakes(silent, at: [0, 1, 60]), [nil, nil, nil])
        XCTAssertEqual(try wakes(fixed, at: [0, 0.5, 3]), [nil, nil, nil])
        XCTAssertEqual(try wakes(blob("level: 0, animated: true"), at: [0, 1]), [VoiceBlob.frame, VoiceBlob.frame])
    }
}
