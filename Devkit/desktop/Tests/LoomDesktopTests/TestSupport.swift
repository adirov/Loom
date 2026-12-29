import CLoomHost
import Foundation
import LoomCompiler
import LoomGeometry
import XCTest
@testable import LoomCore
@testable import LoomDesktop
@testable import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI

func find(_ screen: Screen, _ id: String) -> Element? { screen.element(withId: id) }

func element(_ screen: Screen, _ id: String) throws -> Element { try XCTUnwrap(find(screen, id)) }

struct Drawn: Equatable {
    let name: String
    let alpha: Double
    let rect: CGRect
}

extension Screen {
    var replayedRows: Int {
        guard var read = hostedPage?.observe([.string("rowReplay")]), let count = read.count() else { XCTFail("Missing row counts"); return 0 }
        return count
    }

    func click(_ p: CGPoint, to end: CGPoint? = nil, moving: Bool = false, button: UInt32 = 0, clicks: Int = 1, modifiers: UInt32 = 0) {
        down(p, button: button, clicks: clicks, modifiers: modifiers)
        if moving, let end { move(end, held: true) }
        up(end ?? p, button: button, clicks: clicks, modifiers: modifiers)
    }

    func hear(_ event: @escaping (String, [Value]) -> Void) {
        emitted = { event($0, $1); return true }
    }
}

func node(_ screen: Screen, _ label: String) throws -> Access.Node { try XCTUnwrap(screen.accessNodes().first { $0.label == label }) }

func slot(_ index: Int) -> CGRect { CGRect(x: 4 + 98 * index, y: 4, width: 98, height: 40) }

func stageFrames(_ size: CGSize, _ count: Int = 1, step: Double) {
    for _ in 0..<count {
        _ = RunLoop.main.run(mode: .default, before: .distantPast)
        Desktop.ahead += step
        loom_host_stage_frame(Float(size.width), Float(size.height), 1, LoomHostClock.now, frame)
    }
}

class ScreenTestCase: XCTestCase {
    var size: CGSize { CGSize(width: 200, height: 200) }
    var holdsClock: Bool { false }
    var events: [String] = []
    var time = 0.0

    func numbers(_ values: some Sequence<Int>) -> Value { .list(values.map(Value.int)) }

    func make(_ source: String, _ state: [String: Value] = [:], size: CGSize? = nil, rightToLeft: Bool = false, trust: LoomTrust = .app, held: Bool = false) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size ?? self.size, state: state, rightToLeft: rightToLeft, trust: trust)
        if held || holdsClock { screen.clock.uptime = { 0 } }
        screen.hear { [unowned self] name, arguments in events.append(([name] + arguments.map(\.text)).joined(separator: " ")) }
        (events, time) = ([], 0)
        return screen
    }

    func seen(_ steps: () -> Void) -> [String] {
        events = []
        steps()
        return events
    }

    func take() -> [String] {
        defer { events = [] }
        return events
    }

    func open(_ source: String, _ state: [String: Value] = [:], size: CGSize? = nil, rightToLeft: Bool = false, trust: LoomTrust = .app, held: Bool = false) throws -> Screen {
        let screen = try make(source, state, size: size, rightToLeft: rightToLeft, trust: trust, held: held)
        screen.frame(size ?? self.size, scale: 1, time: 0)
        return screen
    }
}

private var scenePage: UInt64 = 0

extension Scenes {
    private var presented: LoomSceneFrame { loom_host_scene_frame(screen.hostedPage?.handle ?? 0, 0, nil, 0) }
    var bufferBytes: Int { presented.bytes }
    var images: Int { presented.count }

    func picture(_ index: Int) -> (width: Int, height: Int, pixels: [UInt8])? {
        guard let handle = screen.hostedPage?.handle else { return nil }
        scenePage = handle
        loom_host_stage_frame(Float(screen.size.width), Float(screen.size.height), Float(screen.painter.scale), screen.clock.advanced) { w, h, scale, _ in
            _ = loom_host_page_draw(scenePage, w, h, scale)
        }
        scenePage = 0
        guard screen.canCapture(screen.runtime.root) else { return nil }
        let frame = loom_host_scene_frame(handle, index, nil, 0)
        guard frame.width > 0, frame.height > 0 else { return nil }
        var pixels = [UInt8](repeating: 0, count: frame.width * frame.height * 4)
        let read = loom_host_scene_frame(handle, index, &pixels, pixels.count)
        return read.width == frame.width && read.height == frame.height ? (frame.width, frame.height, pixels) : nil
    }
}

class SceneTestCase: DesktopTextTestCase {
    override var holdsClock: Bool { true }

    override func setUp() {
        super.setUp()
        hold(GlassHost.capturing, false) { GlassHost.capturing = $0 }
        loom_host_scene_draw_ms(1)
        addTeardownBlock { loom_host_scene_draw_ms(0) }
    }
}

class DesktopTextTestCase: ScreenTestCase {
    override class func setUp() {
        super.setUp()
        prepareDesktopText()
    }
}

class TypesetterTestCase: XCTestCase {
    var type: Typesetter!

    override func setUpWithError() throws {
        prepareDesktopText()
        type = try Typesetter(palette: Palette(file: nil, name: "light"), images: Images(icons: nil, media: nil))
    }
}

class DesktopStageTestCase: XCTestCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        DesktopStage.install()
    }

    override func tearDown() {
        Desktop.leaveStage()
        super.tearDown()
    }
}

class LayerWindowTestCase: OpenStageTestCase {
    var size = CGSize(width: 400, height: 300)

    func openWindow(_ title: String, with views: LoomHostView..., in existingWindow: LoomViewWindow? = nil) throws {
        window = existingWindow ?? LoomViewWindow(size: size)
        for view in views { window.root.addSubview(view) }
        stage = try DesktopStage(window, title: title)
        stage.show()
    }

    func shown(_ key: String) -> [LoomRecord] { stage.shown(key) }
}

class DesktopStageTextTestCase: DesktopStageTestCase {
    override class func setUp() {
        super.setUp()
        prepareDesktopText()
    }
}

class SteppedScreenTestCase: ScreenTestCase {
    func run(_ screen: Screen, _ seconds: Double) {
        for _ in 0..<Int((seconds * 60).rounded()) {
            time += 1.0 / 60
            screen.frame(size, scale: 1, time: time)
        }
    }

    func set(_ screen: Screen, _ name: String, _ value: Value) {
        screen.runtime.set(name, value)
        screen.frame(size, scale: 1, time: time)
    }
}

class PictureTestCase: XCTestCase {
    func shot(_ body: String) throws -> Data {
        return try pictureData("ZStack { \(body) }.fillWidth().fillHeight().background(\"#ffffff\")", CGSize(width: 120, height: 80))
    }
}

class OpenStageTestCase: DesktopStageTextTestCase {
    var window: LoomViewWindow!
    var stage: DesktopStage!

    func press(_ name: String, _ modifiers: UInt32 = 0) throws { key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name), name)), modifiers) }

    func makeMenu(_ entries: [LoomMenuEntry], context: LoomUIContext = LoomUIContext(theme: .light, localize: { $0 }), consumeOutsideClick: Bool = false) throws -> LoomMenuPresenter {
        let rows = try LoomCompiler.compile("""
        state items = []
        VStack(spacing: 0) { for item, i in items { Rect().frame(width: 160, height: 28).onTap { emit("menuPick", i) }.id("menu.\\(i)") } }.frame(width: 160)
        """)
        return LoomMenuPresenter(entries: entries, style: .init(backdrop: .veil, dark: false, fill: .white, consumeOutsideClick: consumeOutsideClick)) { items in
            LoomView(document: rows, context: context, initialState: ["items": items], trust: .app, rendersInitially: false)
        }
    }

    override func tearDown() {
        (window, stage) = (nil, nil)
        super.tearDown()
    }
}

class WindowStageTestCase: OpenStageTestCase {
    var size: CGSize { CGSize(width: 400, height: 300) }
    var title: String { "Loom" }

    override func setUpWithError() throws {
        try super.setUpWithError()
        window = LoomViewWindow(size: size)
        stage = try DesktopStage(window, title: title)
        stage.show()
    }

    func lift() {
        guard stage.endScroll(.ended) != true else { return }
        _ = stage.screen.lift()
    }
}

final class TestSheet: LoomHostView, PaintedPane {
    var picture: UInt32?
    let cursor: UInt32 = 2
    var text: PaneText?
    var edits: [PaneEdit] = [], scrolls = true
    var log: [String] = [], heard: [UInt32] = []
    func edit(_ change: PaneEdit) { edits.append(change) }
    func place(_: CGRect, clip _: CGRect, in _: UInt32) {}
    func unplace() {}
    func takeFocus(step: Int32) { log.append("take \(step)") }
    func focusChanged(_ focused: Bool) { log.append(focused ? "focus" : "blur") }
    func mouse(_ kind: UInt32, at p: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) {
        heard.append(kind)
        log.append("mouse \(kind) \(Int(p.x)),\(Int(p.y))")
    }
    func scroll(at p: CGPoint, dx: Double, dy: Double, modifiers: UInt32) -> Bool { log.append("scroll \(Int(p.x)),\(Int(p.y)) \(Int(dy))"); return scrolls }
}

class HostedEditorTestCase: OpenStageTestCase {
    var size: CGSize { CGSize(width: 400, height: 300) }
    var view: LoomView!
    var editor: LoomTypesetEditor!

    override func tearDown() {
        editor?.detach()
        (view, editor) = (nil, nil)
        super.tearDown()
    }

    func settle() { stageFrames(size, 4, step: 0.5) }

    func mountEditor(frame: CGRect, attributes: [NSAttributedString.Key: Any]? = nil, extra: [LoomHostView] = [], in shown: LoomViewWindow? = nil, prepare: (LoomView) -> LoomHostView = { $0 }) throws {
        view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app)
        window = shown ?? LoomViewWindow(size: size)
        extra.forEach { window.root.addSubview($0) }
        window.root.addSubview(prepare(view))
        stage = try DesktopStage(window, title: "Editor")
        stage.show()
        editor = LoomTypesetEditor(attributes: attributes)
        editor.caretBlinkInterval = 0
        editor.attach(to: view)
    }
}

extension PaintStage {
    func element(_ id: String) throws -> Element {
        func search(_ e: Element) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap(search).first }
        return try XCTUnwrap(session.runtime.root.flatMap(search))
    }
}

extension DesktopStage {
    func shown(_ key: String) -> [LoomRecord] {
        guard case let .list(items)? = screen.runtime.value(of: "views") else { return [] }
        return items.compactMap { item in
            guard case let .record(record) = item, record[key] != .string("") else { return nil }
            return record
        }
    }

    func draw(in size: CGSize, at time: Double = 0) {
        arrange(in: size, scale: 1, time: time)
        screen.frame(size, scale: 1, time: time)
    }
}

class TestRenderWindow: LoomRenderWindow {
    let id: UInt32
    var isOccluded = false
    var screen: Screen?
    var isActive: Bool { loom_host_active() }
    var wake: Double?
    var redraws = 0
    var offers: [String] = []
    var cursors: [UInt32] = []
    var keyboards: [Bool?] = []
    var field: RenderedField?
    var announcements = Announcements()
    var shown: [Screen] { [screen].compactMap { $0 } }
    var stage: DesktopStage?

    init(_ id: UInt32 = 0) { self.id = id }

    func perform<T>(_ work: () throws -> T) rethrows -> T {
        let current = RenderWindows.current
        RenderWindows.current = self
        defer { RenderWindows.current = current }
        return try work()
    }

    func redraw() { redraws += 1 }
    func wake(after seconds: Double) { wake = seconds }
    func pace(_ seconds: Double) { loom_host_pace(seconds) }
    func retitle(_ title: String) {}
    func show(cursor: UInt32) { cursors.append(cursor) }
    func dragFiles(_ paths: [String], from screen: Screen, picture: () -> (FlightPicture, CGRect)?) -> Bool { false }
    func dragText(_ text: String) { offers.append(text) }
    func publish(_ field: RenderedField) {
        keyboards.append(field.opensKeyboard)
        self.field = field
    }
}

func texts(_ element: Element) -> [String] {
    (element.kind == .text ? [element.style.text] : []) + element.children.flatMap(texts)
}

func pixel(_ image: LoomPixelImage, _ x: Int, _ y: Int) -> [UInt8] { Array(image.pixels[y * image.bytesPerRow + x * 4 ..< y * image.bytesPerRow + x * 4 + 4]) }

func typesetter() throws -> Typesetter { try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil)) }

func pictureData(_ screen: Screen, _ options: [String] = [], steps: [Options.Step] = []) throws -> Data {
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
    defer { try? FileManager.default.removeItem(at: file) }
    var request = try Options(["page.loom"] + options + ["--shot", file.path])
    request.steps += steps
    XCTAssertTrue(try Desktop.run(screen, request))
    return try Data(contentsOf: file)
}

func pictureData(_ source: String, _ size: CGSize, _ options: [String] = [], trust: LoomTrust? = nil) throws -> Data {
    let document = try trust.map { try LoomCompiler.compile(source, trust: $0) } ?? LoomCompiler.compile(source)
    return try pictureData(Screen(document: document, title: "", size: size, state: [:]), options)
}

let swiftMotionFixtures = (0..<3).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
    .appendingPathComponent(LoomSystem.current == .windows ? "fixtures/windows" : "fixtures")
private(set) var capture: (frame: ((Double) -> Void)?, step: (Int) -> Bool)?

func presentFrame(_ screen: Screen, _ size: CGSize, scale: Double = 1) {
    let previous = capture
    capture = ({ screen.frame(size, scale: $0, time: 0) }, { _ in false })
    defer { capture = previous }
    loom_host_stage_frame(Float(size.width), Float(size.height), Float(scale), 0) { _, _, scale, _ in capture?.frame?(Double(scale)) }
}

func captureData(_ size: CGSize, _ scale: Double = 1, frame: ((Double) -> Void)? = nil, step: @escaping (Int) -> Bool = { _ in false }) throws -> Data {
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
    capture = (frame, step)
    defer { capture = nil; try? FileManager.default.removeItem(at: file) }
    XCTAssertTrue(loom_host_capture(file.path, Float(size.width), Float(size.height), Float(scale), { width, height, scale, time in
        if let paint = capture?.frame { paint(Double(scale)) } else { LoomDesktop.frame(width, height, scale, time) }
    }, { _, _, _, _, _, _ in }, { _, _, _, _, _ in }, { _, _, _ in }, { capture?.step(Int($0)) ?? false }))
    return try Data(contentsOf: file)
}

func paintedData(_ size: CGSize, _ frame: @escaping (Double) -> Void) throws -> Data { try captureData(size, frame: frame) }

func capturedPixels(_ picture: Data, byteCount: Int, draw: (@escaping () -> Void) throws -> Void) throws -> [UInt8] {
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
    defer { try? FileManager.default.removeItem(at: file) }
    try picture.write(to: file)
    let id = loom_image_open(file.path)
    defer { loom_image_close(id) }
    var bytes = [UInt8](repeating: 0, count: byteCount), read = false
    try draw { if !read { read = loom_image_copy(id, &bytes, byteCount) } }
    XCTAssertTrue(read)
    return bytes
}

func film(_ screen: Screen, _ size: CGSize, _ scale: Double, steps: Int, rate: Double = 60, _ act: @escaping (Int) -> Void) throws -> Data {
    var time = 0.0
    screen.clock.uptime = { time }
    return try captureData(size, scale, frame: { screen.frame(size, scale: $0, time: time) }, step: { step in
        guard step < steps else { return false }
        time = Double(step + 1) / rate
        act(step)
        return true
    })
}

extension XCTestCase {
    func picturePixel(_ picture: FlightPicture?, _ x: Int, _ y: Int) throws -> [UInt8] {
        let id = try XCTUnwrap(picture).id, width = Int(loom_image_width(id)), count = width * Int(loom_image_height(id)) * 4
        var bgra = [UInt8](repeating: 0, count: count)
        XCTAssertTrue(loom_image_copy(id, &bgra, count))
        return Array(bgra[((y * width + x) * 4)...].prefix(4))
    }

    func hold<T>(_ old: T, _ new: T, _ write: @escaping (T) -> Void) {
        write(new)
        addTeardownBlock { write(old) }
    }

    func keepGlass() {
        let glass = (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency, GlassClock.override)
        addTeardownBlock { (GlassSetting.requested, GlassSetting.supported, GlassSetting.systemReducesTransparency, GlassClock.override) = glass }
    }

    func temporaryFile(_ name: String) -> URL {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + name)
        addTeardownBlock { try? FileManager.default.removeItem(at: file) }
        return file
    }

    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }
}

final class DesktopInputEvent: LoomInputEvent {
    let eventKind: LoomEventKind, eventWindow: LoomHostWindow? = nil
    let eventPhase: LoomEventPhase, eventMomentum: LoomEventPhase = [], eventModifiers: LoomModifierFlags = []
    let rawScrollDelta = (x: 0.0, y: 0.0, count: 0)
    let timestamp: TimeInterval, locationInWindow: CGPoint
    let eventNumber = 0, clickCount: Int
    let deltaX: CGFloat = 0, deltaY: CGFloat = 0, scrollingDeltaX: CGFloat, scrollingDeltaY: CGFloat = 0, magnification: CGFloat = 0
    let hasPreciseScrollingDeltas: Bool, isDirectionInvertedFromDevice = false, isARepeat = false
    let rotation: Float = 0, keyCode: UInt16 = 0
    let characters: String? = nil, charactersIgnoringModifiers: String? = nil

    init(_ kind: LoomEventKind, at point: CGPoint, clickCount: Int = 1, dx: CGFloat = 0, phase: LoomEventPhase = [], precise: Bool = false, time: TimeInterval = LoomHostMotion.now()) {
        (eventKind, locationInWindow, self.clickCount, scrollingDeltaX, eventPhase, hasPreciseScrollingDeltas, timestamp) = (kind, point, clickCount, dx, phase, precise, time)
    }
}
