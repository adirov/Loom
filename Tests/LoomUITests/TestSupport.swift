import AppKit
import Metal
import QuartzCore
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomCoreAnimation
@testable import LoomCoreAnimationCA
@testable import LoomNavigation
@testable import LoomTools
@testable import LoomUI

extension XCTestCase {
    static func fixture(_ name: String) throws -> String {
        try String(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/\(name).loom"), encoding: .utf8)
    }
}

class LoomUITestCase: XCTestCase {
    var windows: [NSWindow] = []

    override class func setUp() {
        super.setUp()
        LoomCompilation.useInProcessCompiler()
    }

    override func tearDown() {
        windows.forEach { $0.contentView = nil; $0.close() }
        windows = []
        super.tearDown()
    }

    @discardableResult
    func keepWindow(_ view: NSView? = nil, frame: NSRect? = nil, style: NSWindow.StyleMask = .borderless, deferred: Bool = false) -> NSWindow {
        windows.append(makeWindow(view, frame: frame, style: style, deferred: deferred))
        return windows[windows.count - 1]
    }

    @discardableResult
    func shown(_ view: LoomView) -> LoomView {
        keepWindow(view)
        view.updateNow()
        return view
    }
}

func makeWindow(_ view: NSView? = nil, frame: NSRect? = nil, style: NSWindow.StyleMask = .borderless, deferred: Bool = false) -> NSWindow {
    NSWindow(view, frame: frame, style: style, deferred: deferred)
}

extension NSWindow {
    convenience init(_ view: NSView? = nil, frame: NSRect? = nil, style: NSWindow.StyleMask = .borderless, deferred: Bool = false) {
        self.init(contentRect: frame ?? view?.frame ?? .zero, styleMask: style, backing: .buffered, defer: deferred)
        isReleasedWhenClosed = false
        if let view { contentView = view }
    }
}

extension LoomUITestCase {
    func hostedView(_ source: String) throws -> LoomView {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        keepWindow(view)
        view.updateNow()
        return view
    }

    func hostedView(_ source: String, configure: (LoomView) -> Void = { _ in }, media: @escaping LoomNativeControlFactory) throws -> LoomView {
        let doc = try LoomCompiler.compile(source)
        let view = LoomView(document: try Document(data: doc.encoded()), frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app)
        configure(view)
        view.media = media
        keepWindow(view, deferred: true)
        view.updateNow()
        return view
    }

    func host(_ view: LoomView) {
        keepWindow(view)
    }
}

class StepSliderTestCase: LoomUITestCase {
    override func setUp() {
        super.setUp()
        let lens = LoomControlLens.enabled
        LoomControlLens.enabled = { false }
        addTeardownBlock { LoomControlLens.enabled = lens }
    }
}

class OneWindowTestCase: LoomUITestCase {
    var window: NSWindow?

    override func tearDown() {
        window?.contentView = nil
        window?.close()
        window = nil
        super.tearDown()
    }
}

class VisibleWindowTestCase: OneWindowTestCase {
    var ignoredOcclusion = false

    override func setUp() {
        super.setUp()
        ignoredOcclusion = LoomView.framesIgnoreOcclusion
        LoomView.framesIgnoreOcclusion = true
    }

    override func tearDown() {
        LoomView.framesIgnoreOcclusion = ignoredOcclusion
        super.tearDown()
    }
}

class PagerSwipeTestCase: VisibleWindowTestCase {
    func make(_ source: String, native: Bool = true, media: LoomNativeControlFactory? = nil, shown: Bool = false, rtl: Bool = false) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 400, height: 330), media: media)
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        view.hostedViewsFollowScroll = native
        let window = makeWindow(view)
        self.window = window
        if shown { window.orderFrontRegardless() }
        view.updateNow()
        if shown { RunLoop.current.run(until: Date().addingTimeInterval(0.2)) }
        return view
    }

    static let began: Int64 = 1, changed: Int64 = 2, ended: Int64 = 4
    static var clock: UInt64 = 3_000_000_000_000

    func wheel(dx: CGFloat = 0, dy: Int32 = 0, phase: Int64, momentum: Int64 = 0, ms: UInt64) -> NSEvent {
        fingerWheel(dx, dy: dy, phase: phase, momentum: momentum, at: Self.clock + ms * 1_000_000)
    }

    func swipe(_ view: LoomView, at p: CGPoint, dx: CGFloat = -60, finish: Bool = true) {
        var steps: [(CGFloat, Int64, UInt64)] = [(0, Self.began, 0), (dx, Self.changed, 16), (dx, Self.changed, 32), (dx, Self.changed, 48)]
        if finish { steps.append((0, Self.ended, 600)) }
        for (delta, phase, ms) in steps { view.scrollWheel(with: wheel(dx: delta, phase: phase, ms: ms), at: p) }
        Self.clock += 10_000_000_000
    }
}

extension LoomRustSession {
    func headers(_ list: Element) throws -> (sticky: [Int]?, fixed: Bool) {
        guard list.rowCount > 0 else { return (nil, false) }
        let id = try XCTUnwrap(list.scrollInstance)
        var reply = try XCTUnwrap(handle?.observe([.string("stickyRows"), .int(Int(truncatingIfNeeded: id))]))
        let fixed = try XCTUnwrap(reply.byte()), sticky = try XCTUnwrap(reply.counts())
        XCTAssertTrue(reply.isAtEnd)
        return (sticky.isEmpty ? nil : sticky, fixed == 1)
    }
}

func paintRows(_ view: LoomView, _ list: Element) throws -> Range<Int> {
    view.rustPage?.flushPendingSync()
    var r = try XCTUnwrap(view.runtime.pageSession?.handle?.observe([.string("paintRows"), .int(Int(list.node))]))
    return try XCTUnwrap(r.count())..<XCTUnwrap(r.count())
}

func adoptPlacedRows(_ view: LoomView) -> Bool {
    view.rustPage?.flushPendingSync()
    return view.runtime.pageSession?.adoptFrames(view.runtime, placed: true) == true
}

func set(_ view: LoomView, _ name: String, _ value: Value) {
    view.runtime.set(name, value)
    view.updateNow()
}

func picture(of layer: CALayer, _ frame: CGRect, scale: CGFloat = 2, bytesPerRow: Int = 0) throws -> Data {
    let context = try XCTUnwrap(CGContext(data: nil, width: Int(frame.width * scale), height: Int(frame.height * scale), bitsPerComponent: 8, bytesPerRow: bytesPerRow,
                                          space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.translateBy(x: -frame.minX * scale, y: frame.maxY * scale)
    context.scaleBy(x: scale, y: -scale)
    layer.render(in: context)
    return try XCTUnwrap(context.makeImage()?.dataProvider?.data as Data?)
}

func pixels(_ view: LoomView) throws -> Data {
    try picture(of: view.renderer.root, view.bounds)
}

func coreAnimationImage(of layer: CALayer) throws -> NSBitmapImageRep {
    guard let device = MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue() else { throw XCTSkip("no Metal device") }
    let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: Int(layer.bounds.width), height: Int(layer.bounds.height), mipmapped: false)
    descriptor.usage = [.renderTarget, .shaderRead]
    let texture = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
    let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
    let renderer = CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: space, kCARendererMetalCommandQueue: queue])
    renderer.layer = layer
    renderer.bounds = layer.bounds
    CATransaction.flush()
    renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
    renderer.addUpdate(layer.bounds)
    renderer.render()
    renderer.endFrame()
    let done = try XCTUnwrap(queue.makeCommandBuffer())
    done.commit()
    done.waitUntilCompleted()
    let image = try XCTUnwrap(CIImage(mtlTexture: texture, options: [.colorSpace: space]))
    return NSBitmapImageRep(cgImage: try XCTUnwrap(CIContext().createCGImage(image, from: image.extent, format: .RGBA8, colorSpace: space)))
}

func event(_ view: NSView, _ type: NSEvent.EventType, _ p: CGPoint, clicks: Int = 1, flags: NSEvent.ModifierFlags = [], pressure: Float = 1, at time: Double? = nil) -> NSEvent {
    NSEvent.mouseEvent(with: type, location: view.convert(p, to: nil), modifierFlags: flags, timestamp: time ?? ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: clicks, pressure: pressure)!
}

func send(_ type: NSEvent.EventType, to view: LoomView, _ p: CGPoint, clicks: Int = 1, at time: Double) {
    let mouse = event(view, type, p, clicks: type == .mouseMoved ? 0 : clicks, pressure: type == .leftMouseDown || type == .leftMouseDragged ? 1 : 0, at: time)
    switch type {
    case .leftMouseDown: view.mouseDown(with: mouse)
    case .leftMouseUp: view.mouseUp(with: mouse)
    case .leftMouseDragged: view.mouseDragged(with: mouse)
    default: view.mouseMoved(with: mouse)
    }
}

func fling(_ view: LoomView, step: CGFloat) throws {
    let frame = 1.0 / 120
    var clock = CACurrentMediaTime()
    view.layerScrollMotion.glide.now = { clock }
    func send(_ dy: CGFloat, _ phase: Int64) throws {
        view.scrollWheel(with: try event(dy, phase: phase, at: clock), at: CGPoint(x: 100, y: 100))
        view.layerScrollMotion.tick(frame)
        clock += frame
    }
    try send(0, 128)
    try send(step, 1)
    for _ in 0 ..< 9 { try send(step, 2) }
    try send(0, 4)
    for _ in 0 ..< 3 {
        clock += frame
        view.layerScrollMotion.tick(frame)
    }
}

func bytes(_ image: CGImage) -> [UInt8] {
    let w = image.width, h = image.height
    var out = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(data: &out, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.setBlendMode(.copy)
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    return out
}

func loomView(_ source: String, width: CGFloat, height: CGFloat, theme: LoomTheme = .light, state: [String: Value] = [:], images: LoomImageSource? = nil, trust: LoomTrust = .untrusted, encoded: Bool = false) throws -> LoomView {
    let document = try LoomCompiler.compile(source)
    return LoomView(document: encoded ? try Document(data: document.encoded()) : document, theme: theme, initialState: state, frame: NSRect(x: 0, y: 0, width: width, height: height), images: images, trust: trust)
}

func rendered(_ source: String, width: CGFloat, height: CGFloat, theme: LoomTheme = .light, state: [String: Value] = [:], images: LoomImageSource? = nil, trust: LoomTrust = .untrusted, encoded: Bool = false) throws -> LoomView {
    let view = try loomView(source, width: width, height: height, theme: theme, state: state, images: images, trust: trust, encoded: encoded)
    view.updateNow()
    return view
}

func make(_ source: String, width: CGFloat = 400, height: CGFloat = 600) throws -> LoomView { try rendered(source, width: width, height: height) }

class Counter {
    private let lock = NSLock()
    private var main = 0
    private var background = 0
    func record() {
        lock.lock()
        if Thread.isMainThread { main += 1 } else { background += 1 }
        lock.unlock()
    }
    var counts: (main: Int, background: Int) {
        lock.lock()
        defer { lock.unlock() }
        return (main, background)
    }
}

class FlippedContainer: NSView {
    override var isFlipped: Bool { true }
}

extension LoomView {
    func mountedLayer(_ id: String) -> LoomLayer? {
        guard let page = rustPage, page.isLive else { return element(id: id)?.renderObject as? LoomLayer }
        return page.layers(id: id).lazy.compactMap { layer in
            sequence(first: layer) { $0.sublayers?.first }.first { $0 is LoomLayer } as? LoomLayer
        }.first
    }
}

func layer(_ view: LoomView, _ id: String) throws -> LoomLayer { try XCTUnwrap(view.mountedLayer(id)) }

func slot(_ view: LoomView, _ name: String) -> Value {
    view.runtime.value(of: name) ?? .null
}

func field(_ view: LoomView, _ name: String, _ key: String) -> Double? {
    guard case let .record(r) = slot(view, name) else { return nil }
    return r[key]?.asDouble
}

func click(_ point: CGPoint, _ w: NSWindow) {
    for (type, pressure) in [(NSEvent.EventType.leftMouseDown, Float(1)), (.leftMouseUp, 0)] {
        let event = NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: pressure)!
        NSApplication.shared.postEvent(event, atStart: true)
        let current = NSApplication.shared.nextEvent(matching: type == .leftMouseDown ? .leftMouseDown : .leftMouseUp, until: .distantPast, inMode: .default, dequeue: true) ?? event
        w.sendEvent(current)
    }
}

struct Seeded: RandomNumberGenerator {
    var state: UInt64

    mutating func next() -> UInt64 {
        state = state &* 6364136223846793005 &+ 1442695040888963407
        return state ^ (state >> 29)
    }

    mutating func pick<T>(_ values: [T]) -> T { values[Int.random(in: values.indices, using: &self)] }
    mutating func chance(_ share: Double) -> Bool { Double.random(in: 0..<1, using: &self) < share }
}

func wheel(dy: Int32 = 0, dx: Int32 = 0, phase: Int64 = 0, momentum: Int64 = 0, scrollCount: Int64 = 0, lines: Bool = false, at time: Double? = nil) -> NSEvent {
    let cg = CGEvent(scrollWheelEvent2Source: nil, units: lines ? .line : .pixel, wheelCount: 2, wheel1: dy, wheel2: dx, wheel3: 0)!
    cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
    cg.setIntegerValueField(.scrollWheelEventMomentumPhase, value: momentum)
    cg.setIntegerValueField(.scrollWheelEventScrollCount, value: scrollCount)
    if let time {
        cg.timestamp = CGEventTimestamp(time * 1e9)
        if abs(NSEvent(cgEvent: cg)!.timestamp - time) > 0.001 {
            var info = mach_timebase_info()
            mach_timebase_info(&info)
            cg.timestamp = CGEventTimestamp(time * 1e9 * Double(info.denom) / Double(info.numer))
        }
    }
    return NSEvent(cgEvent: cg)!
}

func fingerWheel(_ finger: CGFloat, dy: Int32 = 0, phase: Int64, momentum: Int64 = 0, at nanoseconds: UInt64) -> NSEvent {
    wheel(dy: dy, dx: Int32(LoomView.isScrollInverted ? finger : -finger), phase: phase, momentum: momentum, at: (Double(nanoseconds) + 0.5) / 1e9)
}

func gesture(_ dy: Int32, phase: Int64 = 2, momentum: Int64 = 0) throws -> NSEvent { wheel(dy: dy, phase: phase, momentum: momentum) }

func continuousWheel(phase: Int64, y: Int32 = 0, momentum: Int64 = 0) throws -> NSEvent {
    wheel(dy: y, phase: phase, momentum: momentum)
}

class ClosureLink: NSObject {
    let action: () -> Void

    init(action: @escaping () -> Void) {
        self.action = action
    }
}

func pixels(_ image: CGImage) -> [UInt8] {
    let w = image.width, h = image.height
    let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    guard let data = ctx.makeImage()?.dataProvider?.data as Data? else { return [] }
    return [UInt8](data)
}

func natives(_ view: LoomView) -> [NSView] {
    var found: [NSView] = []
    view.runtime.root.forEachDescendant { e in
        if e.kind == .media, let v = view.nativeView(for: e) { found.append(v) }
    }
    return found
}

func event(_ dy: CGFloat, dx: CGFloat = 0, phase: Int64, momentum: Int64 = 0, scrollCount: Int64 = 0, continuous: Bool = true, at time: Double) throws -> NSEvent {
    wheel(dy: Int32(dy.rounded()), dx: Int32(dx.rounded()), phase: phase, momentum: momentum, scrollCount: scrollCount, lines: !continuous, at: time)
}

func swipe(_ sections: LoomSections, _ phase: Int64, finger: Int32) throws -> Bool {
    sections.handleScrollEvent(wheel(dx: LoomView.isScrollInverted ? finger : -finger, phase: phase))
}

class FramedBox: LoomHostFramedControl {
    let view = NSView()
    var slots: [CGRect] = []
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    func slotChanged(_ frame: CGRect) { slots.append(frame) }
}

func hit(_ container: NSView, _ p: CGPoint) -> NSView? {
    container.hitTest(container.convert(p, to: container.superview))
}

func settle() {
    for _ in 0..<3 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
}

func element(_ view: LoomView, id: String) -> Element { view.runtime.root.descendant(id: id)! }

func layer(_ view: LoomView, id: String) throws -> LoomLayer {
    if view.rustPage?.isLive == true { return try layer(view, id) }
    return try XCTUnwrap((view.runtime.root.style.id == id ? view.runtime.root : view.runtime.root.descendant(id: id))?.renderObject as? LoomLayer)
}

func text(_ view: LoomView) -> Element? {
    var out: Element?
    view.runtime.root.forEachDescendant { if $0.kind == .text, out == nil { out = $0 } }
    return out
}

func texts(_ view: LoomView) -> [String] {
    view.runtime.restoreDeferredFlush()
    var out: [String] = []
    view.runtime.root.forEachDescendant { if $0.kind == .text { out.append($0.style.text) } }
    return out
}

func segmentInteraction(_ view: LoomView, _ id: String = "tabs") throws -> (tracking: Bool, lifted: Bool, offset: Double, limit: Double) {
    let page = try XCTUnwrap(view.rustPage)
    page.flushPendingSync()
    var state = try XCTUnwrap(page.observe([.string("segmentInteraction"), .string(id)]))
    return try (XCTUnwrap(state.byte()) != 0, XCTUnwrap(state.byte()) != 0, XCTUnwrap(state.double()), XCTUnwrap(state.double()))
}

func segmentSelection(_ view: LoomView, _ id: String = "tabs") throws -> (index: Int?, frame: CGRect?, moving: Bool) {
    let page = try XCTUnwrap(view.rustPage)
    page.flushPendingSync()
    var state = try XCTUnwrap(page.observe([.string("segmentSelection"), .string(id)]))
    let index = try XCTUnwrap(state.count()), moving = try XCTUnwrap(state.byte())
    let frame = state.isAtEnd && index == 0 ? nil : try XCTUnwrap(state.rect())
    return (index == 0 ? nil : index - 1, frame, moving != 0)
}

func click(_ view: LoomView, _ p: CGPoint) {
    view.mouseDown(with: event(view, .leftMouseDown, p))
    view.mouseUp(with: event(view, .leftMouseUp, p))
}

func list(_ view: LoomView, _ name: String) -> [Value] {
    if case let .list(items)? = view.runtime.value(of: name) { return items }
    return []
}

func open(_ view: LoomView) {
    view.runtime.set("open", .bool(true))
    view.updateNow()
}

func close(_ view: LoomView) {
    view.runtime.set("open", .bool(false))
    view.updateNow()
}

func number(_ view: LoomView, _ name: String) -> Double {
    view.runtime.value(of: name)?.asDouble ?? -1
}

func fill(_ view: LoomView, _ id: String) throws -> CGColor? {
    (try XCTUnwrap(view.element(id: id)).renderObject as? CALayer)?.backgroundColor
}

func integer(_ view: LoomView, _ name: String) -> Int {
    view.runtime.value(of: name)?.asInt ?? -1
}

func color(_ red: CGFloat, _ green: CGFloat, _ blue: CGFloat, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: red, green: green, blue: blue, alpha: alpha)
}

func int(_ view: LoomView, _ name: String) -> Int { view.runtime.value(of: name)?.asInt ?? -1 }

func rows(_ list: Element) -> [Int: Element] {
    Dictionary(uniqueKeysWithValues: list.children.compactMap { row in row.locals.last?.asInt.map { ($0, row) } })
}

func document(_ source: String) throws -> Document {
    try Document(data: LoomCompiler.compile(source).encoded())
}

func pumpIdle(_ view: LoomView) {
    for _ in 0..<20 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002)) }
}

func layerBackedView() -> NSView {
    let view = NSView()
    view.wantsLayer = true
    return view
}

class EmptyControl: LoomNativeControl {
    let view = NSView()
    let followsAncestorOpacity: Bool
    let followsAncestorMotion: Bool
    let followsAncestorTransforms: Bool

    init(layerBacked: Bool = false, followsOpacity: Bool = false, followsMotion: Bool = false, followsTransforms: Bool = false) {
        followsAncestorOpacity = followsOpacity
        followsAncestorMotion = followsMotion
        followsAncestorTransforms = followsTransforms
        if layerBacked { view.wantsLayer = true }
    }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
}

final class ThemeRecordingControl: EmptyControl {
    var themes: [Bool] = []
    override func update(_ element: Element, theme: LoomTheme, animated: Bool) { themes.append(theme.isDark) }
}

class HostTextTestCase: XCTestCase {
    override func tearDown() {
        LoomHostText.shared.removeAll()
        super.tearDown()
    }
}

extension XCTestCase {
    func awaitMain(after seconds: Double? = nil) {
        let turned = expectation(description: "main queue")
        if let seconds { DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { turned.fulfill() } } else { DispatchQueue.main.async { turned.fulfill() } }
        wait(for: [turned], timeout: 10)
    }

    func hold<T>(_ old: T, _ new: T, _ write: @escaping (T) -> Void) {
        write(new)
        addTeardownBlock { write(old) }
    }

    func temporaryFolder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        return folder
    }
}

func textKitEditor(_ size: CGSize, font: NSFont = .systemFont(ofSize: 15), container: NSTextContainer? = nil, inset: CGSize? = nil) -> (editor: LoomTextKitEditor, view: LoomView, window: NSWindow) {
    let window = NSWindow(contentRect: NSRect(origin: NSPoint(x: 120, y: 140), size: size), styleMask: [.borderless], backing: .buffered, defer: true)
    let view = LoomView(document: Document(nodes: [Node(kind: .spacer)]), trust: .app, usesContextInk: true)
    view.frame = NSRect(origin: .zero, size: size)
    window.contentView?.addSubview(view)
    let editor = LoomTextKitEditor(attributes: [.font: font, .foregroundColor: NSColor.black], textContainer: container)
    editor.caretBlinkInterval = 0
    editor.isAutomaticSpellingCorrectionEnabled = false
    editor.isAutomaticQuoteSubstitutionEnabled = false
    editor.isAutomaticDashSubstitutionEnabled = false
    editor.isAutomaticTextReplacementEnabled = false
    if let inset { editor.textInset = inset }
    editor.attach(to: view)
    return (editor, view, window)
}

extension XCTestCase {
    func editorConfiguration(_ title: String, _ source: String, compiles: Bool = true) throws -> LoomEditorConfiguration {
        let suite = "loom.editor.tests." + UUID().uuidString, defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
        var config = LoomEditorConfiguration(title: title, source: source, context: LoomUIContext(theme: .light, localize: { $0 }))
        config.layoutStore = LoomEditorLayoutStore(defaults: defaults)
        config.compilesSource = compiles
        return config
    }
}
