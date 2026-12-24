import Foundation
import LoomCore

public final class LoomOverlayWindow: LoomOverlayPanel {
    public let view: LoomView

    public static func spanning(_ rects: [CGRect]) -> CGRect { OverlayFrame.span(rects).integral }

    public static var reducesMotion: () -> Bool {
        get { LoomWindowPop.reducesMotion }
        set { LoomWindowPop.reducesMotion = newValue }
    }

    public static func commonScreen(_ rects: [CGRect], screens: [CGRect]? = nil) -> CGRect? {
        OverlayFrame.screen(holding: rects, of: screens ?? LoomScreens.frames)
    }

    public static func screenFrame(spanning rects: [CGRect], margin: CGFloat = 0, screens: [CGRect]? = nil) -> CGRect? {
        OverlayFrame.onScreen(spanning: rects, margin: margin, screens: screens ?? LoomScreens.frames)
    }

    public static func beforeNextWait(_ body: @escaping () -> Void) {
        var pending: (() -> Void)? = body
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue, false, 1_999_999) { _, _ in
            autoreleasepool {
                let run = pending
                pending = nil
                run?()
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    public init(document: Document, screenFrame: CGRect, level: Level = LoomOverlayPanel.standardLevel, theme: LoomTheme = .light,
                initialState: [String: Value] = [:], images: LoomImageSource? = nil, media: LoomNativeControlFactory? = nil,
                layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .user) {
        view = LoomView(document: document, theme: theme, initialState: initialState, frame: CGRect(origin: .zero, size: screenFrame.size),
                        images: images, media: media, layers: layers, trust: trust)
        view.hostHitTest = { _, _ in nil }
        view.backgroundToken = "clear"
        view.acceptsFocus = false
        super.init(content: view, screenFrame: screenFrame, level: level)
    }

    public override func update() { view.updateNow() }

    public override func stopFollowing(_ hosted: LoomKeyframeTarget) { view.stopMirroringKeyframes(onto: hosted) }

    public func rect(ofElement id: String) -> CGRect? {
        view.element(id: id).map { view.rect(of: $0) }
    }

    public func borrow(_ hosted: LoomHost & LoomKeyframeTarget, into id: String, completion: (() -> Void)? = nil) {
        view.updateNow()
        borrow(hosted, at: rect(ofElement: id) ?? hosted.frame)
        view.mirrorKeyframes(of: id, onto: hosted, holdsLastFrame: true, completion: completion)
    }

    public func mirror(_ id: String, onto target: LoomKeyframeTarget, completion: (() -> Void)? = nil) {
        view.mirrorKeyframes(of: id, onto: target, completion: completion)
    }

    public func finish() {
        giveBackAll()
        view.forgetKeyframeMirrors()
        takeDown()
    }

    public func close() {
        giveBackAll()
        for mirror in view.keyframeMirrors {
            if let target = mirror.target { view.stopMirroringKeyframes(onto: target) }
        }
        takeDown()
    }
}

extension LoomSnapshotImages {
    public static func capture(_ view: LoomHost, maximumPointSize: CGFloat? = nil, scale requestedScale: CGFloat? = nil) -> CGImage? {
        let size = view.bounds.size
        guard let scale = captureScale(of: size, maximumPointSize: maximumPointSize, requested: requestedScale, window: view.hostScale) else { return nil }
        if let layer = view.hostLayer {
            return LoomRaster.capture(size: size, scale: scale, flipped: layer.contentsAreFlipped() || view.hostIsFlipped) { layer.render(in: $0) }
        }
        guard let pixels = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale),
              let image = view.displayedImage() else { return nil }
        let frame = CGRect(x: 0, y: 0, width: pixels.width, height: pixels.height)
        return LoomRaster.image(in: frame, scale: 1, flipped: false, space: LoomRasterSpace.sRGB) { $0.draw(image, in: frame) }
    }
}

final class LoomOverlayLayer: CALayer {
    override func action(forKey event: String) -> CAAction? { NSNull() }
}

extension LoomView {
    var effectsHost: CALayer? { layer }

    func finishOverlay(after duration: Double, _ work: @escaping () -> Void) {
        #if DEBUG || LOOM_TEST_CLOCK
        if frameClock?.manual == true {
            var elapsed = 0.0
            var cancel: (() -> Void)?
            var done = false
            cancel = loomFrames(maxFps: 0) { dt in
                guard !done else { return }
                elapsed += dt
                if elapsed >= duration - 1e-6 {
                    done = true
                    cancel?()
                    work()
                }
            }
            return
        }
        #endif
        DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: work)
    }
}

extension LoomParabola {
    static func hold(_ layer: CALayer, on flight: OverlayEffectPlan.Flight, for duration: Double, in container: CALayer) {
        animate(layer, from: flight.from, to: flight.to, duration: duration, elevation: flight.elevation, peak: flight.scale,
                begin: container.convertTime(CACurrentMediaTime(), from: nil), removeOnCompletion: false)
    }

    @discardableResult
    public static func animate(_ layer: CALayer, fromPoint: CGPoint, toPoint: CGPoint, in window: LoomHostWindow, completion: ((Bool) -> Void)? = nil, duration: Double = 0.2) -> LoomPresentationHost {
        let overlay = LoomPresentationHost(frame: CGRect(origin: .zero, size: window.frame.size))
        window.cover(with: overlay)
        let from = overlay.convert(fromPoint, from: nil)
        let to = overlay.convert(toPoint, from: nil)
        layer.removeFromSuperlayer()
        layer.frame.origin = CGPoint(x: to.x - layer.frame.width / 2, y: to.y - layer.frame.height / 2)
        overlay.layer?.addSublayer(layer)
        animate(layer, from: from, to: to, duration: duration) { [weak overlay] completed in
            CATransaction.begin()
            completion?(completed)
            CATransaction.commit()
            DispatchQueue.main.async { overlay?.removeFromSuperview() }
        }
        return overlay
    }

    public static func animate(_ flying: CALayer, from: CGPoint, to: CGPoint, duration: Double, elevation: CGFloat = 50,
                               peak: Double = 2, begin: CFTimeInterval = 0, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        let path = points(from: from, to: to, elevation: elevation)
        let move = CAKeyframeAnimation(keyPath: "position")
        move.values = path.map { NSValue(point: $0) }
        move.duration = duration
        move.calculationMode = .linear
        move.timingFunction = CAMediaTimingFunction(name: .linear)
        move.beginTime = begin
        move.fillMode = .both
        move.isRemovedOnCompletion = removeOnCompletion
        move.delegate = completion.map(LoomAnimationCompletion.init)
        flying.add(move, forKey: "position")
        if peak != 1 {
            let grow = CABasicAnimation(keyPath: "transform.scale")
            grow.fromValue = 1
            grow.toValue = peak
            grow.duration = duration / 2
            grow.autoreverses = true
            grow.timingFunction = CAMediaTimingFunction(name: .linear)
            grow.beginTime = begin
            grow.fillMode = .both
            grow.isRemovedOnCompletion = removeOnCompletion
            flying.add(grow, forKey: "transform.scale")
        }
    }
}
