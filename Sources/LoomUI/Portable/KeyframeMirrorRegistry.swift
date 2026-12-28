import LoomCore

final class LoomKeyframeMirror {
    let id: String
    weak var target: LoomKeyframeTarget?
    let flipped: Bool
    let holdsLastFrame: Bool
    let completesWhenCut: Bool
    var applied: LoomKeyframes?
    var completion: (() -> Void)?

    init(id: String, target: LoomKeyframeTarget, flipped: Bool, holdsLastFrame: Bool, completesWhenCut: Bool, completion: (() -> Void)?) {
        self.id = id
        self.target = target
        self.flipped = flipped
        self.holdsLastFrame = holdsLastFrame
        self.completesWhenCut = completesWhenCut
        self.completion = completion
    }
}

enum LoomKeyframeMirrorRegistry {
    static func mirror(
        in mirrors: inout [LoomKeyframeMirror],
        id: String,
        target: LoomKeyframeTarget,
        flipped: Bool,
        holdsLastFrame: Bool,
        completesWhenCut: Bool,
        completion: (() -> Void)?,
        resolve: (String) -> LoomKeyframes?,
        maxDuration: Double, maxRepeats: Float, maxBlur: Double
    ) -> Bool {
        stop(in: &mirrors, onto: target)
        let mirror = LoomKeyframeMirror(id: id, target: target, flipped: flipped, holdsLastFrame: holdsLastFrame, completesWhenCut: completesWhenCut, completion: completion)
        mirrors.append(mirror)
        sync(mirror, resolve: resolve, maxDuration: maxDuration, maxRepeats: maxRepeats, maxBlur: maxBlur)
        return mirror.applied != nil
    }

    static func stop(in mirrors: inout [LoomKeyframeMirror], onto target: LoomKeyframeTarget) {
        mirrors.removeAll { mirror in
            guard mirror.target === target || mirror.target == nil else { return false }
            mirror.target?.removeKeyframes()
            return true
        }
    }

    static func forgetAll(in mirrors: inout [LoomKeyframeMirror]) {
        mirrors.removeAll()
    }

    static func sync(
        in mirrors: inout [LoomKeyframeMirror],
        resolve: (String) -> LoomKeyframes?,
        maxDuration: Double, maxRepeats: Float, maxBlur: Double
    ) {
        mirrors.removeAll { $0.target == nil }
        for mirror in mirrors {
            sync(mirror, resolve: resolve, maxDuration: maxDuration, maxRepeats: maxRepeats, maxBlur: maxBlur)
        }
    }

    static func sync(
        _ mirror: LoomKeyframeMirror,
        resolve: (String) -> LoomKeyframes?,
        maxDuration: Double, maxRepeats: Float, maxBlur: Double
    ) {
        guard let target = mirror.target else { return }
        let frames = resolve(mirror.id)
        guard frames != mirror.applied else { return }
        mirror.applied = frames
        guard let frames else {
            target.removeKeyframes()
            return
        }
        let completion = mirror.completion
        mirror.completion = nil
        let options = LoomKeyframeMirrorOptions(
            flipped: mirror.flipped,
            maximumDuration: maxDuration,
            maximumRepeats: maxRepeats,
            maximumBlur: maxBlur,
            holdsLastFrame: mirror.holdsLastFrame,
            completesWhenCut: mirror.completesWhenCut
        )
        target.applyKeyframes(frames, options, completion: completion)
    }
}

extension LoomView {
    func keyframes(of id: String) -> LoomKeyframes? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive, rustDeferredLayout { return page.keyframes(of: id) }
        #endif
        return element(id: id)?.style.keyframes
    }

    @discardableResult
    public func mirrorKeyframes(of id: String, onto target: LoomKeyframeTarget, flipped: Bool = true, holdsLastFrame: Bool = false, completesWhenCut: Bool = false, completion: (() -> Void)? = nil) -> Bool {
        let limits = LoomLimits.of(trust), frames = keyframes(of: id)
        return LoomKeyframeMirrorRegistry.mirror(in: &keyframeMirrors, id: id, target: target, flipped: flipped, holdsLastFrame: holdsLastFrame, completesWhenCut: completesWhenCut, completion: completion,
                                                 resolve: { _ in frames }, maxDuration: limits.duration, maxRepeats: limits.repeats, maxBlur: Double(limits.blur))
    }

    public func stopMirroringKeyframes(onto target: LoomKeyframeTarget) { LoomKeyframeMirrorRegistry.stop(in: &keyframeMirrors, onto: target) }

    public func forgetKeyframeMirrors() { LoomKeyframeMirrorRegistry.forgetAll(in: &keyframeMirrors) }

    func syncKeyframeMirrors(resolve: ((String) -> LoomKeyframes?)? = nil) {
        guard !keyframeMirrors.isEmpty else { return }
        let limits = LoomLimits.of(trust)
        LoomKeyframeMirrorRegistry.sync(in: &keyframeMirrors, resolve: resolve ?? { self.element(id: $0, within: self.runtime.root)?.style.keyframes },
                                        maxDuration: limits.duration, maxRepeats: limits.repeats, maxBlur: Double(limits.blur))
    }
}
