import Foundation
import LoomCore

public final class LoomOverlayWindow: LoomOverlayPanel {
    public let view: LoomView

    public static func spanning(_ rects: [CGRect]) -> CGRect { LoomOverlayFrame.span(rects).integral }

    public static var reducesMotion: () -> Bool {
        get { LoomWindowPop.reducesMotion }
        set { LoomWindowPop.reducesMotion = newValue }
    }

    public static func screenFrame(spanning rects: [CGRect], margin: CGFloat = 0, screens: [CGRect]? = nil) -> CGRect? {
        LoomOverlayFrame.onScreen(spanning: rects, margin: margin, screens: screens ?? LoomScreens.frames)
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
        view.pageRect(id: id)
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

final class LoomOverlayLayer: LoomActionlessCALayer {}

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

    static func finishOverlay(_ overlay: LoomPresentationHost?, completed: Bool, completion: ((Bool) -> Void)?) {
        CATransaction.begin()
        completion?(completed)
        CATransaction.commit()
        DispatchQueue.main.async { overlay?.removeFromSuperview() }
    }

    public static func animate(_ flying: CALayer, from: CGPoint, to: CGPoint, duration: Double, elevation: CGFloat = 50,
                               peak: Double = 2, begin: CFTimeInterval = 0, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        let path = points(from: from, to: to, elevation: elevation)
        let move = CAKeyframeAnimation("position", values: path.map { NSValue(point: $0) }, seconds: duration, curve: .init(name: .linear))
        move.beginTime = begin
        move.fillMode = .both
        move.isRemovedOnCompletion = removeOnCompletion
        move.delegate = completion.map(LoomAnimationCompletion.init)
        flying.add(move, forKey: "position")
        if peak != 1 {
            let grow = CABasicAnimation("transform.scale", from: 1, to: peak, seconds: duration / 2, curve: .init(name: .linear))
            grow.autoreverses = true
            grow.beginTime = begin
            grow.fillMode = .both
            grow.isRemovedOnCompletion = removeOnCompletion
            flying.add(grow, forKey: "transform.scale")
        }
    }
}
