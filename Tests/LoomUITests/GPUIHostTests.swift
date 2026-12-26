#if DEBUG && os(macOS)
import AppKit
import CoreImage
import Metal
import QuartzCore
import XCTest
@testable import LoomUI

private final class RecordingRenderer: ValueTransformer {
    var calls: [[Any]] = []
    var refuses = false
    var handle: UInt64 = 7

    override func transformedValue(_ value: Any?) -> Any? {
        guard let call = value as? [Any], let name = call.first as? String else { return nil }
        calls.append(call)
        return name == "create" ? NSNumber(value: handle) : NSNumber(value: !(refuses && name == "submit"))
    }

    func count(_ name: String) -> Int { calls.filter { $0.first as? String == name }.count }
}

private final class FrameWatcher: ValueTransformer {
    weak var frame: AnyObject?
    var sizes: [Int] = []
    var ready = true

    override func transformedValue(_ value: Any?) -> Any? {
        guard let call = value as? [Any], let name = call.first as? String else { return nil }
        if name == "submit" {
            let parts = call[2] as? [NSData] ?? []
            frame = parts.max { $0.length < $1.length }
            sizes.append(parts.reduce(0) { $0 + $1.length })
        }
        if name == "ready" { return NSNumber(value: ready) }
        return name == "create" ? NSNumber(value: UInt64(7)) : NSNumber(value: true)
    }
}

final class GPUIHostTests: XCTestCase {
    private func pixels(_ root: CALayer, side: Int) throws -> [UInt8] {
        let device = try XCTUnwrap(MTLCreateSystemDefaultDevice())
        let descriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: side, height: side, mipmapped: false)
        descriptor.usage = [.shaderRead, .renderTarget]
        descriptor.storageMode = .shared
        let texture = try XCTUnwrap(device.makeTexture(descriptor: descriptor))
        let queue = try XCTUnwrap(device.makeCommandQueue())
        let renderer = CARenderer(mtlTexture: texture, options: [kCARendererMetalCommandQueue: queue])
        renderer.layer = root
        renderer.bounds = CGRect(x: 0, y: 0, width: side, height: side)
        CATransaction.flush()
        renderer.beginFrame(atTime: CACurrentMediaTime(), timeStamp: nil)
        renderer.addUpdate(renderer.bounds)
        renderer.render()
        renderer.endFrame()
        let image = try XCTUnwrap(CIImage(mtlTexture: texture, options: [.colorSpace: NSNull()]))
        let context = CIContext(mtlDevice: device, options: [.workingColorSpace: NSNull(), .outputColorSpace: NSNull()])
        let commands = try XCTUnwrap(queue.makeCommandBuffer())
        commands.commit()
        commands.waitUntilCompleted()
        let drawn = try XCTUnwrap(context.createCGImage(image, from: image.extent))
        return Array(try XCTUnwrap(drawn.dataProvider?.data) as Data)
    }

    private func layeredWindow() throws -> (NSWindow, NSView) {
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120))
        addTeardownBlock { window.close() }
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        return (window, content)
    }

    private func use(_ renderer: ValueTransformer?) {
        let before = (LoomGPUIRenderer.shared, LoomGPUIHost.enabled, LoomFrameClock.assumeVisible)
        (LoomGPUIRenderer.shared, LoomGPUIHost.enabled, LoomFrameClock.assumeVisible) = (renderer, true, true)
        addTeardownBlock { (LoomGPUIRenderer.shared, LoomGPUIHost.enabled, LoomFrameClock.assumeVisible) = before }
    }

    func testTheMaskLeavesOnlyNativeRectsInBothGeometries() throws {
        for flipped in [false, true] {
            let root = CALayer()
            root.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
            root.isGeometryFlipped = flipped
            root.backgroundColor = NSColor.red.cgColor
            let native = CALayer()
            native.frame = CGRect(x: 4, y: 6, width: 10, height: 8)
            native.backgroundColor = NSColor.green.cgColor
            root.addSublayer(native)
            LoomGPUINativeMask().apply([native.frame], to: root, in: LoomGPUILayerEdit())
            let bytes = try pixels(root, side: 40)
            var green = 0, red = 0
            for i in stride(from: 0, to: bytes.count, by: 4) where bytes[i + 3] > 0 {
                if bytes[i + 1] > 200 { green += 1 } else { red += 1 }
            }
            XCTAssertEqual(green, 80)
            XCTAssertEqual(red, 0)
        }
    }

    func testNativeMaskRetainsHolesAcrossResizeAndReattachment() throws {
        for flipped in [false, true] {
            let root = CALayer()
            root.frame = CGRect(x: 0, y: 0, width: 40, height: 40)
            root.isGeometryFlipped = flipped
            root.backgroundColor = NSColor.red.cgColor
            let mask = LoomGPUINativeMask(), edit = LoomGPUILayerEdit()
            let first = CGRect(x: 4, y: 6, width: 10, height: 8)
            let second = CGRect(x: 22, y: 16, width: 6, height: 12)

            edit.scope { mask.apply([first, second], to: root, in: edit) }
            let layer = try XCTUnwrap(root.mask)
            let holes = try XCTUnwrap(layer.sublayers)
            XCTAssertEqual(holes.map(\.frame), [first, second])
            let initial = try pixels(root, side: 40)

            edit.scope { mask.apply([first, second], to: root, in: edit) }
            XCTAssertTrue(root.mask === layer)
            XCTAssertTrue(layer.sublayers?[0] === holes[0])
            XCTAssertTrue(layer.sublayers?[1] === holes[1])
            XCTAssertEqual(try pixels(root, side: 40), initial)

            edit.scope {
                edit.open()
                root.bounds = CGRect(x: -3, y: 2, width: 40, height: 40)
                mask.apply([second], to: root, in: edit)
            }
            XCTAssertEqual(layer.frame, root.bounds)
            XCTAssertEqual(layer.sublayers?.map(\.frame), [second])
            XCTAssertTrue(layer.sublayers?[0] === holes[0])
            XCTAssertNil(holes[1].superlayer)
            let resized = try pixels(root, side: 40)

            edit.scope { mask.remove() }
            XCTAssertNil(root.mask)
            edit.scope { mask.apply([second], to: root, in: edit) }
            XCTAssertTrue(root.mask === layer)
            XCTAssertTrue(layer.sublayers?[0] === holes[0])
            XCTAssertEqual(try pixels(root, side: 40), resized)

            let foreign = CALayer()
            root.mask = foreign
            mask.remove()
            XCTAssertTrue(root.mask === foreign)
        }
    }

    func testAWindowGetsOneSurfaceBelowItsContentAndSkipsUnchangedFrames() throws {
        let renderer = RecordingRenderer()
        use(renderer)
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120), style: [.titled])
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let button = NSButton(frame: CGRect(x: 20, y: 20, width: 60, height: 30))
        content.addSubview(button)
        window.orderFrontRegardless()
        LoomGPUIHost.attach(window)
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        surface.pass()
        content.superview?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        surface.pass()
        surface.pass()
        let root = try XCTUnwrap(content.layer)
        let siblings = try XCTUnwrap(root.superlayer?.sublayers)
        let index = try XCTUnwrap(siblings.firstIndex { $0 === root })
        XCTAssertTrue(siblings[index - 1] is LoomGPUISurfaceLayer)
        XCTAssertEqual((siblings[index - 1] as? LoomGPUISurfaceLayer)?.colorspace, CGColorSpace(name: CGColorSpace.sRGB))
        XCTAssertNotNil(root.mask)
        XCTAssertTrue(content.superview?.hitTest(CGPoint(x: 30, y: 30)) === button)
        XCTAssertEqual(renderer.count("create"), 1)
        XCTAssertEqual(renderer.count("submit"), 1)
        XCTAssertEqual(surface.submissions, 1)
        window.close()
        XCTAssertEqual(renderer.count("destroy"), 1)
        XCTAssertNil(root.mask)
    }

    func testClosingARetainedWindowReleasesTheMirrorUntilItReopens() throws {
        _ = NSApplication.shared
        let before = (LoomGPUIRenderer.shared, LoomGPUIHost.enabled, LoomFrameClock.assumeVisible, GPUIMirror.makeHook)
        let renderer = RecordingRenderer()
        var mirrors = 0
        LoomGPUIRenderer.shared = renderer
        LoomGPUIHost.enabled = true
        LoomFrameClock.assumeVisible = true
        GPUIMirror.makeHook = {
            mirrors += 1
            return before.3()
        }
        defer {
            (LoomGPUIRenderer.shared, LoomGPUIHost.enabled, LoomFrameClock.assumeVisible, GPUIMirror.makeHook) = before
        }
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120), style: [.titled])
        defer { window.close() }
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        func open() {
            window.orderFrontRegardless()
            content.superview?.wantsLayer = true
            content.superview?.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            LoomGPUIHost.attach(window)
        }
        open()
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        surface.pass()
        XCTAssertTrue(surface.showsFrames)
        XCTAssertTrue(surface.keepsClock)
        weak var mirror = surface.backend?.mirror
        XCTAssertNotNil(mirror)
        let initial = mirrors
        XCTAssertGreaterThan(initial, 0)
        window.close()
        XCTAssertFalse(surface.showsFrames)
        XCTAssertFalse(surface.keepsClock)
        XCTAssertNil(mirror)
        XCTAssertEqual(mirrors, initial)
        surface.release()
        surface.pass(at: 2)
        XCTAssertEqual(mirrors, initial)
        XCTAssertEqual(renderer.count("destroy"), 1)

        open()
        XCTAssertTrue(LoomGPUIHost.surface(for: window) === surface)
        surface.pass(at: 3)
        XCTAssertTrue(surface.showsFrames)
        XCTAssertEqual(mirrors, initial + 1)
        XCTAssertEqual(renderer.count("create"), 2)
        XCTAssertEqual(renderer.count("submit"), 2)
        window.close()
        XCTAssertEqual(renderer.count("destroy"), 2)
        XCTAssertEqual(mirrors, initial + 1)
    }

    func testARefusedFrameReplacesTheSurfaceAndWhatItHolds() throws {
        let renderer = RecordingRenderer()
        use(renderer)
        let (window, content) = try layeredWindow()
        window.orderFrontRegardless()
        LoomGPUIHost.attach(window)
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        surface.pass(at: 1)
        content.superview?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        surface.pass(at: 2)
        let box = CALayer()
        box.frame = CGRect(x: 10, y: 10, width: 32, height: 32)
        box.backgroundColor = NSColor.red.cgColor
        content.layer?.addSublayer(box)
        renderer.refuses = true
        surface.pass(at: 3)
        XCTAssertEqual(renderer.count("destroy"), 1)
        renderer.refuses = false
        surface.pass(at: 4)
        XCTAssertEqual(renderer.count("create"), 2)
        XCTAssertTrue(surface.showsFrames)
        XCTAssertNotNil(content.layer?.mask)
        let other = CALayer()
        other.frame = CGRect(x: 60, y: 10, width: 32, height: 32)
        other.backgroundColor = NSColor.blue.cgColor
        content.layer?.addSublayer(other)
        renderer.refuses = true
        surface.pass(at: 5)
        renderer.handle = 0
        surface.pass(at: 6)
        XCTAssertFalse(surface.showsFrames)
        XCTAssertNil(content.layer?.mask)
    }

    private func mirroredBox() -> (target: GPUIWindowMirror.Target, box: CALayer) {
        _ = NSApplication.shared
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 80, height: 80), deferred: true)
        let frame = CALayer(), root = CALayer(), box = CALayer()
        for layer in [frame, root, box] { layer.frame = CGRect(x: 0, y: 0, width: 80, height: 80) }
        box.delegate = LoomActionlessDelegate.shared
        box.backgroundColor = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        root.addSublayer(box)
        frame.addSublayer(root)
        return (GPUIWindowMirror.Target(window: window, root: root, frame: frame), box)
    }

    func testARestingMirrorKeepsItsLayerAndMakesANewSurfaceForTheNextFrame() throws {
        let before = LoomGPUIRenderer.shared
        let renderer = RecordingRenderer()
        LoomGPUIRenderer.shared = renderer
        defer { LoomGPUIRenderer.shared = before }
        let target = mirroredBox().target
        let mirror = GPUIWindowMirror()
        _ = mirror.present(target, at: 0, ticking: false, stop: {})
        let layer = try XCTUnwrap(target.frame.sublayers?.first { $0 is LoomGPUISurfaceLayer })
        let mask = try XCTUnwrap(target.root.mask)
        let calls = renderer.calls.count
        mirror.rest()
        mirror.rest()
        XCTAssertEqual(renderer.calls.dropFirst(calls).map { $0.first as? String }, ["resize", "destroy"])
        XCTAssertFalse(mirror.showsFrames)
        XCTAssertTrue(layer.superlayer === target.frame)
        XCTAssertTrue(target.root.mask === mask)
        guard case .presented(changed: true, animates: false) = mirror.present(target, at: 1, ticking: false, stop: {}) else { return XCTFail("The mirror did not draw again") }
        XCTAssertEqual(renderer.count("create"), 2)
        XCTAssertEqual(renderer.count("submit"), 2)
        XCTAssertEqual(target.frame.sublayers?.filter { $0 is LoomGPUISurfaceLayer }.count, 1)
        mirror.release()
    }

    func testARestingMirrorShowsItsLastFrameUntilTheNextOne() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["LOOM_GPUI_BUNDLE"] == nil, "needs LOOM_GPUI_BUNDLE")
        try XCTSkipIf(MTLCreateSystemDefaultDevice() == nil, "needs Metal")
        let (target, box) = mirroredBox()
        let mirror = GPUIWindowMirror()
        let red: [UInt8] = [255, 0, 0, 255], blue: [UInt8] = [0, 0, 255, 255]
        let deadline = Date().addingTimeInterval(10)
        var shown: [UInt8] = []
        _ = mirror.present(target, at: 0, ticking: false, stop: {})
        while shown != red, Date() < deadline { shown = Array(try pixels(target.frame, side: 80).prefix(4)) }
        XCTAssertEqual(shown, red)
        mirror.rest()
        let barrier = try XCTUnwrap(LoomGPUIRenderer.call(["create", LoomGPUISurfaceLayer(), 1, 1, 1.0]) as? NSNumber)
        XCTAssertTrue(LoomGPUIRenderer.succeeds(["destroy", barrier]))
        box.backgroundColor = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)
        XCTAssertEqual(Array(try pixels(target.frame, side: 80).prefix(4)), red)
        _ = mirror.present(target, at: 1, ticking: false, stop: {})
        while shown == red, Date() < deadline { shown = Array(try pixels(target.frame, side: 80).prefix(4)) }
        XCTAssertEqual(shown, blue)
        mirror.release()
    }

    func testAHiddenWindowFreesItsSurfaceByItselfAndDrawsAgainWhenItComesBack() throws {
        _ = NSApplication.shared
        let renderer = RecordingRenderer()
        use(renderer)
        let driven = LoomGPUIHost.driven
        LoomGPUIHost.driven = false
        defer { LoomGPUIHost.driven = driven }
        func run(until done: () -> Bool) {
            let deadline = Date().addingTimeInterval(10)
            repeat { RunLoop.main.run(until: Date().addingTimeInterval(0.25)) } while !done() && Date() < deadline
        }
        func calls(_ name: String, of handle: UInt64) -> Int {
            renderer.calls.filter { $0.first as? String == name && ($0[1] as? NSNumber)?.uint64Value == handle }.count
        }
        func open(as handle: UInt64) throws -> (window: NSWindow, surface: LoomGPUIWindowSurface) {
            let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120))
            try XCTUnwrap(window.contentView).wantsLayer = true
            renderer.handle = handle
            window.orderFrontRegardless()
            LoomGPUIHost.attach(window)
            let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
            run { surface.showsFrames && calls("submit", of: handle) > 0 }
            return (window, surface)
        }
        let hidden = try open(as: 7), visible = try open(as: 8)
        defer {
            hidden.window.close()
            visible.window.close()
        }
        let frame = try XCTUnwrap(hidden.window.contentView?.layer?.superlayer)
        let layer = try XCTUnwrap(frame.sublayers?.first { $0 is LoomGPUISurfaceLayer })
        XCTAssertTrue(hidden.surface.showsFrames)
        XCTAssertTrue(visible.surface.showsFrames)

        hidden.window.orderOut(nil)
        run { !hidden.surface.showsFrames }
        XCTAssertFalse(hidden.surface.showsFrames)
        XCTAssertEqual(calls("destroy", of: 7), 1)
        XCTAssertTrue(layer.superlayer === frame)
        XCTAssertTrue(visible.surface.showsFrames)
        XCTAssertEqual(calls("destroy", of: 8), 0)

        renderer.handle = 9
        hidden.window.orderFrontRegardless()
        run { calls("submit", of: 9) > 0 }
        XCTAssertTrue(hidden.surface.showsFrames)
        XCTAssertGreaterThan(calls("submit", of: 9), 0)
        XCTAssertTrue(layer.superlayer === frame)
        XCTAssertEqual(calls("destroy", of: 8), 0)
        XCTAssertEqual(renderer.count("create"), 3)
    }

    func testAStillWindowSubmitsNothingAndStopsItsClock() throws {
        use(RecordingRenderer())
        let (window, content) = try layeredWindow()
        let box = CALayer()
        box.delegate = LoomActionlessDelegate.shared
        box.frame = CGRect(x: 20, y: 10, width: 60, height: 40)
        box.backgroundColor = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        content.layer?.addSublayer(box)
        window.orderFrontRegardless()
        LoomGPUIHost.attach(window)
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        func settle() {
            let deadline = Date().addingTimeInterval(5)
            repeat { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) } while surface.keepsClock && Date() < deadline
        }
        settle()
        XCTAssertFalse(surface.keepsClock)
        let still = surface.submissions
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        XCTAssertEqual(surface.submissions, still)
        XCTAssertFalse(surface.keepsClock)
        let slide = CABasicAnimation("position.x", from: 90, seconds: 0.3)
        box.add(slide, forKey: "slide")
        CATransaction.flush()
        surface.pass()
        XCTAssertTrue(surface.keepsClock)
        settle()
        XCTAssertFalse(surface.keepsClock)
        XCTAssertGreaterThan(surface.submissions, still + 2)
    }

    func testAFrameWithPixelsIsReleasedOnceItIsSubmitted() throws {
        let renderer = FrameWatcher()
        use(renderer)
        let (window, content) = try layeredWindow()
        let context = try XCTUnwrap(CGContext(data: nil, width: 64, height: 64, bitsPerComponent: 8, bytesPerRow: 256,
                                              space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let layer = CALayer()
        layer.frame = CGRect(x: 10, y: 10, width: 32, height: 32)
        layer.contents = context.makeImage()
        content.layer?.addSublayer(layer)
        window.orderFrontRegardless()
        LoomGPUIHost.attach(window)
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        surface.pass(at: 1)
        content.superview?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        autoreleasepool {
            surface.pass(at: 2)
            XCTAssertEqual(renderer.sizes.count, 1)
            XCTAssertNil(renderer.frame)
            surface.pass(at: 3)
            surface.pass(at: 4)
            XCTAssertEqual(renderer.sizes.count, 1)
            layer.frame.origin.x += 5
            surface.pass(at: 5)
        }
        XCTAssertEqual(renderer.sizes.count, 2)
        XCTAssertGreaterThan(try XCTUnwrap(renderer.sizes.first), 64 * 64 * 4)
        XCTAssertLessThan(try XCTUnwrap(renderer.sizes.last), 64 * 64 * 4)
    }

    func testFramesWaitWhileTheRendererIsBehind() throws {
        let renderer = FrameWatcher()
        use(renderer)
        let (window, content) = try layeredWindow()
        let layer = CALayer()
        layer.backgroundColor = NSColor.red.cgColor
        layer.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        content.layer?.addSublayer(layer)
        window.orderFrontRegardless()
        LoomGPUIHost.attach(window)
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        surface.pass(at: 1)
        content.superview?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        surface.pass(at: 2)
        XCTAssertEqual(surface.submissions, 1)
        renderer.ready = false
        for step in 0 ..< 5 {
            layer.frame.origin.x = CGFloat(10 + step)
            surface.pass(at: Double(3 + step))
        }
        XCTAssertEqual(surface.submissions, 1)
        renderer.ready = true
        surface.pass(at: 8)
        surface.pass(at: 9)
        XCTAssertEqual(surface.submissions, 2)
        XCTAssertEqual(renderer.sizes.count, 2)
    }

    func testDestroyedSurfacesReleaseTheirMetalLayersBeforeTheNextCreateReturns() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["LOOM_GPUI_BUNDLE"] == nil, "needs LOOM_GPUI_BUNDLE")
        try XCTSkipIf(MTLCreateSystemDefaultDevice() == nil, "needs Metal")
        let renderer = try XCTUnwrap(LoomGPUIRenderer.shared)
        let retired = NSHashTable<CAMetalLayer>.weakObjects()
        for _ in 0..<5 {
            try autoreleasepool {
                let layer = CAMetalLayer()
                let handle = try XCTUnwrap(renderer.transformedValue(["create", layer, 64, 64, 1]) as? NSNumber)
                XCTAssertNotEqual(handle.uint64Value, 0)
                XCTAssertTrue(retired.allObjects.isEmpty)
                retired.add(layer)
                XCTAssertEqual(renderer.transformedValue(["destroy", handle]) as? Bool, true)
                CATransaction.flush()
            }
        }
    }

    func testEmptyLayersShowTheWindowBackgroundOffscreen() throws {
        try XCTSkipIf(MTLCreateSystemDefaultDevice() == nil, "needs Metal")
        hold(LoomGPUIHost.enabled, false) { LoomGPUIHost.enabled = $0 }
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        defer { window.close() }
        window.backgroundColor = NSColor(srgbRed: 0, green: 1, blue: 0, alpha: 1)
        window.contentView?.wantsLayer = true
        let image = try XCTUnwrap(LoomHeadless.image(of: window))
        let bytes = try XCTUnwrap(image.dataProvider?.data) as Data
        XCTAssertEqual(Array(bytes.prefix(4)), [0, 255, 0, 255])
    }

    func testReleasingAWindowMirrorCommitsTheRemovalOfItsSurfaceLayer() throws {
        _ = NSApplication.shared
        let before = LoomGPUIRenderer.shared
        let renderer = RecordingRenderer()
        LoomGPUIRenderer.shared = renderer
        defer { LoomGPUIRenderer.shared = before }
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 80, height: 60), deferred: true)
        let frame = CALayer()
        let root = CALayer()
        root.frame = CGRect(x: 0, y: 0, width: 80, height: 60)
        frame.addSublayer(root)
        let mirror = GPUIWindowMirror()
        _ = mirror.present(GPUIWindowMirror.Target(window: window, root: root, frame: frame), at: 0, ticking: false, stop: {})
        XCTAssertEqual(renderer.count("create"), 1)
        XCTAssertEqual(frame.sublayers?.contains { $0 is LoomGPUISurfaceLayer }, true)
        CATransaction.flush()
        let pending = "LoomPendingTransaction"
        CATransaction.setValue(true, forKey: pending)
        GPUIWindowMirror().release()
        XCTAssertNotNil(CATransaction.value(forKey: pending))
        mirror.release()
        XCTAssertNil(CATransaction.value(forKey: pending))
        XCTAssertEqual(frame.sublayers?.contains { $0 is LoomGPUISurfaceLayer }, false)
        XCTAssertEqual(renderer.count("destroy"), 1)
        let calls = renderer.calls.count
        mirror.release()
        XCTAssertEqual(renderer.calls.count, calls)
    }

    func testAClosedWindowReleasesItsSurfaceLayer() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["LOOM_GPUI_BUNDLE"] == nil, "needs LOOM_GPUI_BUNDLE")
        use(LoomGPUIRenderer.shared)
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120), style: [.titled])
        weak var layer: CALayer?
        try autoreleasepool {
            window.contentView?.wantsLayer = true
            window.orderFrontRegardless()
            window.displayIfNeeded()
            LoomGPUIHost.attach(window)
            let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
            surface.pass(at: 0)
            layer = window.contentView?.layer?.superlayer?.sublayers?.first { $0 is LoomGPUISurfaceLayer }
            XCTAssertNotNil(layer)
            window.setContentSize(CGSize(width: 260, height: 160))
            surface.pass(at: 1)
            XCTAssertEqual(surface.submissions, 2)
            window.close()
        }
        let barrier = try XCTUnwrap(LoomGPUIRenderer.call(["create", LoomGPUISurfaceLayer(), 1, 1, 1.0]) as? NSNumber)
        CATransaction.flush()
        XCTAssertNil(layer)
        XCTAssertTrue(LoomGPUIRenderer.succeeds(["destroy", barrier]))
    }

    func testARealFrameMatchesCoreAnimationOffscreen() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["LOOM_GPUI_BUNDLE"] == nil, "needs LOOM_GPUI_BUNDLE")
        let before = (LoomGPUIHost.enabled, LoomFrameClock.assumeVisible)
        LoomFrameClock.assumeVisible = true
        defer { (LoomGPUIHost.enabled, LoomFrameClock.assumeVisible) = before }
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 120))
        window.backgroundColor = .white
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        let box = CALayer()
        box.frame = CGRect(x: 20, y: 10, width: 60, height: 40)
        box.backgroundColor = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        content.layer?.addSublayer(box)
        window.orderFrontRegardless()
        content.superview?.wantsLayer = true
        window.displayIfNeeded()
        CATransaction.flush()
        LoomGPUIHost.enabled = false
        let reference = try XCTUnwrap(LoomHeadless.image(of: window))
        LoomGPUIHost.enabled = true
        LoomGPUIHost.attach(window)
        let surface = try XCTUnwrap(LoomGPUIHost.surface(for: window))
        surface.pass()
        XCTAssertTrue(surface.showsFrames)
        XCTAssertEqual(surface.submissions, 1)
        let mask = try XCTUnwrap(content.layer?.mask)
        XCTAssertTrue(mask.sublayers?.isEmpty ?? true)
        let drawn = try XCTUnwrap(LoomHeadless.image(of: window))
        let a = Array(try XCTUnwrap(reference.dataProvider?.data) as Data), b = Array(try XCTUnwrap(drawn.dataProvider?.data) as Data)
        XCTAssertEqual(a.count, b.count)
        XCTAssertEqual(Array(a.prefix(4)), [255, 255, 255, 255])
        XCTAssertEqual(Array(b.prefix(4)), [255, 255, 255, 255])
        XCTAssertLessThan(zip(a, b).filter { abs(Int($0) - Int($1)) > 8 }.count, 200)
        XCTAssertGreaterThan(b.indices.filter { $0 % 4 == 2 && b[$0] > 200 && b[$0 - 1] < 60 && b[$0 - 2] < 60 }.count, 9000)
        window.close()
    }
}
#endif
