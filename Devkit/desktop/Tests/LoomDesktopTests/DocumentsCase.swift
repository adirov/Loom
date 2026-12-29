@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore
@testable import LoomNavigation
import LoomUI
import XCTest

extension Desktop {
    static var layers: [OpenedDocument] { documents?.layers ?? [] }
    static var card: OpenedDocument? { layers.last.flatMap { $0 is DocumentPage ? nil : $0 } }

    static var leaving: Int { (documents?.window.root.subviews.filter { !$0.isHidden }.count ?? 1) - 1 - layers.filter { !($0 is DocumentPage) }.count }

    static func close(_ screen: Screen) -> Bool { documents?.layer(of: screen).map { documents?.close($0) == true } == true }

    @discardableResult
    static func close() -> Bool { layers.last.map { documents?.close($0) == true } == true }

    static func show(_ next: Screen, from opener: Screen, asPage: Bool = true) throws {
        let documents = try XCTUnwrap(documents)
        try documents.show(next, from: XCTUnwrap(documents.layer(of: opener)), asPage: asPage)
    }

    static func endDocuments() {
        window.documents?.end()
        LoomView.setInterfaceRightToLeft(false)
        (window.documents, screen, window.stage) = (nil, nil, nil)
    }

    static func leaveStage() {
        endDocuments()
        (LoomView.makeSurface, LoomHostMotion.now, LoomHostMotion.onNeedsFrame) = (nil, { LoomHostClock.now }, nil)
    }
}

extension HostWindow { var layers: [OpenedDocument] { documents?.layers ?? [] } }

extension OpenedDocument {
    var box: CGRect { (self as? DocumentCard)?.frame ?? (self as? DocumentPopover)?.frame ?? .zero }

    var rise: CGFloat { screen.placement.apply(.zero).y - box.minY - ((look("top")?.asDouble).map { CGFloat($0) } ?? 0) }

    func look(_ key: String) -> Value? { self is DocumentCard ? chrome?.runtime.value(of: "card")?.fields?[key] : chrome?.runtime.value(of: key) }
}

class DocumentsCase: XCTestCase {
    var folder = URL(fileURLWithPath: NSTemporaryDirectory())
    var size = CGSize(width: 480, height: 640)
    var time = 0.0
    var notes: [String] = []

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("inner"), withIntermediateDirectories: true)
        Log.record = { self.notes.append($0) }
        time = HeldClock.start
    }

    override func tearDownWithError() throws {
        for (id, window) in Desktop.windows where id != 0 {
            window.perform { Desktop.endDocuments() }
            window.ended()
            Desktop.windows[id] = nil
        }
        Desktop.window = Desktop.main
        Desktop.endDocuments()
        LoomHostMotion.now = { self.time }
        time = HeldClock.start
        LoomHostMotion.advance(to: time)
        (Log.record, LoomStandardLibrary.reduceMotionOverride, PressFades.areInstant) = (nil, nil, false)
        HeldClock.letGo()
        try FileManager.default.removeItem(at: folder)
    }

    var top: Screen? { Desktop.layers.last?.screen }
    var page: Screen? { Desktop.layers.first?.screen }
    var below: Screen { Desktop.layers[0].screen }
    var isAtHome: Bool { Desktop.layers.count == 1 }

    func path(_ name: String) -> String { folder.appendingPathComponent(name + ".loom").path }

    func write(_ name: String, _ source: String) throws { try source.write(toFile: path(name), atomically: true, encoding: .utf8) }

    func start(_ name: String = "page", _ options: [String] = []) throws {
        Desktop.endDocuments()
        Desktop.screen = try Desktop.start(with: Screen(Options([path(name)] + options)))
        LoomHostMotion.now = { self.time }
        draw()
    }

    func draw(after seconds: Double = 0) {
        time += seconds
        frame(Float(size.width), Float(size.height), 1, time)
    }

    func rest() { draw(); draw(after: 0.5); draw() }

    func move(to p: CGPoint, held: Bool = false) {
        mouse(0, Float(p.x), Float(p.y), held ? 1 : 0, 1, 0)
        draw()
    }

    func pan(_ dx: Float, _ dy: Float = 0, at p: CGPoint = CGPoint(x: 240, y: 400)) {
        if let clock = Desktop.screen?.clock, clock.uptime() != 0 {
            clock.uptime = { 0 }
            draw()
        }
        scroll(Float(p.x), Float(p.y), dx, dy, true)
        draw(after: 0.01)
    }

    func click(_ p: CGPoint, button: UInt32 = 0, clicks: UInt32 = 1) {
        for kind: UInt32 in 0...2 { mouse(kind, Float(p.x), Float(p.y), kind == 0 ? 0 : button, clicks, 0) }
        draw()
    }

    func tap(_ id: String) throws { click(try XCTUnwrap(Desktop.holder(of: id)).tapPoint(id)) }

    func press(_ name: String, _ modifiers: UInt32 = 0) throws {
        key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name), name)), modifiers)
        draw()
    }

    func element(_ id: String) throws -> Element { try XCTUnwrap(XCTUnwrap(Desktop.holder(of: id)).element(withId: id), id) }

    func shot(_ name: String, _ steps: String...) throws -> Data {
        let picture = folder.appendingPathComponent("picture.png"), options = try Options([path(name)] + steps + ["--shot", picture.path]), ahead = Desktop.ahead
        defer { Desktop.ahead = ahead }
        Desktop.endDocuments()
        XCTAssertTrue(try Desktop.run(Desktop.start(with: Screen(options)), options))
        return try Data(contentsOf: picture)
    }

    func elementID(_ node: Access.Node) -> String? {
        guard let owner = node.owner as? RustHostedPage else { return node.element.style.id }
        var answer = node.hostedInstance.flatMap { owner.observe([.string("elementName"), .int(Int(truncatingIfNeeded: $0))]) }
        return answer?.text()
    }

    func place(_ id: String) throws -> CGRect {
        let document = try XCTUnwrap(Desktop.holder(of: id)), e = try element(id)
        return document.window(e).then(document.placement).bounds(CGRect(origin: .zero, size: e.frame.size))
    }

    func count(_ card: OpenedDocument?, _ matches: (ElementStyle) -> Bool) -> Int {
        var count = 0
        card?.chrome?.runtime.root.forEachDescendant { if matches($0.style) { count += 1 } }
        return count
    }
}
