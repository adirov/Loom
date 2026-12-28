#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

struct RecordedEvent {
    enum Kind: String { case move, down, drag, up, touch, swipe, lift }
    struct Unreadable: Error { let line: String }

    let time: Double
    let kind: Kind
    let place: CGPoint
    let distance: CGSize

    static func tape(_ text: String) throws -> [RecordedEvent] {
        try text.split(separator: "\n").map { line in
            let words = line.split(separator: " "), numbers = words.compactMap { Double($0) }
            guard words.count == numbers.count + 1, numbers.count == 3 || numbers.count == 5, let kind = Kind(rawValue: String(words[1])) else { throw Unreadable(line: String(line)) }
            return RecordedEvent(time: numbers[0], kind: kind, place: CGPoint(x: numbers[1], y: numbers[2]), distance: numbers.count == 5 ? CGSize(width: numbers[3], height: numbers[4]) : .zero)
        }
    }
}

class RecordedEventsTestCase: RustPageTestCase {
    struct Page {
        var source: String
        var size: CGSize
        var state: [String: Value] = [:]
        var colors: [String: UInt32]
        var answer: (LoomView, String, [Value]) -> Void = { _, _, _ in }
    }

    struct Moment: Codable {
        let name: String
        let places: [String: CGRect]
        let state: [String]
        let calls: [String]
    }

    override func setUp() {
        super.setUp()
        let lens = LoomControlLens.enabled
        LoomControlLens.enabled = { false }
        addTeardownBlock { LoomControlLens.enabled = lens }
    }

    func play(_ tape: [RecordedEvent], on page: Page, settles: Bool = false) throws -> [Moment] {
        var moments: [Moment] = [], calls: [String] = []
        _ = try playPage(page.source, size: page.size, state: page.state) { hand in
            let view = hand.view, start = ProcessInfo.processInfo.systemUptime
            view.onEmit = { [weak view] name, arguments in
                calls.append("\(name)(\(arguments.map(\.text).joined(separator: ", ")))")
                if let view { page.answer(view, name, arguments) }
            }
            func note(_ name: String) throws {
                CATransaction.flush()
                let state = view.runtime.document.state.enumerated().map { "\($0.element.name) = \(view.runtime.slots[$0.offset].text)" }
                moments.append(Moment(name: name, places: try places(of: page.colors, in: try XCTUnwrap(view.layer)), state: state, calls: calls))
            }
            if !settles { hand.stopTime() }
            try note("open")
            for (index, event) in tape.enumerated() {
                view.revealSampleClock = { start + event.time }
                try send(event, with: hand, at: start + event.time)
                view.updateNow()
                CATransaction.flush()
                wait(settles ? 0.6 : 0.01)
                if !settles { hand.passTime(index + 1 < tape.count ? tape[index + 1].time - event.time : 0.1) }
                try note("\(index + 1) \(event.kind.rawValue)")
            }
            view.layer?.speed = 1
            view.layer?.timeOffset = 0
            wait(0.8)
            try note("rest")
        }
        return moments
    }

    func compare(_ tape: String, on page: Page, recording name: String, settles: Bool = false, known: [String] = [], because reason: String = "", file: StaticString = #filePath, line: UInt = #line) throws {
        let tape = try RecordedEvent.tape(tape)
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../Fixtures/events/drags/\(name).json").standardized
        let recorded = try JSONDecoder().decode([Moment].self, from: Data(contentsOf: url))
        XCTAssertTrue(recorded.contains { $0.places != recorded[0].places }, "nothing moves", file: file, line: line)
        let found = differences(of: try play(tape, on: page, settles: settles), from: recorded), names = found.map(\.name)
        let expected = known.flatMap { line in
            let parts = line.components(separatedBy: ": ")
            return parts[1].components(separatedBy: ", ").map { "\(parts[0]): \($0)" }
        }
        XCTAssertEqual(names.filter { !expected.contains($0) }, [], "the Rust page differs from Swift\n\(found.map(\.text).joined(separator: "\n"))", file: file, line: line)
        XCTAssertEqual(expected.filter { !names.contains($0) }, [], "now equal, remove it from the list of known differences: \(reason)", file: file, line: line)
    }

    private func differences(of played: [Moment], from recorded: [Moment]) -> [(name: String, text: String)] {
        guard played.map(\.name) == recorded.map(\.name) else { return [("events", "the events are \(played.map(\.name)), recorded \(recorded.map(\.name))")] }
        return zip(played, recorded).flatMap { now, then in
            var found = Set(now.places.keys).union(then.places.keys).sorted().filter { !isSame(now.places[$0], then.places[$0]) }.map {
                (name: "\(now.name): \($0)", text: "\(now.name): \($0) is at \(text(now.places[$0])), recorded at \(text(then.places[$0]))")
            }
            if now.state != then.state { found.append(("\(now.name): state", "\(now.name): the state is \(now.state), recorded \(then.state)")) }
            if now.calls != then.calls { found.append(("\(now.name): calls", "\(now.name): the calls are \(now.calls), recorded \(then.calls)")) }
            return found
        }
    }

    private func wait(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

    private func send(_ event: RecordedEvent, with hand: Hand, at time: Double) throws {
        let place = event.place
        switch event.kind {
        case .move: try hand.send(.mouseMoved, place.x, place.y, at: time)
        case .down: try hand.send(.leftMouseDown, place.x, place.y, at: time)
        case .drag: try hand.send(.leftMouseDragged, place.x, place.y, at: time)
        case .up: try hand.send(.leftMouseUp, place.x, place.y, at: time)
        case .touch, .swipe, .lift:
            let phase: CGScrollPhase = event.kind == .touch ? .began : event.kind == .swipe ? .changed : .ended, sign: CGFloat = LoomView.isScrollInverted ? 1 : -1
            hand.view.scrollWheel(with: wheel(dy: Int32(sign * event.distance.height), dx: Int32(sign * event.distance.width), phase: Int64(phase.rawValue), at: time), at: place)
        }
    }

    private func places(of colors: [String: UInt32], in layer: CALayer) throws -> [String: CGRect] {
        let image = try XCTUnwrap(coreAnimationImage(of: layer).cgImage), pixels = bytes(image), width = image.width
        let parts = colors.mapValues { color in [16, 8, 0].map { Int(color >> UInt32($0) & 255) } }
        var places: [String: CGRect] = [:], names: [Int: String?] = [:]
        for y in 0 ..< image.height {
            var x = 0
            while x < width {
                let start = x, at = (y * width + x) * 4
                let pixel = Int(pixels[at]) << 16 | Int(pixels[at + 1]) << 8 | Int(pixels[at + 2])
                repeat { x += 1 } while x < width && Int(pixels[at + (x - start) * 4]) << 16 | Int(pixels[at + (x - start) * 4 + 1]) << 8 | Int(pixels[at + (x - start) * 4 + 2]) == pixel
                if names[pixel] == nil {
                    names[pixel] = .some(parts.first { part in zip([pixel >> 16, pixel >> 8 & 255, pixel & 255], part.value).allSatisfy { abs($0 - $1) < 24 } }?.key)
                }
                guard case let name?? = names[pixel] else { continue }
                let run = CGRect(x: start, y: y, width: x - start, height: 1)
                places[name] = places[name]?.union(run) ?? run
            }
        }
        return places
    }

    private func isSame(_ a: CGRect?, _ b: CGRect?) -> Bool {
        guard let a, let b else { return a == nil && b == nil }
        return [a.minX - b.minX, a.maxX - b.maxX, a.minY - b.minY, a.maxY - b.maxY].allSatisfy { abs($0) <= 1 }
    }

    private func text(_ place: CGRect?) -> String {
        place.map { "\(Int($0.minX)), \(Int($0.minY)), \(Int($0.width))x\(Int($0.height))" } ?? "no place"
    }
}
#endif
