import Foundation
import LoomCore

struct LoomPosedLayer: Equatable {
    var size = CGSize.zero
    var toView = CGAffineTransform.identity

    var frame: CGRect { CGRect(origin: .zero, size: size).applying(toView) }

    var scale: CGSize {
        let frame = frame
        return CGSize(width: size.width > 0 ? frame.width / size.width : 1, height: size.height > 0 ? frame.height / size.height : 1)
    }

    func visible(in bounds: CGRect) -> CGRect {
        guard abs(toView.a * toView.d - toView.b * toView.c) > 1e-6 else { return .null }
        return bounds.applying(toView.inverted())
    }
}

struct LoomHostedDocument<Host: LoomHitWalkHost> {
    let runtime: LoomRuntime
    let host: Host
    var pageOffset: CGFloat?

    func element(id: String) -> Element? {
        if runtime.root.style.id == id { return runtime.root }
        return runtime.root.descendant(id: id)
    }

    func posedFrame(of element: Element) -> CGRect { posed(element.frame, of: element) }

    func posedLayerFrame(of element: Element) -> CGRect { posed(Self.layerFrame(of: element), of: element) }

    func posedLayerFrame(of element: Element, in root: Element) -> CGRect {
        posed(Self.layerFrame(of: element), of: element, in: root).offsetBy(dx: -root.frame.minX, dy: -root.frame.minY)
    }

    func posedLayer(of element: Element, in root: Element? = nil) -> LoomPosedLayer {
        let own = Self.layerFrame(of: element)
        var toView = CGAffineTransform(translationX: own.minX, y: own.minY), p = element === root ? nil : element.parent
        if let t = pose(element) { toView = toView.concatenating(t) }
        while let x = p {
            p = x === root ? nil : x.parent
            if x.kind.isTransparent { continue }
            let scrolled = x.kind.isScroll ? x.scrollOffset : .zero
            toView = toView.concatenating(CGAffineTransform(translationX: x.frame.minX - scrolled.x, y: x.frame.minY - scrolled.y))
            if let t = pose(x) { toView = toView.concatenating(t) }
        }
        if let root { toView = toView.concatenating(CGAffineTransform(translationX: -root.frame.minX, y: -root.frame.minY)) }
        return LoomPosedLayer(size: own.size, toView: toView)
    }

    func placedFrame(of element: Element) -> CGRect { lifted(element.frame, above: element) }

    func opacity(of element: Element, atRest: CGFloat) -> CGFloat { scrollPath(of: element)?.change.opacity ?? atRest }

    private func scrollPath(of element: Element) -> (change: LoomScrollPath.Change, corner: CGPoint)? {
        guard let pageOffset, let path = LoomScrollPath(element), let change = path.change(at: pageOffset) else { return nil }
        let frame = Self.layerFrame(of: element), corner = path.corner(of: frame.size)
        return (change, CGPoint(x: frame.minX + corner.x, y: frame.minY + corner.y))
    }

    private func pose(_ element: Element) -> CGAffineTransform? {
        guard let path = scrollPath(of: element) else { return Host.pose(element) }
        return path.change.carrying(Host.pose(element) ?? .identity, about: path.corner)
    }

    private static func layerFrame(of element: Element) -> CGRect { element.insetsLayer ? element.frame.inset(by: element.style.padding) : element.frame }

    func posedPoint(_ local: CGPoint, in element: Element) -> CGPoint {
        posed(CGRect(x: element.frame.minX + local.x, y: element.frame.minY + local.y, width: 0, height: 0), of: element).origin
    }

    private func posed(_ frame: CGRect, of element: Element, in root: Element? = nil) -> CGRect {
        lifted(pose(element).map(frame.applying) ?? frame, above: element, in: root)
    }

    private func lifted(_ frame: CGRect, above element: Element, in root: Element? = nil) -> CGRect {
        var r = frame, p = element === root ? nil : element.parent
        while let x = p {
            p = x === root ? nil : x.parent
            if x.kind.isTransparent { continue }
            r = r.offsetBy(dx: x.frame.minX, dy: x.frame.minY)
            if x.kind.isScroll { r = r.offsetBy(dx: -x.scrollOffset.x, dy: -x.scrollOffset.y) }
            if let t = pose(x) { r = r.applying(t) }
        }
        return r
    }

    func hit(_ point: CGPoint, where match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        host.hit(runtime.root, point, match)
    }

    func clickTarget(at point: CGPoint) -> Element? { hit(point, where: isClickable)?.element }

    func takesClick(at point: CGPoint) -> Bool { clickTarget(at: point) != nil }

    func click(at point: CGPoint) -> Bool {
        guard let (e, local) = hit(point, where: isClickable) else { return false }
        if runtime.hasBusy, e.isInBusySubtree { return false }
        if e.kind == .toggle {
            if runtime.write(.bool(e.style.value == 0), to: e, directInput: true), e.style.binding == nil { return true }
            if let action = e.style.onTap { runtime.perform(action: action, on: e, arguments: [], directInput: true) }
            return true
        }
        guard let action = e.style.onTap else { return false }
        var arguments: [Value] = []
        if e.style.tapPoint {
            arguments = [.double(Double(local.x)), .double(Double(local.y)), .double(Double(point.x)), .double(Double(point.y)), .list([])]
        }
        runtime.perform(action: action, on: e, arguments: arguments, directInput: true)
        return true
    }

    private func isClickable(_ e: Element) -> Bool {
        if e.style.disabled { return false }
        if e.kind == .toggle { return e.style.binding != nil || e.style.onChange != nil || e.style.onTap != nil }
        return e.style.onTap != nil
    }
}

extension LoomLayerHost {
    public func startSources() { runtime.activateSources() }
    public func publish(_ name: String, _ value: Value) { runtime.publish(name, value) }
    public func set(_ name: String, _ value: Value) { runtime.set(name, value) }
    public func value(of name: String) -> Value? { runtime.value(of: name) }

    @discardableResult
    public func handle(_ name: String, _ arguments: [Value] = []) -> Bool { runtime.handle(name, arguments) }

    func measure(_ proposal: CGSize? = nil) -> CGSize {
        let size = proposal ?? CGSize(width: fittingWidth ?? .infinity, height: .infinity)
        return LoomHostedDocumentCycle.fitted(layoutEngine.measurePage(runtime, size))
    }
}

extension LoomDocumentLayer {
    func replaceHost(_ previous: LoomLayerHost?) {
        guard host !== previous else { return }
        previous?.layer.removeFromSuperlayer()
        guard let host else { return }
        host.scale = contentsScale
        addSublayer(host.layer)
    }
}
