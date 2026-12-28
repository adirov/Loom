#if (DEBUG || LOOM_BENCH) && os(macOS)
import AppKit

final class LoomGPUISurfaceLayer: CAMetalLayer {
    override func action(forKey event: String) -> CAAction? { NSNull() }

    override func nextDrawable() -> CAMetalDrawable? {
        let drawable = super.nextDrawable()
        if #available(macOS 10.15.4, *), let onPresent = LoomBenchDriver.onPresent { drawable?.addPresentedHandler { onPresent($0.presentedTime) } }
        return drawable
    }
}

final class LoomGPUIPlainLayer: LoomActionlessCALayer {}

private struct LoomGPUINativeMaskLayer: GPUINativeMaskBackend {
    private let layer = LoomGPUIPlainLayer()

    var frame: CGRect { layer.frame }
    var holes: [CALayer] { layer.sublayers ?? [] }
    var owner: CALayer? { layer.superlayer }

    func resize(bounds: CGRect, position: CGPoint) {
        layer.bounds = bounds
        layer.position = position
    }

    func addHole() -> CALayer {
        let hole = LoomGPUIPlainLayer()
        hole.backgroundColor = CGColor(gray: 0, alpha: 1)
        layer.addSublayer(hole)
        return hole
    }

    func removeHole(_ hole: CALayer) { hole.removeFromSuperlayer() }
    func place(_ hole: CALayer, at frame: CGRect) { hole.frame = frame }
    func isAttached(to root: CALayer) -> Bool { root.mask === layer }
    func attach(to root: CALayer) { root.mask = layer }
    func detach(from root: CALayer) { root.mask = nil }
}

final class LoomGPUINativeMask {
    private var mask = GPUINativeMask(LoomGPUINativeMaskLayer())

    func apply(_ natives: [CGRect], to root: CALayer, in edit: LoomGPUILayerEdit) {
        mask.apply(natives, to: root, bounds: root.bounds, edit: edit.open)
    }

    func remove() { mask.remove() }
}

final class GPUIWindowMirror: GPUIWindowBackend {
    struct Target {
        let window: NSWindow
        let root: CALayer
        let frame: CALayer
    }

    private let surfaceLayer = GPUIWindowMirror.makeSurfaceLayer()
    private let mask = LoomGPUINativeMask()
    let mirror = GPUIMirror()
    private weak var root: CALayer?
    private var clock: LoomFrameClock?
    private(set) var handle: NSNumber?
    private var geometry: GPUIWindowGeometry?
    private var isShown = false
    private var stillFrames = 0
    private var log = GPUIFrameLog()
    var submitSeconds = 0.0
    var showsFrames: Bool { handle != nil }

    static func visibleTarget(for window: NSWindow) -> Target? {
        guard window.isVisible, !window.isMiniaturized, LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible),
              let content = window.contentView, let root = content.layer else { return nil }
        if root.superlayer == nil { content.superview?.wantsLayer = true }
        guard let frame = root.superlayer else { return nil }
        return Target(window: window, root: root, frame: frame)
    }

    static func isOrderedOut(_ window: NSWindow) -> Bool { !window.isVisible && !window.isMiniaturized }

    private static func makeSurfaceLayer() -> LoomGPUISurfaceLayer {
        let layer = LoomGPUISurfaceLayer()
        layer.isOpaque = false
        layer.anchorPoint = .zero
        layer.colorspace = LoomRasterSpace.sRGB
        return layer
    }

    func release() {
        clock = nil
        mask.remove()
        if surfaceLayer.superlayer != nil {
            surfaceLayer.removeFromSuperlayer()
            CATransaction.flush()
        }
        if let handle { _ = LoomGPUIRenderer.call(["destroy", handle]) }
        handle = nil
        stillFrames = 0
        surfaceLayer.drawableSize = CGSize(width: 1, height: 1)
    }

    func rest() {
        guard let handle else { return }
        _ = LoomGPUIRenderer.call(["resize", handle, 1, 1, 1.0])
        dropSurface()
    }

    private func dropSurface() {
        if let handle { _ = LoomGPUIRenderer.call(["destroy", handle]) }
        handle = nil
        isShown = false
        stillFrames = 0
        mirror.reset()
    }

    func startClock(_ tick: @escaping () -> Void) -> (() -> Void)? {
        clock?.add(maxFps: 0) { _ in tick() }
    }

    func present(_ target: Target, at driven: Double?, ticking: Bool, stop: () -> Void) -> GPUIWindowFrame {
        mirror.resources.edit.scope { show(target, at: driven, ticking: ticking, stop: stop, in: mirror.resources.edit) }
    }

    private func show(_ target: Target, at driven: Double?, ticking: Bool, stop: () -> Void, in edit: LoomGPUILayerEdit) -> GPUIWindowFrame {
        let root = target.root
        let changedRoot = self.root !== root
        if changedRoot {
            guard let content = target.window.contentView else { return .unavailable }
            edit.open()
            mask.remove()
            self.root = root
            stop()
            clock = LoomFrameClock(view: content)
        }
        if let status = place(target, in: edit) { return status }
        guard let handle, let geometry, LoomGPUIRenderer.isReady(handle) else { return .waiting }
        let time = driven ?? (ticking && !changedRoot ? clock?.frameTarget ?? CACurrentMediaTime() : CACurrentMediaTime())
        if !isShown { mirror.encodeAgain() }
        let frame = mirror.frame(root: root, size: root.bounds.size, scale: geometry.scale, time: time)
        let changed = !isShown || !frame.isUnchanged
        if changed {
            stillFrames = 0
            let started = CACurrentMediaTime()
            let accepted = LoomGPUIRenderer.succeeds(["submit", handle, frame.parts])
            submitSeconds = CACurrentMediaTime() - started
            guard accepted else {
                NSLog("Loom GPUI: the renderer refused a frame of %d bytes", frame.byteCount)
                dropSurface()
                return .refused
            }
            isShown = true
        } else {
            stillFrames += 1
            if stillFrames == 2 {
                _ = LoomGPUIRenderer.call(["idle", handle, false])
            } else if stillFrames == 18 {
                _ = LoomGPUIRenderer.call(["idle", handle, true])
            }
        }
        if GPUIFrameLog.enabled { log.add(mirror.statistics, mirror.resources, submit: submitSeconds, bytes: frame.byteCount, surface: handle) }
        mask.apply(frame.natives, to: root, in: edit)
        return .presented(changed: changed, animates: frame.animates)
    }

    private func place(_ target: Target, in edit: LoomGPUILayerEdit) -> GPUIWindowFrame? {
        let root = target.root
        let frameLayer = target.frame
        let scale = target.window.backingScaleFactor
        let siblings = frameLayer.sublayers ?? []
        let index = siblings.firstIndex { $0 === root } ?? 0
        if index == 0 || siblings[index - 1] !== surfaceLayer {
            edit.open()
            frameLayer.insertSublayer(surfaceLayer, below: root)
        }
        if surfaceLayer.frame != root.frame {
            edit.open()
            surfaceLayer.frame = root.frame
        }
        guard let next = GPUIWindowGeometry(size: root.bounds.size, scale: scale) else { return .unavailable }
        if handle != nil, geometry == next { return nil }
        edit.open()
        surfaceLayer.contentsScale = scale
        let arguments: [Any] = [next.width, next.height, Double(scale)]
        if let handle {
            guard LoomGPUIRenderer.succeeds(["resize", handle] + arguments) else { return .unavailable }
        } else {
            let made = LoomGPUIRenderer.call(["create", surfaceLayer] + arguments) as? NSNumber
            guard let made, made.uint64Value != 0 else {
                NSLog("Loom GPUI: no surface for a window, it stays on Core Animation")
                if let content = target.window.contentView { DispatchQueue.main.async { LoomGPUIHost.returnToPictures(content) } }
                return .failed
            }
            handle = made
        }
        geometry = next
        isShown = false
        stillFrames = 0
        return nil
    }
}

extension LoomGPUIHost {
    private static let afterCommit = 2_000_001
    private static var observer: CFRunLoopObserver?
    private static var closing: NSObjectProtocol?

    static func attach(_ window: NSWindow) {
        guard enabled, surfaces[ObjectIdentifier(window)]?.window !== window else { return }
        guard LoomGPUIRenderer.shared != nil else {
            if GPUIText.enabled, let content = window.contentView { DispatchQueue.main.async { returnToPictures(content) } }
            return
        }
        surfaces[ObjectIdentifier(window)] = LoomGPUIWindowSurface(window: window)
        guard observer == nil else { return }
        observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, afterCommit) { _, _ in pass() }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        closing = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: nil, queue: nil) { note in
            guard let window = note.object as? NSWindow else { return }
            surfaces[ObjectIdentifier(window)]?.release()
        }
    }

    static func returnToPictures(_ content: NSView) {
        GPUIText.enabled = false
        GPUIFlatScene.enabled = false
        func visit(_ view: NSView) {
            if let view = view as? LoomView {
                #if !LOOM_NO_SWIFT_ENGINE
                if view.rustPage?.isLive != true { view.renderer.rescale(view.runtime.root) }
                #endif
                view.update(force: true)
            }
            view.subviews.forEach(visit)
        }
        visit(content)
    }

    static func surface(for window: NSWindow) -> LoomGPUIWindowSurface? { surfaces[ObjectIdentifier(window)] }
}
#endif
