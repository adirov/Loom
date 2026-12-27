#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation

package final class ModalMorphPlayer: LoomHostMotionPlayer {
    private let control: CGRect, style: ModalMorphStyle, landing: ModalMorphLanding?
    private weak var host: LoomHostView?
    package var movesIn: LoomHostWindow? { host?.window }
    private var run: ModalMorphRun, motion: ModalMotion
    package private(set) var contentSize: CGSize
    private var generation: Int, start: TimeInterval?, shown: CGRect
    private var show: ((ModalMorphFrame) -> Void)?
    private var finish: ((_ showsModal: Bool, _ removesBubble: Bool) -> Void)?
    private var completion: (() -> Void)?

    package init?(opening: Bool, control: CGRect, modal: CGRect, startingFrame: CGRect?, contentSize: CGSize, style: ModalMorphStyle, landingViewport: CGRect?, reducesMotion: Bool) {
        guard ModalMorphRun.canStart(reducesMotion: reducesMotion, hasContent: ModalMorphRun.movesContent(of: contentSize), control: control, modal: modal) else { return nil }
        (self.control, self.style, self.contentSize) = (control, style, contentSize)
        landing = landingViewport.map { ModalMorphLanding(frame: control, viewport: $0) }
        run = ModalMorphRun(opening: opening, landsLive: landingViewport != nil)
        motion = ModalMotion(control: control, modal: modal, opening: opening, startingFrame: startingFrame, springs: ModalMotion.springs(opening: opening))
        generation = run.play(motion)
        shown = motion.sample(at: 0).rect
    }

    package static var shadowRadius: CGFloat { NavigationLayout.metrics.dimension("radius") }
    package var isOpening: Bool { run.isOpening }
    package var presentedOpeningFrame: CGRect? { isOpening ? shown : nil }

    package func play(in host: LoomHostView, show: @escaping (ModalMorphFrame) -> Void, finish: @escaping (_ showsModal: Bool, _ removesBubble: Bool) -> Void, completion: @escaping () -> Void) {
        (self.host, self.show, self.finish, self.completion) = (host, show, finish, completion)
        draw(at: 0)
        LoomHostMotion.play(self)
    }

    package func retarget(to modal: CGRect, contentSize: CGSize) -> Bool {
        let elapsed = { [start] in start.map { ModalMotion.elapsed(now: LoomHostMotion.now(), beginTime: $0, durationScale: 1) } ?? 0 }
        guard let next = run.retargeted(to: modal, springs: ModalMotion.springs(opening: true), elapsed: elapsed) else { return false }
        (motion, self.contentSize, start) = (next, ModalMotion.contentSize(contentSize), nil)
        generation = run.play(next)
        draw(at: 0)
        return true
    }

    package func advance(to time: TimeInterval) -> Bool {
        let start = start ?? time
        self.start = start
        let fraction = min(1, ModalMotion.elapsed(now: time, beginTime: start, durationScale: 1) / motion.playback(durationScale: 1).duration)
        draw(at: fraction)
        guard fraction == 1 else { return true }
        if run.stopped(generation) == .finishes { end(run.finish()) }
        completion?()
        forget()
        return false
    }

    package func cancel() {
        LoomHostMotion.stop(self)
        end(run.cancel())
        forget()
    }

    private func draw(at fraction: Double) {
        let frames = motion.morph(from: control, at: [fraction], style: style, contentSize: contentSize, contentAnchor: CGPoint(x: 0.5, y: 0.5), landing: landing)
        guard let frame = frames.first else { return }
        shown = frame.rect
        show?(frame)
    }

    private func end(_ ending: ModalMorphRun.Finish?) {
        if let ending { finish?(ending.showsModal, ending.removesBubble) }
    }

    private func forget() { (show, finish, completion) = (nil, nil, nil) }
}

extension ModalMorphStyle {
    package init(cornerRadius: CGFloat, controlCornerRadius: CGFloat, controlCorners mask: CACornerMask, borderWidth: CGFloat, backgroundAlpha: CGFloat?, hasControl: Bool) {
        let corners = ModalMorphCorners(bottomLeft: mask.contains(.layerMinXMinYCorner), bottomRight: mask.contains(.layerMaxXMinYCorner),
                                        topRight: mask.contains(.layerMaxXMaxYCorner), topLeft: mask.contains(.layerMinXMaxYCorner))
        self.init(cornerRadius: cornerRadius, controlCornerRadius: controlCornerRadius, controlCorners: corners, borderWidth: borderWidth, backgroundAlpha: backgroundAlpha, hasControl: hasControl)
    }
}
#endif
