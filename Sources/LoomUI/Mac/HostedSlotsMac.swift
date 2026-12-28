import Foundation
import LoomCore
import LoomCoreAnimationCA

public typealias LoomHostedLayerPlatform = LoomHostedContent
public typealias LoomLayerProviderPlatform = LoomNativeContentProvider

public extension LoomHostedLayer {
    var mountLayer: LoomHostLayer { layer }

    func mount(in host: LoomHost?) {
        let view = host?.appKitView
        if let host, view == nil, let provider = self as? LoomNativeContentProvider {
            provider.attached(to: host)
        } else {
            hosted(in: view)
        }
    }
}

extension LoomView {
    func foregroundHit(_ element: Element, _ point: CGPoint) -> Bool { Self.foregroundHit(element, point) }

    @inline(__always) static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool {
        let shape = e.kind == .media ? (e.renderObject as? LoomLayer)?.hosted as? LoomHostedHitShape : nil
        return e.inHitShape(p, hosted: shape?.takesPointer(at: p))
    }
}

final class NativePlayback {
    weak var control: LoomNativePlaybackControl?
    weak var element: Element?
    var playing = false
    var visibleSince: CFTimeInterval = 0

    init(_ control: LoomNativePlaybackControl) {
        self.control = control
    }
}

final class HostedPlaybackSlack {
    private let visible: CGRect
    private let paced: Bool
    private let generation = LoomLayer.geometryGeneration
    private weak var content: CALayer?
    private var range: LoomHostedRange?
    private var usable = true

    init(visible: CGRect, paced: Bool) {
        self.visible = visible
        self.paced = paced
    }

    func limit(_ rect: CGRect, inside: Bool, of area: CGRect, content: CALayer?, origin: CGPoint?) {
        guard usable, let content, let origin, range == nil || self.content === content else {
            usable = false
            return
        }
        self.content = content
        var limited = range ?? LoomHostedRange()
        limited.limit(rect, inside: inside, of: area, origin: origin)
        range = limited
    }

    func holds(visible: CGRect, paced: Bool, root: CALayer) -> Bool {
        guard usable, paced == self.paced, visible == self.visible, generation == LoomLayer.geometryGeneration else { return false }
        guard let range else { return true }
        guard let content, let origin = HostedPlaybackSlack.origin(of: content, in: root) else { return false }
        return range.contains(origin)
    }

    static func origin(of content: CALayer, in root: CALayer) -> CGPoint? {
        LoomHostedPlayback.scrollOrigin(zero: content.convert(CGPoint.zero, to: root), unit: content.convert(CGPoint(x: 1, y: 1), to: root))
    }
}

protocol LoomHostedMediaHost: LoomPlaybackHost, LoomRaisedLayerHost {
    var hostedLayers: LoomHostedLayerFactory? { get }
    var space: LoomColorSpace { get }
    var motionHosts: NSHashTable<LoomLayer> { get }
    var viewportPlaybackHosts: NSHashTable<LoomLayer> { get }
    var dataHostedLayers: NSHashTable<LoomLayer> { get }
    var activeHosts: NSHashTable<LoomLayer> { get }
    var playingHosts: [LoomLayer] { get }
    var unplacedHosts: [LoomLayer] { get set }
    var onMediaPlaybackEvent: ((Element, Value) -> Void)? { get }
    var playsInBackgroundWindow: Bool { get set }
    var layerHostShown: Bool { get }
    var hostsLeaveTheirTree: Bool { get }
    var backgroundPlayback: Bool { get }
    var hostedStartDwell: CFTimeInterval { get }
    var hostedStartBudget: Int { get }
    var hostedStartClock: () -> CFTimeInterval { get }
    var hostedStartScans: Int { get set }
    var heldHostedStarts: Bool { get set }
    var activeSlack: HostedPlaybackSlack? { get set }
    var idleSlack: HostedPlaybackSlack? { get set }
    var hostedPlaybackSkips: Int { get set }
    var hostedPlaybackChecks: Int { get set }
    static var skipsStableHostedPlayback: Bool { get }
    func offersHostedLayer(_ e: Element) -> Bool
    func addPlayingHost(_ l: LoomLayer)
    func removePlayingHost(_ l: LoomLayer)
    func inlineMediaAdded()
    func leavesBeforeFirstFrame(_ rect: CGRect, visible: CGRect) -> Bool
}

extension LoomHostedMediaHost {
    func hostMedia(_ e: Element, _ l: LoomLayer) {
        let key = e.style.image
        let change = LoomHostedLayersPlan.sourceChange(from: l.hostedKey, to: key, isPlayback: l.hosted is LoomHostedPlaybackLayer)
        if change == .keepsPlayer { l.hostedKey = key }
        if change == .replaces {
            detachHosted(l)
            l.hosted = offersHostedLayer(e) ? hostedLayers?(e) : nil
            l.hostedKey = key
            if let h = l.hosted {
                if (hostView as? LoomView)?.rustPage?.isLive != true { l.insertSublayer(h.layer, at: 0) }
                if let sampling = l.surface?.sampling, LoomHostedLayersPlan.shouldApplySampling(sampling) { LoomSurfaceValues.applySampling(sampling, to: h.layer) }
                h.mount(in: mediaOwnerView)
                if h is LoomHostedMotionLayer { motionHosts.add(l) }
                if let player = h as? LoomHostedPlaybackLayer {
                    player.onPlaybackEvent = { [weak self, weak l] event in
                        guard let self, let element = l?.owner else { return }
                        self.onMediaPlaybackEvent?(element, event)
                    }
                }
                if h.playsMedia {
                    if h.playsInBackgroundWindow { playsInBackgroundWindow = true }
                    if let ancestorID = h.playbackVisibleAncestorID {
                        l.hostedPlaybackAncestor = LoomHostedPlayback.visibleAncestor(of: e, id: ancestorID)
                        viewportPlaybackHosts.add(l)
                    } else {
                        addPlayingHost(l)
                        unplaceHost(l)
                    }
                    inlineMediaAdded()
                }
            }
        }
        guard let h = l.hosted else { dataHostedLayers.remove(l); return }
        if LoomMediaSource(key)?.isData == true { dataHostedLayers.add(l) } else { dataHostedLayers.remove(l) }
        LoomLayerTransaction.begin(animated: false)
        let previous = l.hostedSize
        l.hostedSize = l.bounds.size
        LoomHostedLayersPlan.syncLayer(h, element: e, bounds: l.bounds, previousSize: previous, scale: scale, space: space, theme: theme) { l.animating ? l.curve : nil }
        LoomLayerTransaction.commit()
        if h is LoomHostedMotionLayer { showHosted(l, hostsShown) }
    }

    var hostsShown: Bool {
        (hostView as? LoomView)?.showsHostedLayers ?? layerHostShown
    }

    func updateHostedVisibility() {
        guard motionHosts.count > 0 else { return }
        let shown = hostsShown
        for l in motionHosts.allObjects { showHosted(l, shown) }
    }

    private func showHosted(_ l: LoomLayer, _ shown: Bool) {
        guard let motion = l.hosted as? LoomHostedMotionLayer, l.hostedShown != shown else { return }
        l.hostedShown = shown
        motion.setShown(shown)
    }

    func reloadHostedMedia(dataID: String) {
        LoomLayerTransaction.begin(animated: false)
        for l in dataHostedLayers.allObjects {
            guard let h = l.hosted, let e = l.owner, e.kind == .media, LoomMediaSource(e.style.image)?.dataID == dataID else { continue }
            h.update(e, size: l.bounds.size, scale: scale, space: space, theme: theme)
        }
        LoomLayerTransaction.commit()
    }

    private func detachHosted(_ l: LoomLayer) {
        stopHosted(l)
        if let old = l.hosted?.layer, old.superlayer === l {
            if l.surface?.sampling.isEmpty == false { LoomSurfaceValues.applySampling("", to: old) }
            old.retireFromSuperlayer()
        }
    }

    func unhost(_ l: LoomLayer) {
        detachHosted(l)
        (l.hosted, l.hostedKey) = (nil, nil)
        dataHostedLayers.remove(l)
    }

    func stopHosted(_ l: LoomLayer) {
        l.hostedSize = nil
        if let motion = l.hosted as? LoomHostedMotionLayer {
            motionHosts.remove(l)
            if l.hostedShown {
                l.hostedShown = false
                if motion.layer.superlayer === l { motion.setShown(false) }
            }
        }
        removePlayingHost(l)
        guard let h = l.hosted, h.playsMedia else { return }
        activeHosts.remove(l)
        viewportPlaybackHosts.remove(l)
        l.hostedPlaybackAncestor = nil
        if l.hostedPlaying {
            l.hostedPlaying = false
            if h.layer.superlayer === l { h.setPlayable(false) }
        }
    }

    func noteHostGeometry(_ e: Element, _ l: LoomLayer, fresh: Bool) {
        guard !playingHosts.isEmpty || hostsLeaveTheirTree else { return }
        if !hostsLeaveTheirTree, e.children.isEmpty || (fresh && !e.children.contains { $0.rendered }) {
            unplaceHost(l)
        } else {
            var budget = 16
            if hostsLeaveTheirTree || !unplaceHosts(in: e, &budget) { LoomLayer.geometryGeneration &+= 1 }
        }
    }

    private func unplaceHost(_ l: LoomLayer) {
        l.hostedGeneration = -1
        if activeSlack != nil || idleSlack != nil, l.playingHostIndex != nil { unplacedHosts.append(l) }
    }

    private func unplaceHosts(in e: Element, _ budget: inout Int) -> Bool {
        budget -= 1
        guard budget >= 0 else { return false }
        if let layer = e.renderObject as? LoomLayer, layer.playingHostIndex != nil { unplaceHost(layer) }
        let children = e.children
        var i = 0
        while i < children.count {
            if !unplaceHosts(in: children[i], &budget) { return false }
            i += 1
        }
        return true
    }

    func updateHostedPlayback(visible: CGRect?) {
        var scrollOrigins = LoomHostedScrollOrigins()
        var starts = LoomHostedStarts(dwell: visible == nil ? 0 : hostedStartDwell, budget: hostedStartBudget, clock: hostedStartClock)
        let dwell = starts.dwell
        var scansIdle = visible != nil
        if dwell > 0 {
            hostedStartScans &+= 1
            scansIdle = starts.budget > 0 && hostedStartScans % Self.idleHostScanInterval == 0
            if !scansIdle, activeHosts.count < playingHosts.count { heldHostedStarts = true }
        }
        let page = (hostView as? LoomView)?.rustPage
        let tracked = page?.isLive == true || hostsLeaveTheirTree || backgroundPlayback || !Self.skipsStableHostedPlayback ? nil : visible
        let activeHold = tracked.map { activeSlack?.holds(visible: $0, paced: dwell > 0, root: root) ?? false } ?? false
        let idleHold = tracked.map { idleSlack?.holds(visible: $0, paced: dwell > 0, root: root) ?? false } ?? false
        var hosts = activeHold ? unplacedHosts.filter(\.hostedPlaying) : activeHosts.allObjects
        if scansIdle { hosts += (idleHold ? unplacedHosts : playingHosts).filter { !$0.hostedPlaying } }
        hostedPlaybackSkips &+= max(0, (scansIdle ? playingHosts.count : activeHosts.count) - hosts.count)
        if !activeHold { activeSlack = tracked.map { HostedPlaybackSlack(visible: $0, paced: dwell > 0) } }
        if !idleHold { idleSlack = scansIdle ? tracked.map { HostedPlaybackSlack(visible: $0, paced: dwell > 0) } : nil }
        if scansIdle || idleSlack == nil { unplacedHosts.removeAll(keepingCapacity: true) }
        else { unplacedHosts.removeAll(where: \.hostedPlaying) }
        for l in hosts {
            guard let h = l.hosted, h.playsMedia else {
                removePlayingHost(l); activeHosts.remove(l); continue
            }
            var playable = false, leaves = false
            if backgroundPlayback, !h.playsInBackgroundWindow {
                playable = false
            } else if visible != nil, let target = playbackPresentation(for: l) {
                playable = Self.attachedScrollContent(l, to: target) != nil
            } else if let visible, let page, page.isLive {
                let rect = page.isShown(l) ? l.convert(l.bounds, to: root) : CGRect.null
                playable = FlatLevels.overlaps(rect, LoomHostedPlayback.area(visible, playing: l.hostedPlaying && dwell == 0))
                if playable, dwell > 0, !l.hostedPlaying { leaves = leavesBeforeFirstFrame(rect, visible: visible) }
            } else if let visible {
                if l.hostedGeneration != LoomLayer.geometryGeneration {
                    l.hostedGeneration = LoomLayer.geometryGeneration
                    let content = Self.attachedScrollContent(l, to: root)
                    l.hostedScrollContent = content === root ? nil : content
                    l.hostedScrollID = l.hostedScrollContent.map(ObjectIdentifier.init)
                    l.hostedRect = content.map { l.convert(l.bounds, to: $0) } ?? raisedFrame(l, frame: l.bounds) ?? .null
                }
                var rect = l.hostedRect
                var origin: CGPoint?
                if let id = l.hostedScrollID, !rect.isNull {
                    origin = scrollOrigins.origin(of: id) { l.hostedScrollContent.flatMap { HostedPlaybackSlack.origin(of: $0, in: root) } }
                    if let origin { rect = rect.offsetBy(dx: origin.x, dy: origin.y) }
                    else { rect = l.hostedScrollContent?.convert(rect, to: root) ?? .null }
                }
                hostedPlaybackChecks &+= 1
                let area = LoomHostedPlayback.area(visible, playing: l.hostedPlaying && dwell == 0)
                playable = FlatLevels.overlaps(rect, area)
                if !rect.isNull, l.hostedScrollID != nil {
                    let kept = LoomHostedPlayback.area(visible, playing: playable && dwell == 0)
                    (playable ? activeSlack : idleSlack)?.limit(rect, inside: playable, of: kept, content: l.hostedScrollContent, origin: origin)
                }
                if playable, dwell > 0, !l.hostedPlaying { leaves = leavesBeforeFirstFrame(rect, visible: visible) }
            }
            if !playable { l.hostedVisibleSince = 0 }
            guard playable != l.hostedPlaying else { continue }
            if playable, dwell > 0, !starts.admits(since: &l.hostedVisibleSince, leaves: leaves) {
                heldHostedStarts = true
                idleSlack = nil
                continue
            }
            l.hostedPlaying = playable
            if playable { activeHosts.add(l) } else { activeHosts.remove(l) }
            h.setPlayable(playable)
        }
    }

    static var idleHostScanInterval: Int { 3 }

    func updateViewportHostedPlayback(visible: CGRect?) {
        guard let view = hostView as? LoomView else { return }
        let playing = visible.flatMap { view.rustPage?.visiblePlayback(in: $0) }
        for l in viewportPlaybackHosts.allObjects {
            guard let h = l.hosted else { viewportPlaybackHosts.remove(l); continue }
            let playable = visible.map { viewport in
                if let target = playbackPresentation(for: l) { return Self.attachedScrollContent(l, to: target) != nil }
                if let playing { return playing.contains(ObjectIdentifier(l)) }
                guard let anchor = l.hostedPlaybackAncestor, Self.attachedScrollContent(l, to: root) != nil else { return false }
                return LoomHostedPlayback.shows(anchor, in: viewport) { view.rect(of: $0) }
            } ?? false
            if LoomHostedLayersPlan.shouldNotifyPlayable(current: l.hostedPlaying, next: playable, retriggersWhenPlaying: true) {
                l.hostedPlaying = playable
                h.setPlayable(playable)
            }
        }
    }
}
