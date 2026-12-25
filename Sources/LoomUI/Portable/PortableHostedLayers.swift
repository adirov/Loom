#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomMountedLayer {
    let element: Element
    private var source: String
    var size: CGSize?
    var place = CGRect.zero
    let hosted: LoomHostedLayer
    let motion: LoomHostedMotionLayer?
    let view: LoomLayerView
    private var shown = false
    private var playable: Bool?
    private var stopped = false
    var visibleSince = 0.0
    private var ownsSlot: Bool { view.hosted.hostedMount === self }
    var layer: SimpleLayer? { hosted.mountLayer as? SimpleLayer }
    var isCurrent: Bool { !stopped && ownsSlot && !reattached }
    var isPlayable: Bool { playable == true }

    init?(_ element: Element, _ hosted: LoomHostedLayer) {
        guard let layer = hosted.mountLayer as? SimpleLayer else { return nil }
        let previous = layer.superlayer?.hostedMount
        (self.element, source, self.hosted) = (element, element.style.image, hosted)
        motion = hosted as? LoomHostedMotionLayer
        view = previous?.view ?? LoomLayerView(SimpleLayer())
        view.hosted.hostedMount = self
        if layer.superlayer !== view.hosted { view.hosted.addSublayer(layer) }
        if let previous {
            if previous.hosted === hosted { (shown, playable) = (previous.shown, previous.playable) }
            else { previous.stop() }
        }
    }

    func reuse(for element: Element) -> Bool {
        guard self.element === element, isCurrent else { return false }
        let next = element.style.image
        if source == next { return true }
        guard LoomHostedLayersPlan.sourceChange(from: source, to: next, isPlayback: hosted is LoomHostedPlaybackLayer) != .replaces else { return false }
        source = next
        return true
    }

    func setShown(_ value: Bool) {
        guard shown != value, let motion else { return }
        shown = value
        motion.setShown(value)
    }

    func setPlayable(_ value: Bool) {
        guard playable != value || (value && hosted.playbackVisibleAncestorID != nil) else { return }
        playable = value
        hosted.setPlayable(value)
    }

    private var reattached: Bool {
        guard let mount = layer?.superlayer?.hostedMount else { return false }
        return mount !== self && mount.hosted === hosted
    }

    private func stop() {
        stopped = true
        if !reattached { setShown(false) }
        guard !reattached else { return }
        setPlayable(false)
        if !reattached { hosted.mount(in: nil) }
    }

    func unmount() {
        guard !stopped, ownsSlot else { return }
        stop()
        guard ownsSlot else { return }
        (view.superview as? LoomView ?? (view.superview as? LoomPresentationHost)?.owner)?.resetOpacity(of: view)
        view.removeFromSuperview()
        view.syncHost()
        guard ownsSlot else { return }
        view.hosted.hostedMount = nil
        for layer in view.hosted.sublayers ?? [] { layer.removeFromSuperlayer() }
    }
}

extension LoomView {
    func unmountHostedLayers() {
        let previous = mountedLayers
        mountedLayers = []
        for mounted in previous { mounted.unmount() }
    }

    func mountHostedLayers(_ elements: [Element], factory: LoomHostedLayerFactory) {
        var kept = 0
        while kept < elements.count, kept < mountedLayers.count, mountedLayers[kept].reuse(for: elements[kept]) { kept += 1 }
        if kept != elements.count || kept != mountedLayers.count {
            replaceLayers(after: kept, with: elements.dropFirst(kept), factory: factory)
        }
        for mounted in mountedLayers where mounted.isCurrent { place(mounted) }
    }

    private func replaceLayers(after kept: Int, with elements: ArraySlice<Element>, factory: LoomHostedLayerFactory) {
        let previous = mountedLayers.dropFirst(kept)
        var displaced: [ObjectIdentifier: LoomMountedLayer] = [:]
        if !elements.isEmpty {
            displaced.reserveCapacity(previous.count)
            for mounted in previous where mounted.isCurrent { displaced[ObjectIdentifier(mounted.element)] = mounted }
        }
        var shown: [LoomMountedLayer] = []
        shown.reserveCapacity(kept + elements.count)
        shown.append(contentsOf: mountedLayers.prefix(kept))
        for element in elements {
            let id = ObjectIdentifier(element)
            if let known = displaced[id], known.reuse(for: element) {
                displaced[id] = nil
                shown.append(known)
                continue
            }
            guard let hosted = factory(element), let mounted = LoomMountedLayer(element, hosted), mounted.isCurrent else { continue }
            addSubview(mounted.view)
            hosted.mount(in: self)
            mounted.view.syncHost()
            if mounted.isCurrent, let player = hosted as? LoomHostedPlaybackLayer {
                player.onPlaybackEvent = { [weak self, weak mounted] event in
                    guard let self, let mounted, mounted.isCurrent, let action = mounted.element.style.onChange else { return }
                    self.runtime.perform(action: action, on: mounted.element, arguments: [event])
                }
            }
            shown.append(mounted)
        }
        mountedLayers = shown
        if elements.isEmpty {
            for mounted in previous { mounted.unmount() }
        } else {
            for mounted in previous where !mounted.isCurrent || displaced[ObjectIdentifier(mounted.element)] === mounted { mounted.unmount() }
        }
    }

    var isShown: Bool { window != nil || documentLayer?.isInHierarchy == true }

    func syncHostedLayers() {
        for mounted in mountedLayers where mounted.isCurrent { mounted.view.syncHost() }
        syncHostedPlayback()
    }

    func syncHostedPlayback() {
        syncNativePlayback()
        let viewport = visibleRect
        var starts = hostedPace.starts(in: viewport, at: LoomHostMotion.now()), waits = false
        for mounted in mountedLayers where mounted.isCurrent {
            mounted.setShown(documentLayer != nil ? playsHostedLayers : isShown)
            if mounted.isCurrent, mounted.hosted.playsMedia {
                let plays = canPlay(mounted, in: viewport), admitted = plays && admits(mounted, &starts, in: viewport)
                if !plays { mounted.visibleSince = 0 }
                mounted.setPlayable(admitted)
                if plays, !admitted { waits = true }
            }
        }
        if waits { retryHostedStarts() }
    }

    func rescaleHostedLayers() {
        let scale = themeScale
        for mounted in mountedLayers where mounted.isCurrent && mounted.view.hosted.contentsScale != scale { place(mounted) }
    }

    func drawingHostedLayers(over document: LoomPixelImage, scale: CGFloat) -> LoomPixelImage {
        let hosted = mountedLayers.filter { $0.isCurrent && !$0.view.isHidden && $0.view.superview === self }.map { mounted in
            (layer: mounted.view.hosted, frame: mounted.view.frame, opacity: Float(mounted.view.alphaValue))
        }
        guard !hosted.isEmpty else { return document }
        return LoomLayerRaster.composed(hosted, over: document, scale: scale) ?? document
    }

    private func canPlay(_ mounted: LoomMountedLayer, in viewport: CGRect) -> Bool {
        guard playsHostedLayers, playbackActive else { return false }
        if documentLayer != nil { return true }
        let element = mounted.element
        guard !mounted.view.isHidden, !mounted.view.hosted.isHidden, mounted.layer?.isHidden == false else { return false }
        if showsPresented(mounted.view) { return mounted.hosted.playsInBackgroundWindow || !isInactiveForPause(element) }
        guard window?.isVisible == true, !viewport.isEmpty, mounted.view.superview === self else { return false }
        if let id = mounted.hosted.playbackVisibleAncestorID {
            var anchor = element.parent
            while let parent = anchor, parent.style.id != id { anchor = parent.parent }
            guard let anchor else { return false }
            return LoomHostedPlayback.shows(anchor, in: viewport) { rect(of: $0) }
        }
        guard mounted.view.frame.intersects(viewport),
              mounted.hosted.playsInBackgroundWindow || !isInactiveForPause(element) else { return false }
        return LoomHostedPlayback.shows(element, in: viewport) { $0 === element ? mounted.view.frame : rect(of: $0) }
    }

    func moveHostedLayers() {
        for mounted in mountedLayers where mounted.isCurrent {
            let frame = place(of: mounted.element)
            guard mounted.size == frame.size else {
                place(mounted)
                continue
            }
            move(mounted, to: frame)
        }
    }

    private func move(_ mounted: LoomMountedLayer, to frame: CGRect) {
        mounted.place = frame
        if mounted.view.frame != frame { mounted.view.frame = frame }
        mounted.view.viewport = viewport(of: mounted.element, inStrips: true)
    }

    private func place(_ mounted: LoomMountedLayer) {
        guard let layer = mounted.layer else { return }
        let element = mounted.element, frame = place(of: element)
        if house(mounted.view, of: element) { mounted.view.syncHost() }
        move(mounted, to: frame)
        followOpacity(mounted.view, of: element)
        let motion = mounted.motion
        mounted.view.hosted.frame = CGRect(origin: .zero, size: frame.size)
        if motion == nil { layer.frame = CGRect(origin: .zero, size: frame.size) }
        if let motion, mounted.size != frame.size { motion.resize(to: frame.size, curve: nil) }
        mounted.size = frame.size
        let scale = themeScale
        (mounted.view.hosted.contentsScale, layer.contentsScale) = (scale, scale)
        mounted.hosted.update(element, size: frame.size, scale: scale, space: LoomRasterSpace.sRGB, theme: theme)
    }
}
#endif
