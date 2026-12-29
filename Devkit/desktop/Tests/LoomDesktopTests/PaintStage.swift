@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

class PaintStage {
    let session: LoomLayoutSession
    let painter: Painter
    var size: CGSize
    var time = 0.0
    var paper: Ink?
    var before: ((Double) -> Void)?

    init(_ source: String, _ size: CGSize = CGSize(width: 200, height: 160), theme: String = "Day", paper: Ink? = nil, media: URL? = nil, trust: LoomTrust? = nil, follows: Bool = false, visibleRowsOnly: Bool? = nil) throws {
        let images = try Images(icons: nil, media: media), type = Typesetter(palette: try Palette(file: nil, name: theme), images: images)
        let document = try trust.map { try LoomCompiler.compile(source, trust: $0) } ?? LoomCompiler.compile(source)
        session = LoomLayoutSession(document: document, measurer: type, trust: trust ?? .app, visibleRowsOnly: visibleRowsOnly ?? follows)
        painter = Painter(type: type, images: images, document: document)
        if let trust { painter.trusted = trust == .app }
        (self.size, self.paper) = (size, paper)
        if paper == nil { painter.isActive = { true } }
        if follows { painter.follow(session) }
    }

    func set(_ slot: String, _ value: Value) { session.runtime.set(slot, value) }

    @discardableResult
    func frame(_ time: Double, _ changes: [String: Value] = [:]) -> Double? {
        for (name, value) in changes { session.runtime.set(name, value) }
        before?(time)
        let root = session.layout(in: size)
        painter.time = time
        return painter.paint(root, size: size, background: paper ?? painter.palette.ink(.token("background"), "background"))
    }

    @discardableResult
    func draw(after seconds: Double = 1.0 / 60, _ changes: [String: Value] = [:]) -> Double? {
        time += seconds
        return frame(time, changes)
    }

    func find(_ id: String) -> Element? {
        func find(_ e: Element) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap(find).first }
        return find(session.runtime.root)
    }

    func shot(_ times: Double...) throws -> Data {
        var times = times.isEmpty ? [0] : times
        return try paintedData(size) { _ in
            times.forEach { self.frame($0) }
            times.removeFirst(times.count - 1)
        }
    }
}
