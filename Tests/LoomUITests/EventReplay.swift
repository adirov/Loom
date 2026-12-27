#if DEBUG && os(macOS)
import AppKit
@testable import LoomCompiler
import LoomCore
@_spi(LoomBench) @testable import LoomUI
import XCTest

struct EventRecording: Decodable {
    struct Page: Decodable {
        let loom: [String], width: CGFloat, height: CGFloat
        var rows: Int?, heights: [Int]?

        static func list(_ heights: [Int], opensAtEnd: Bool = false) -> Page {
            let list = "List(spacing: 0) { for item in rows key item.id { Rect().fill(item.color).frame(height: item.height).fillWidth() } }"
            return Page(loom: ["state rows = []", "ScrollView\(opensAtEnd ? "(anchor: .bottom)" : "") { \(list) }"], width: 300, height: 400, rows: heights.count, heights: heights)
        }

        func height(ofRow row: Int) -> Int { heights.map { $0[row % $0.count] } ?? 0 }

        var state: [String: Value] {
            guard let rows else { return [:] }
            return ["rows": .list((0 ..< rows).map { .record(["id": .int($0), "height": .int(height(ofRow: $0)), "color": .string(RowColor.name($0))]) })]
        }
    }

    struct Event: Decodable {
        enum Kind: String, Decodable { case wheel, touch, down, move, up, jump }
        enum Phase: String, Decodable { case began, changed, ended }
        let at: Double, kind: Kind
        var by: CGFloat?, sideways: CGFloat?, phase: Phase?, x: CGFloat?, y: CGFloat?, clicks: Int?, target: String?, edge: String?

        var name: String { [kind.rawValue, target, edge, phase?.rawValue, by.map { "by \($0)" }, sideways.map { "sideways \($0)" }, x.map { "x \($0)" }, y.map { "y \($0)" }, "at \(at) s"].compactMap { $0 }.joined(separator: " ") }
    }

    let about: String, page: Page, frames: Int
    var events: [Event]

    static func load(_ name: String, file: String = #filePath) throws -> EventRecording {
        let folder = URL(fileURLWithPath: file).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/events")
        return try JSONDecoder().decode(EventRecording.self, from: Data(contentsOf: folder.appendingPathComponent(name + ".json")))
    }
}

protocol EventReading {
    init(_ stage: EventStage) throws
    func difference(from swift: Self) -> String?
}

enum EventEngine: String { case swift = "Swift", rust = "Rust" }

struct EventReplayError: Error { let reason: String }

final class EventStage {
    static let frame = 1.0 / 60, start = 1000.0
    let engine: EventEngine, view: LoomView, page: EventRecording.Page
    var clock = start
    private let window: NSWindow
    private var isPressed = false

    private init(_ page: EventRecording.Page, _ engine: EventEngine) throws {
        (self.page, self.engine) = (page, engine)
        let frame = CGRect(x: 0, y: 0, width: page.width, height: page.height)
        view = LoomView(document: try LoomCompiler.compile(page.loom.joined(separator: "\n")), theme: .light, initialState: page.state, frame: frame, trust: .app, rendersInitially: false)
        window = makeWindow(view)
        window.orderFrontRegardless()
        view.updateNow()
        view.setGlideReplayClock { [unowned self] in clock }
        finishFrame()
    }

    static func open<Result>(_ page: EventRecording.Page, in engine: EventEngine, _ body: (EventStage) throws -> Result) throws -> Result {
        let wasOn = LoomRustPage.isOn, ignoredOcclusion = LoomView.framesIgnoreOcclusion, button = LoomView.primaryButtonDown, old = getenv("TG_RUST_UI").map { String(cString: $0) }
        _ = loomRustControls
        (LoomRustPage.isOn, LoomView.framesIgnoreOcclusion) = (engine == .rust, true)
        setenv("TG_RUST_UI", engine == .rust ? "1" : "0", 1)
        defer {
            (LoomRustPage.isOn, LoomView.framesIgnoreOcclusion, LoomView.primaryButtonDown) = (wasOn, ignoredOcclusion, button)
            if let old { setenv("TG_RUST_UI", old, 1) } else { unsetenv("TG_RUST_UI") }
        }
        let stage = try EventStage(page, engine)
        LoomView.primaryButtonDown = { [unowned stage] in stage.isPressed }
        defer { stage.window.close() }
        try stage.checkEngine()
        return try body(stage)
    }

    static func play<Reading: EventReading>(_ recording: EventRecording, in engine: EventEngine, reading: Reading.Type) throws -> [Reading] {
        try open(recording.page, in: engine) { stage in
            var events = recording.events[...]
            return try [Reading(stage)] + (1 ... recording.frames).map { index in
                while let event = events.first, event.at < Double(index) * frame - 1e-3 { try stage.send(events.removeFirst()) }
                if index == recording.frames, let event = events.first { throw EventReplayError(reason: "\(event.name) comes after the last frame") }
                stage.clock = start + Double(index) * frame
                stage.view.stepGlideReplay(frame)
                stage.finishFrame()
                try stage.checkEngine()
                return try autoreleasepool { try Reading(stage) }
            }
        }
    }

    static func compare<Reading: EventReading>(_ recording: EventRecording, with other: EventRecording? = nil, by reading: Reading.Type) throws -> String? {
        let swift = try play(recording, in: .swift, reading: reading), rust = try play(other ?? recording, in: .rust, reading: reading)
        let differing = zip(swift, rust).enumerated().compactMap { index, pair in pair.1.difference(from: pair.0).map { (index, $0) } }
        guard let (index, difference) = differing.first else { return nil }
        let event = recording.events.last { $0.at < Double(index) * frame - 1e-3 }
        return "frame \(index), after \(event?.name ?? "the opening"): \(difference); \(differing.count) of \(swift.count) frames differ"
    }

    func element(_ kind: NodeKind) throws -> Element {
        func first(_ e: Element) -> Element? { e.kind == kind ? e : e.children.lazy.compactMap(first).first }
        return try XCTUnwrap(first(view.runtime.root))
    }

    func show() {
        view.rustPage?.flushPendingSync()
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
    }

    private func finishFrame() {
        show()
        for _ in 0 ..< 2 {
            view.waitForBackgroundWork()
            var isMainQueueDone = false
            DispatchQueue.main.async { isMainQueueDone = true }
            while !isMainQueueDone { CFRunLoopRunInMode(.defaultMode, 0.01, true) }
            LoomFrameCommit.drainInFrame()
            show()
        }
    }

    func checkEngine() throws {
        if (view.rustPage?.isLive == true) != (engine == .rust) { throw EventReplayError(reason: "the page left \(engine.rawValue) at \(clock - Self.start) s") }
    }

    private func send(_ event: EventRecording.Event) throws {
        clock = Self.start + event.at
        switch event.kind {
        case .wheel, .touch:
            guard (event.kind == .touch) == (event.phase != nil) else { throw EventReplayError(reason: "\(event.name) needs a phase only for a touch") }
            let phase = event.phase.map { $0 == .began ? 1 : $0 == .changed ? 2 : 4 } ?? 0
            view.scrollWheel(with: wheel(dy: Int32(-(event.by ?? 0)), dx: Int32(-(event.sideways ?? 0)), phase: Int64(phase), at: clock), at: CGPoint(x: page.width / 2, y: page.height / 2))
        case .jump:
            guard let target = event.target else { throw EventReplayError(reason: "\(event.name) needs a target") }
            if let edge = event.edge { view.requestScroll(LoomScrollRequest(id: target, target: .anchor(edge, offset: 0), animated: false)) } else { view.reveal(id: target, animated: false, flash: false) }
            view.updateNow()
        case .down, .move, .up:
            guard let x = event.x, let y = event.y else { throw EventReplayError(reason: "\(event.name) needs a place") }
            isPressed = event.kind == .down || isPressed && event.kind == .move
            let type: NSEvent.EventType = event.kind == .down ? .leftMouseDown : event.kind == .up ? .leftMouseUp : isPressed ? .leftMouseDragged : .mouseMoved
            LoomUITests.send(type, to: view, CGPoint(x: x, y: y), clicks: event.clicks ?? 1, at: clock)
        }
    }
}

enum RowColor {
    static let limit = 1024

    static func name(_ row: Int) -> String {
        precondition(row < limit)
        return "#" + digits(row).map { String(format: "%02x", 100 + $0 * 10) }.joined()
    }

    static func row(_ channels: some Collection<UInt8>) -> Int? {
        let read = channels.map { (Int($0) - 95) / 10 }, row = (read[2] >> 2) << 8 | read[1] << 4 | read[0]
        return row < limit && digits(row) == read && zip(channels, read).allSatisfy { abs(Int($0) - 100 - $1 * 10) <= 3 } ? row : nil
    }

    private static func digits(_ row: Int) -> [Int] {
        let low = row & 15, middle = row >> 4 & 15, high = row >> 8
        return [low, middle, high << 2 | (low + middle * 3 + high * 2 + 1) & 3]
    }
}

struct ShownRows: EventReading {
    private(set) var rows: [Int: ClosedRange<CGFloat>] = [:]

    init(_ stage: EventStage) throws {
        let layer = try stage.element(.scroll).renderObject as? ScrollLayer, resting = layer?.content.position.y ?? 0
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        if let layer, let track = layer.glideTrack { layer.content.position.y = -track.offset(at: layer.content.convertTime(stage.clock, from: nil)) }
        defer {
            if let layer, layer.content.position.y != resting { layer.content.position.y = resting }
            CATransaction.commit()
        }
        let column = [UInt8](try picture(of: XCTUnwrap(stage.view.layer), CGRect(x: stage.page.width / 2, y: 0, width: 0.5, height: stage.page.height)))
        let lines = Int(stage.page.height) * 2, stride = column.count / lines
        for line in 0 ..< lines where column[line * stride + 3] == 255 {
            guard let row = RowColor.row(column[line * stride ..< line * stride + 3]) else { continue }
            rows[row] = (rows[row]?.lowerBound ?? CGFloat(line) / 2) ... CGFloat(line + 1) / 2
        }
    }

    func difference(from swift: ShownRows) -> String? {
        for row in Set(rows.keys).union(swift.rows.keys).sorted() {
            let old = swift.rows[row], new = rows[row]
            if let old, let new, abs(old.lowerBound - new.lowerBound) <= 1, abs(old.upperBound - new.upperBound) <= 1 { continue }
            if old == nil || new == nil, let only = old ?? new, only.upperBound - only.lowerBound <= 1 { continue }
            func place(_ range: ClosedRange<CGFloat>?) -> String { range.map { "at \($0.lowerBound) to \($0.upperBound)" } ?? "nowhere" }
            return "row \(row) stands \(place(old)) in Swift and \(place(new)) in Rust"
        }
        return nil
    }
}
#endif
