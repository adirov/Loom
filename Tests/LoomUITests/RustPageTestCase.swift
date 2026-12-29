#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI
import LoomWireBytes
import XCTest

private let recordings = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/swift-drawing")

func swiftDrawing<T: Decodable>(_ key: String) throws -> T {
    try JSONDecoder().decode(T.self, from: Data(contentsOf: recordings.appendingPathComponent(key + ".json")))
}

func swiftPixels(_ key: String, count: Int) throws -> Data {
    let data = try Data(contentsOf: recordings.appendingPathComponent(key + ".zlib"))
    return try Data(XCTUnwrap(LoomInflater.zlib(Array(data), expected: count)))
}

extension XCTestCase {
    var drawingName: String { String(name.split { !$0.isLetter && !$0.isNumber && $0 != "_" }.last ?? "") }
}

class RustPageTestCase: VisibleWindowTestCase {
    private var sample = 0
    final class Hand {
        let view: LoomView
        fileprivate let points: [CGPoint]
        fileprivate(set) var seen: [(step: String, colors: [[Int]])] = []
        fileprivate var isDown = false

        fileprivate init(_ view: LoomView, _ points: [CGPoint]) { (self.view, self.points) = (view, points) }

        func frame(_ id: String) throws -> CGRect { view.absoluteFrame(try XCTUnwrap(view.element(id: id))) }

        func send(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, at time: Double = ProcessInfo.processInfo.systemUptime) throws {
            isDown = type == .leftMouseDown || isDown && type != .leftMouseUp
            LoomUITests.send(type, to: view, CGPoint(x: x, y: y), at: time)
            CATransaction.flush()
        }

        func stopTime() {
            view.layer?.speed = 0
            view.layer?.timeOffset = 100
        }

        func passTime(_ seconds: Double) { view.layer?.timeOffset += seconds }

        func showFrame() { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }

        func look(_ step: String, after seconds: Double = 0.45) throws {
            RunLoop.main.run(until: Date().addingTimeInterval(seconds))
            let image = try coreAnimationImage(of: XCTUnwrap(view.layer))
            seen.append((step, try points.map { point in
                let color = try XCTUnwrap(image.colorAt(x: Int(point.x), y: Int(point.y))?.usingColorSpace(.sRGB))
                return [color.redComponent, color.greenComponent, color.blueComponent].map { Int(($0 * 255).rounded()) }
            }))
        }
    }

    func playPage(_ source: String, size: CGSize, state: [String: Value] = [:], images: LoomImageSource? = nil, at points: [CGPoint] = [], rasterScale: CGFloat? = nil, _ play: (Hand) throws -> Void) throws -> Hand {
        let button = LoomView.primaryButtonDown
        defer { LoomView.primaryButtonDown = button }
        let view = try loomView(source, width: size.width, height: size.height, state: state, images: images, trust: .app, encoded: true)
        let window = makeWindow(view)
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        if let rasterScale { view.setDeveloperRasterScale(rasterScale) }
        view.updateNow()
        let hand = Hand(view, points)
        LoomView.primaryButtonDown = { hand.isDown }
        try hand.look("open", after: 0.2)
        XCTAssertEqual(view.rustPage?.isLive, true)
        try play(hand)
        XCTAssertEqual(view.rustPage?.isLive, true)
        return hand
    }

    @discardableResult
    func compareDrawing(_ source: String, size: CGSize, state: [String: Value] = [:], at points: [CGPoint], tolerance: Int = 6, spare: Int = 0, _ play: (Hand) throws -> Void) throws -> [String: [[Int]]] {
        let expected: [String: [[Int]]] = try swiftDrawing("\(drawingName)-\(sample)")
        sample += 1
        let hand = try playPage(source, size: size, state: state, at: points, rasterScale: 1, play)
        XCTAssertEqual(hand.seen.count, expected.count)
        for (step, colors) in hand.seen {
            let swift = try XCTUnwrap(expected[step])
            XCTAssertEqual(swift.count, points.count, step)
            let differing = zip(swift, colors).enumerated().filter { pair in zip(pair.element.0, pair.element.1).contains { abs($0 - $1) > tolerance } }
            XCTAssertLessThanOrEqual(differing.count, spare, "\(step): \(differing.prefix(6).map { "\(points[$0.offset]) Swift \($0.element.0) Rust \($0.element.1)" })")
        }
        return Dictionary(uniqueKeysWithValues: hand.seen.map { ($0.step, $0.colors) })
    }
}
#endif
