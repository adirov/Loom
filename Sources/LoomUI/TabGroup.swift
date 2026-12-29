import Foundation
import LoomCore
import LoomCoreAnimationCA

extension LoomTabGroup {
    static let restingBlurRadius: CGFloat = 16
    private static var installed = false

    public static func install() {
        guard !installed else { return }
        installed = true
        LoomPlugins.register { view, document in
            document.meta["tabGroup"] == nil || view.rustOnly ? nil : LoomTabGroupPlugin(view: view, document: document)
        }
    }
}

final class LoomTabGroupPlugin: LoomTabGroupSession, LoomViewPlugin {
    private static let motion = "loom.tabGroup.transform"

    weak var view: LoomView?
    let host = LoomLensLayers.plain()
    let pill = LoomLensLayers.plain()
    let liftedPlate = LoomTabGroupPlugin.makePlate()
    private(set) var lens: LoomLensLayers?
    private var pickupLens: LoomLensLayers?
    private var pickupPlate: LoomPluginLayer?
    private weak var pickupLayer: LoomPluginLayer?
    private var pickupCleanup: DispatchWorkItem?
    private var escapeMonitor: LoomEventMonitor?
    private var resignMonitor: LoomEventMonitor?
    private var displayMonitor: LoomEventMonitor?
    private var tint: CGColor?

    private static func makePlate() -> LoomPluginLayer {
        let plate = LoomLensLayers.plain()
        plate.loomContinuousCorners = true
        plate.borderWidth = 0.5
        plate.shadowOpacity = 0.2
        plate.shadowRadius = 10
        plate.shadowOffset = CGSize(width: 0, height: 2)
        plate.shadowColor = CGColor(gray: 0, alpha: 1)
        return plate
    }

    init?(view: LoomView, document: Document) {
        self.view = view
        super.init(document)
        pill.masksToBounds = true
        pill.loomContinuousCorners = true
        liftedPlate.opacity = 0
        host.addSublayer(pill)
        host.addSublayer(liftedPlate)
        displayMonitor = LoomView.input.onAccessibilityChange { [weak self] in self?.displayChanged() }
    }

    deinit {
        pickupCleanup?.cancel()
        if isReordering { LoomGrabCursor.pop() }
        for monitor in [escapeMonitor, resignMonitor, displayMonitor] { monitor?.cancel() }
    }

    var needs: LoomPluginNeeds { [.transforms] }

    var selectionFrame: CGRect { lens?.currentFrame ?? pill.frame }

    override var runtime: LoomRustSession? { view?.runtime }
    override var pixelScale: CGFloat { view?.window?.loomRasterScale ?? 2 }
    override var rightToLeft: Bool { view?.pageRightToLeft == true }
    override var reducesMotion: Bool { LoomTabGroup.reduceMotion() }
    override var wantsLens: Bool { LoomLensLayers.available && LoomTabGroup.lensEnabled() }
    override var stretchesBar: Bool { ownLayer(group) != nil }
    override var now: TimeInterval { LoomTabGroup.now() }

    override func shownOffset(of e: Element) -> CGFloat {
        guard let l = layer(e), l.animation(forKey: Self.motion) != nil, let shown = l.presentation()?.transform else { return super.shownOffset(of: e) }
        return shown.m41 - e.style.offsetX * shown.m11
    }

    override func still(_ changes: () -> Void) { LoomLayerTransaction.still(changes) }

    func transform(for element: Element) -> LoomPluginTransform? {
        let pose = pose(of: element)
        guard pose != TabGroupPoses.Pose() else { return nil }
        return LoomPluginTransform(pose.transform)
    }

    func didRender(_ view: LoomView) { sync() }

    func detach(_ view: LoomView) {
        detach()
        _ = makeLens(false)
        host.removeFromSuperlayer()
    }

    func mouseDown(_ view: LoomView, at point: CGPoint, event: LoomInputEvent) -> Bool { press(at: point, timestamp: event.timestamp) }

    func mouseDragged(_ view: LoomView, at point: CGPoint) -> Bool { drag(to: point, timestamp: LoomTabGroup.eventTime()) }

    func mouseUp(_ view: LoomView, at point: CGPoint) -> Bool { release(at: point) }

    override func perform(_ step: Step) {
        switch step {
        case .attaches:
            attachHost()
            updateTheme()
        case .leaves:
            host.removeFromSuperlayer()
            lens?.reset()
        case let .holds(holds): watch(holds)
        case let .grabs(grabs): if grabs { LoomGrabCursor.push() } else { LoomGrabCursor.pop() }
        case let .poses(index, pose, transition, offset): show(items[index], pose, transition, from: offset)
        case let .marks(look, transition): updateLens(look, transition: transition)
        case let .stretches(stretch, spring): press(stretch, spring: spring)
        case let .glows(point): glow(at: point)
        case let .lifts(index):
            pickupLayer?.zPosition = 0
            pickupLayer = layer(items[index])
            pickupLayer?.zPosition = 1
        case let .carries(frame): carry(frame)
        case let .lands(frame, transition): land(frame, transition)
        case .drops: clearPickup()
        case let .reports(name, arguments): _ = view?.handle(name, arguments)
        }
    }

    private func attachHost() {
        guard let container, let containerLayer = layer(container) else { return }
        LoomLayerTransaction.still {
            if container === group {
                if host.superlayer !== containerLayer || containerLayer.sublayers?.first !== host {
                    containerLayer.insertSublayer(host, at: 0)
                }
                host.frame = containerLayer.bounds
            } else if let parent = containerLayer.superlayer {
                if host.superlayer !== parent || parent.sublayers.flatMap({ $0.firstIndex(of: host) }).map({ $0 + 1 }) != parent.sublayers?.firstIndex(of: containerLayer) {
                    parent.insertSublayer(host, below: containerLayer)
                }
                host.frame = containerLayer.frame
                host.bounds = CGRect(origin: .zero, size: containerLayer.bounds.size)
            }
            lens?.layoutHost(host.bounds)
            if let lens { raise(lens) }
        }
    }

    func show(in page: LoomRustPage) {
        guard let container, let containerLayer = layer(container), host.superlayer != nil, let view else { return }
        page.adopt(host, frame: containerLayer.convert(containerLayer.bounds, to: view.content))
    }

    private func raise(_ lens: LoomLensLayers, picked: Bool = false) {
        guard let container, container !== group, let layer = layer(container) else { return }
        lens.raise(over: layer, picked: picked)
    }

    private func updateTheme() {
        guard let theme = view?.theme else { return }
        let text = theme.color(.token("text"), default: "text")
        let next = text.copy(alpha: TabGroupPill.pillAlpha(dark: theme.isDark)) ?? text
        guard tint != next else { return }
        tint = next
        LoomLayerTransaction.still {
            pill.backgroundColor = next
            liftedPlate.backgroundColor = theme.color(.token("card"), default: "card").copy(alpha: 0.85)
            liftedPlate.borderColor = text.copy(alpha: 0.1)
            pickupPlate?.backgroundColor = liftedPlate.backgroundColor
            pickupPlate?.borderColor = liftedPlate.borderColor
        }
    }

    private func layer(_ e: Element) -> LoomPluginLayer? { e.renderObject as? LoomPluginLayer }

    private func show(_ e: Element, _ pose: TabGroupPoses.Pose, _ transition: LoomSegmentsTransition, from offset: CGFloat?) {
        guard let view else { return }
        let l = layer(e)
        let previous = l.flatMap { layer -> LoomPluginTransform? in
            guard offset == nil else { return nil }
            if layer.animation(forKey: Self.motion) != nil, let shown = layer.presentation() {
                return shown.transform
            }
            return layer.transform
        }
        LoomLayerTransaction.still { view.refreshTransform(e) }
        guard let l else { return }
        var from = previous ?? l.transform
        if let offset { from.m41 += offset - pose.offset }
        l.removeAnimation(forKey: Self.motion)
        guard LoomTransform3D(from) != LoomTransform3D(l.transform) else { return }
        animate(l, "transform", from: NSValue(caTransform3D: from), to: NSValue(caTransform3D: l.transform), transition, forKey: Self.motion)
    }

    private func watch(_ holds: Bool) {
        for monitor in [escapeMonitor, resignMonitor] { monitor?.cancel() }
        (escapeMonitor, resignMonitor) = (nil, nil)
        guard holds, let window = view?.window else { return }
        escapeMonitor = LoomView.input.monitor([.keyDown]) { [weak self] event in
            guard let self, self.gesture != nil, event.eventWindow === self.view?.window, event.keyCode == 53 else { return false }
            self.cancelSelection(animated: true)
            return true
        }
        resignMonitor = LoomView.input.onKeyLoss(of: window) { [weak self] in self?.cancelSelection(animated: true) }
    }

    private func ownLayer(_ e: Element?) -> LoomLayer? {
        guard let e, let layer = e.renderObject as? LoomLayer, layer.owner === e else { return nil }
        return layer
    }

    private func press(_ stretch: LoomGlassStretch?, spring: LoomGlassPressSpringParameters?) {
        guard let bar = stretched?.bar else { return }
        let layer = ownLayer(bar), press = stretch.map { LoomGlassTouch.transform($0) }
        let spring = press == nil && layer?.pressTransform == nil ? nil : spring.map { LoomSpring($0) }
        if let layer {
            LoomGlassTouch.apply(layer, press, spring: spring)
            view?.renderer.markMetalGlassDirty()
        }
        view?.followGlassPress(bar, press: press, spring: spring)
    }

    private func glow(at point: CGPoint?) {
        guard let layer = ownLayer(stretched?.bar) else { return }
        view?.renderer.metalPress(layer, local: layer.convert(point ?? .zero, from: host), tracking: point != nil,
                                  glow: point == nil ? nil : LoomGlassTouchPlan.barGlow(height: Double(state.contents.size.height)))
    }

    private func lensAnimation(_ transition: LoomSegmentsTransition) -> LoomLensAnimation {
        if case let .easeOut(duration) = transition { return .animated(duration: duration, timingFunction: .easeOut) }
        return transition.lens
    }

    private func updateLens(_ look: TabGroupPill, transition: LoomSegmentsTransition) {
        pill.isHidden = items.isEmpty
        if let lens {
            let sources: [LoomLensSource] = isReordering || pickup != nil ? [] : items.compactMap { e in
                guard let l = layer(e), l.animation(forKey: Self.motion) == nil else { return nil }
                let f = l.convert(l.bounds, to: host)
                return LoomLensSource(layer: l, frame: f, bounds: l.bounds, magnificationCenter: CGPoint(x: f.midX, y: f.midY))
            }
            lens.layoutHost(host.bounds)
            inkIcons(lens)
            lens.metal?.restShown = look.lens > 0
            lens.update(lensFrame: look.frame, progress: look.isLifted ? 1 : 0, backingScale: pixelScale, animation: lensAnimation(transition), restingBlurRadius: LoomTabGroup.restingBlurRadius, restingTint: tint, sources: sources)
            fade(lens.root, to: Float(look.lens), transition: transition)
            pill.opacity = Float(look.pill)
            liftedPlate.opacity = Float(look.plate)
            return
        }
        LoomLayerTransaction.still {
            for layer in [pill, liftedPlate] {
                layer.cornerRadius = look.frame.height / 2
                move(layer, to: look.frame, transition: transition)
            }
        }
        fade(pill, to: Float(look.pill), transition: transition)
        fade(liftedPlate, to: Float(look.plate), transition: transition)
    }

    private func inkIcons(_ lens: LoomLensLayers) {
        guard let metal = lens.metal else { return }
        metal.redraws = { [weak view] in view?.renderer.markMetalGlassDirty() }
        guard let view, let inks, !items.isEmpty else { return metal.ink = nil }
        metal.ink = LoomTabInk(icons: LoomTabGroupElements.icons(id, in: items).compactMap { layer($0) }, neutral: view.theme.color(.token(inks.neutral), default: inks.neutral),
                               selected: view.theme.color(.token(inks.selected), default: inks.selected))
    }

    private func fade(_ l: LoomPluginLayer, to opacity: Float, transition: LoomSegmentsTransition) {
        guard l.opacity != opacity else { return }
        let from = l.animation(forKey: "opacity") != nil ? (l.presentation()?.opacity ?? l.opacity) : l.opacity
        LoomLayerTransaction.still { l.opacity = opacity }
        l.removeAnimation(forKey: "opacity")
        if transition.duration > 0 { animate(l, "opacity", from: from, to: opacity, .easeOut(transition.duration), forKey: "opacity") }
    }

    private func move(_ l: LoomPluginLayer, to frame: CGRect, transition: LoomSegmentsTransition) {
        guard l.position != frame.origin || l.bounds.size != frame.size else { return }
        let presented = l.presentation()
        let fromPosition = l.animation(forKey: "position") != nil ? (presented?.position ?? l.position) : l.position
        let fromBounds = l.animation(forKey: "bounds") != nil ? (presented?.bounds ?? l.bounds) : l.bounds
        l.position = frame.origin
        l.bounds = CGRect(origin: .zero, size: frame.size)
        l.removeAnimation(forKey: "position")
        l.removeAnimation(forKey: "bounds")
        guard transition.duration > 0 else { return }
        if fromPosition != frame.origin {
            animate(l, "position", from: NSValue(point: fromPosition), to: NSValue(point: frame.origin), transition, forKey: "position")
        }
        if fromBounds.size != frame.size {
            animate(l, "bounds", from: NSValue(rect: CGRect(origin: .zero, size: fromBounds.size)), to: NSValue(rect: l.bounds), transition, forKey: "bounds")
        }
    }

    private func animate(_ l: LoomPluginLayer, _ keyPath: String, from: Any, to: Any, _ transition: LoomSegmentsTransition, forKey key: String) {
        switch transition {
        case .immediate: break
        case let .spring(duration): l.add(SegmentsLayer.spring(keyPath, from: from, to: to, duration: duration), forKey: key)
        case let .easeOut(duration): l.add(LoomCurve(kind: .timing("easeOut"), duration: duration, delay: 0).animation(keyPath: keyPath, from: from, to: to), forKey: key)
        }
    }

    override func makeLens(_ wanted: Bool) -> Lens {
        LoomLayerTransaction.still {
            LoomLensLayers.unmount(&lens)
            if wanted, let created = LoomLensLayers.make(in: host) {
                lens = created
                raise(created)
            }
        }
        return lens.map { $0.isMetal ? .glass : .native } ?? .flat
    }

    private func carry(_ frame: CGRect) {
        if pickupLens == nil, pickupPlate == nil { makePickup() }
        pickupLens?.update(lensFrame: frame, progress: 1, backingScale: pixelScale, animation: .immediate, restingBlurRadius: 0, restingTint: nil, sources: [])
        if let pickupPlate { LoomLayerTransaction.still { pickupPlate.frame = frame } }
    }

    private func makePickup() {
        if lens != nil, let glass = LoomLensLayers.make(in: host) {
            pickupLens = glass
            raise(glass, picked: true)
        } else {
            let plate = Self.makePlate()
            plate.cornerRadius = 28
            plate.backgroundColor = liftedPlate.backgroundColor
            plate.borderColor = liftedPlate.borderColor
            pickupPlate = plate
            host.addSublayer(plate)
        }
    }

    private func land(_ frame: CGRect, _ transition: LoomSegmentsTransition) {
        pickupLens?.update(lensFrame: frame, progress: 0, backingScale: pixelScale, animation: lensAnimation(transition), restingBlurRadius: 0, restingTint: nil, sources: [])
        if let pickupPlate { fade(pickupPlate, to: 0, transition: transition) }
        let cleanup = DispatchWorkItem { [weak self] in self?.dropPickup() }
        pickupCleanup = cleanup
        DispatchQueue.main.asyncAfter(deadline: .now() + transition.duration, execute: cleanup)
    }

    private func clearPickup() {
        pickupCleanup?.cancel()
        pickupCleanup = nil
        LoomLensLayers.unmount(&pickupLens)
        pickupPlate?.removeFromSuperlayer()
        pickupPlate = nil
        pickupLayer?.zPosition = 0
        pickupLayer = nil
    }
}

extension LoomView {
    func tabGroupChildren(of group: Element, parent: LoomAccessibilityElement) -> [Any] {
        var out: [Any] = []
        var live: [ObjectIdentifier: LoomAccessibilityElement] = [:]
        let exposed = LoomTabGroupElements.exposed(in: group, hasPagers: runtime.hasPagers) { ($0.kind == .segments && $0.renderObject is SegmentsLayer) || accessibilityRole(for: $0) != nil }
        for e in exposed {
            if e.kind == .segments, let layer = e.renderObject as? SegmentsLayer {
                out.append(contentsOf: layer.accessibilityItems(view: self, element: e, parent: parent))
                continue
            }
            let id = ObjectIdentifier(e)
            let ax: LoomAccessibilityElement
            if let cached = parent.tabChildren[id], cached.element === e {
                ax = cached
            } else {
                ax = LoomAccessibilityElement().adopted(by: self, e, parent: parent)
            }
            live[id] = ax
            out.append(ax)
        }
        parent.tabChildren = live
        return out
    }
}
