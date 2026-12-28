import CLoomHost
import Foundation
import LoomCore
import LoomGeometry
#if LOOM_PORTABLE
@_spi(LoomDesktop) import LoomUI
#endif

final class ExternalGlassPress {
    public weak var element: Element?
    let id: String
    let forwarded: Bool
    let from: LoomTransform3D
    let target: LoomTransform3D
    let start: Double
    let timing: LoomCurve?
    let length: Double

    init(_ element: Element, from: LoomTransform3D, to target: LoomTransform3D, start: Double, timing: LoomCurve?, forwarded: Bool) {
        self.forwarded = forwarded
        (self.element, id, self.from, self.target, self.start, self.timing) = (element, element.style.id, from, target, start, timing)
        let size = element.layerFrame.size, frame = Painter.glassFrame
        let way = max(abs(from.m11 - target.m11) * size.width + abs(from.m41 - target.m41), abs(from.m22 - target.m22) * size.height + abs(from.m42 - target.m42))
        length = timing.flatMap { timing in
            stride(from: timing.duration, to: 0, by: -frame).first { Double(way) * abs(1 - timing.progress(at: $0 - frame)) > 0.05 }
        } ?? 0
    }

    static func supports(_ transform: LoomTransform3D) -> Bool {
        var planar = LoomTransform3D.identity
        (planar.m11, planar.m22, planar.m41, planar.m42) = (transform.m11, transform.m22, transform.m41, transform.m42)
        return transform == planar && planar.m11 > 0 && planar.m22 > 0
            && [planar.m11, planar.m22, planar.m41, planar.m42].allSatisfy { Float($0).isFinite }
    }

    func isMoving(at time: Double) -> Bool { time - start < length }

    private var sample: (time: Double, pose: LoomTransform3D)?

    func transform(at time: Double) -> LoomTransform3D {
        guard let timing, isMoving(at: time) else { return target }
        if let sample, sample.time == time { return sample.pose }
        let pose = from.interpolated(to: target, by: CGFloat(timing.progress(at: time - start)))
        sample = (time, pose)
        return pose
    }
}

extension Painter {
    func setExternalGlassPress(_ element: Element, to target: LoomTransform3D, timing: LoomCurve?, forwarded: Bool = false) {
        let key = ObjectIdentifier(element)
        let held = externalGlassPresses[key].flatMap { $0.element === element && $0.id == element.style.id ? $0 : nil }
        let target = reducesMotion && element !== tabs?.group ? .identity : target
        let timing = reducesMotion ? nil : timing
        if let held, held.forwarded == forwarded, held.target == target, timing != nil { return }
        if held == nil, target.isIdentity { return }
        let now = GlassClock.now()
        let from = held?.transform(at: now) ?? .identity
        let curve = from == target ? nil : timing
        if target.isIdentity, curve == nil {
            externalGlassPresses[key] = nil
        } else {
            externalGlassPresses[key] = ExternalGlassPress(element, from: from, to: target, start: now, timing: curve, forwarded: forwarded)
        }
        loom_host_redraw()
    }

    func prepareExternalGlassPresses(in root: Element, forwardedOnly: Bool = false) -> Bool {
        guard !externalGlassPresses.isEmpty else { return false }
        externalGlassPressTime = GlassClock.now()
        var moving = false
        externalGlassPresses = externalGlassPresses.filter { _, press in
            guard let element = press.element, element.style.id == press.id, element === tabs?.group || canPressGlass(element, in: root) else { return false }
            let moves = !reducesMotion && press.isMoving(at: externalGlassPressTime)
            if moves && (!forwardedOnly || press.forwarded) { moving = true }
            return moves || !press.target.isIdentity
        }
        return moving
    }

    func shownGlassPress(_ press: ExternalGlassPress) -> LoomTransform3D {
        reducesMotion ? press.target : press.transform(at: externalGlassPressTime)
    }

    func externalGlassPose(_ element: Element, size: CGSize) -> Affine? {
        guard let press = externalGlassPresses[ObjectIdentifier(element)], press.element === element else { return nil }
        let pose = shownGlassPress(press)
        guard !pose.isIdentity else { return nil }
        let anchor = element.style.transformAnchor
        let x = Double(size.width * anchor.x), y = Double(size.height * anchor.y)
        let scaleX = Double(pose.m11), scaleY = Double(pose.m22)
        return Affine(a: scaleX, d: scaleY, tx: x * (1 - scaleX) + Double(pose.m41), ty: y * (1 - scaleY) + Double(pose.m42))
    }

    func cancelExternalGlassPresses() {
        guard !externalGlassPresses.isEmpty else { return }
        externalGlassPresses = externalGlassPresses.filter { _, press in press.target.isIdentity }
        loom_host_redraw()
    }
}

#if LOOM_PORTABLE
@_spi(LoomDesktop) extension Screen: LoomDesktopGlassPressSurface {
    public func canPressGlass(_ element: Element) -> Bool {
        painter.canPressGlass(element, in: runtime.root)
    }

    public func pressGlass(_ element: Element, transform: LoomTransform3D?, timing: LoomCurve?) -> Bool {
        let target = transform ?? .identity
        guard ExternalGlassPress.supports(target) else { return false }
        painter.setExternalGlassPress(element, to: target, timing: timing, forwarded: true)
        return true
    }

    public func pressedGlassFrame(of element: Element) -> CGRect? {
        guard painter.externalGlassPresses[ObjectIdentifier(element)]?.id == element.style.id else { return nil }
        let bounds = CGRect(origin: .zero, size: element.layerFrame.size)
        guard let press = painter.externalGlassPose(element, size: bounds.size), canPressGlass(element) else { return nil }
        return press.then(layer(element)).bounds(bounds)
    }

    public func cancelExternalGlassPresses() {
        painter.cancelExternalGlassPresses()
        for child in nested.values { child.cancelExternalGlassPresses() }
    }
}
#endif
