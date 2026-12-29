import Foundation
import LoomCore
import LoomGeometry

final class PointerTilts {
    struct Tilt {
        var matrix: Affine?
        var whole: Homography?
        var color: Ink?
        var visible: Bool
        var moving: Bool
    }

    private final class Host: LoomPointerTransformHost {
        private weak var owner: PointerTilts?
        init(_ owner: PointerTilts) { self.owner = owner }
        var isAttached: Bool { owner != nil }
        var reducesMotion: Bool { owner?.reducesMotion == true }
        var framePeriod: Double { 0 }
        func startFrames(_ tick: @escaping (Double) -> Void) -> () -> Void {
            owner?.tick = tick
            return { [weak owner] in owner?.tick = nil; owner?.lastStepTime = nil }
        }
        func commit(disablingActions: Bool, _ changes: () -> Void) { changes() }
        func localPoint(_ point: CGPoint, for reference: Element) -> CGPoint? { owner?.localPoint(point, for: reference) }
        func metrics(of layer: Element) -> (size: CGSize, scale: CGFloat) { (size: layer.layerFrame.size, scale: CGFloat(owner?.scale ?? 1)) }
        func apply(_ binding: LoomPointerTransformBinding<Element>, throttled: Bool) { binding.writeShader(throttled: throttled) }
        func posesChanged() { owner?.moved = true }
    }

    private let nodes: Set<Int32>
    private let scrollPaths: ScrollPaths?
    private var driver: LoomPointerTransformDriver<Host>?
    private var tick: ((Double) -> Void)?
    private var lastStepTime: Double?
    private var time = 0.0
    private var visited: Set<ObjectIdentifier> = [], rolling: Set<ObjectIdentifier> = []
    private var locals: [ObjectIdentifier: CGPoint?] = [:]
    private var moved = false
    private(set) var reducesMotion = false
    private(set) var specifications = 0
    var scale = 1.0
    var bodies: ElementBodies?

    init(_ document: Document, _ scrollPaths: ScrollPaths?) {
        self.scrollPaths = scrollPaths
        nodes = document.uses(.pointerTransform) ? document.memoized("tiltedNodes") { document.nodes(using: .pointerTransform) } : []
        if !nodes.isEmpty { driver = LoomPointerTransformDriver(host: Host(self), frozen: false) }
    }

    var isEmpty: Bool { driver == nil }
    var isFrozen: Bool { driver?.isFrozen == true }
    var isSuspended: Bool { driver?.isSuspended == true }
    var isRunning: Bool { driver?.isRunning == true }

    var pointer: CGPoint? {
        get { driver?.point }
        set {
            guard let driver else { return }
            locals.removeAll(keepingCapacity: true)
            driver.move(to: newValue)
        }
    }

    func setFrozen(_ value: Bool) { driver?.setFrozen(value) }
    func setSuspended(_ value: Bool) { driver?.setSuspended(value) }

    @discardableResult
    func reset() -> Bool {
        locals.removeAll(keepingCapacity: true)
        guard let driver, driver.reset() else { return false }
        moved = true
        return true
    }

    func begin(at time: Double, reducesMotion: Bool) {
        guard let driver else { return }
        visited.removeAll(keepingCapacity: true)
        rolling.removeAll(keepingCapacity: true)
        locals.removeAll(keepingCapacity: true)
        self.time = time
        if self.reducesMotion != reducesMotion {
            self.reducesMotion = reducesMotion
            if reducesMotion, driver.reset() { moved = true }
        }
        if !reducesMotion { driver.reaim() }
        if let tick, let last = lastStepTime, time > last {
            lastStepTime = time
            tick(time - last)
        } else if tick != nil, lastStepTime == nil { lastStepTime = time }
    }

    func end() {
        guard let driver else { return }
        driver.prune { visited.contains(ObjectIdentifier($0)) }
        if tick != nil, lastStepTime == nil { lastStepTime = time }
    }

    func tilt(_ e: Element, _ palette: Palette, _ generation: Int) -> Tilt? {
        guard let driver, nodes.contains(e.node) else { return nil }
        let previous = driver.binding(of: e)
        let plan = LoomPointerBindingPlan.make(for: e, layer: e, previous: previous, paletteGeneration: generation) { ref in
            palette.ink(ref).map { LoomColor.loomSRGB(red: CGFloat($0.r), green: CGFloat($0.g), blue: CGFloat($0.b), alpha: CGFloat($0.a)) }
        }
        let binding: LoomPointerTransformBinding<Element>
        switch plan {
        case .remove:
            driver.remove(e)
            return nil
        case let .update(existing, controls, _):
            binding = existing
            let roll = existing.state.roll
            driver.update(existing, controls)
            if existing.shaderArgument != nil, existing.state.roll != roll { rolling.insert(ObjectIdentifier(e)) }
        case let .replace(made, controls, _):
            let prior = previous.map { SIMD4($0.state.pose, $0.state.roll) } ?? .zero
            specifications += 1
            binding = made
            driver.bind(made, controls, to: e)
            if SIMD4(made.state.pose, made.state.roll) != prior { moved = true }
        }
        visited.insert(ObjectIdentifier(e))
        let spec = binding.spec, anchor = e.style.transformAnchor, size = e.layerFrame.size
        return Tilt(matrix: binding.transform.map { Self.flat($0, size: size, anchor: anchor, turns: spec.rotate != 0) },
                    whole: binding.transform.flatMap { Homography(tilted: $0)?.around(Double(size.width * anchor.x), Double(size.height * anchor.y)) },
                    color: binding.color.flatMap(Ink.init),
                    visible: binding.shiftVisible || !spec.hidesWithoutShift, moving: driver.isRunning && binding.state.moving || rolling.contains(ObjectIdentifier(e)))
    }

    func pose(of e: Element) -> (state: LoomPointerTransformState, spec: LoomPointerTransformSpec)? {
        driver?.binding(of: e).map { ($0.state, $0.spec) }
    }

    func aim(_ arguments: inout ShaderArguments, of e: Element) { driver?.binding(of: e)?.inject(into: &arguments.values) }

    func aim(_ passes: inout [LoomShaderPass], of e: Element) { driver?.binding(of: e)?.inject(into: &passes) }

    func movesShader(of e: Element) -> Bool {
        guard let driver, let binding = driver.binding(of: e), binding.shaderArgument != nil else { return false }
        return driver.isRunning && binding.state.moving || rolling.contains(ObjectIdentifier(e))
    }

    func setRoll(_ roll: Double, reference: String) -> Bool { driver?.setRoll(roll, reference: reference) == true }

    func takeMoved() -> Bool {
        defer { moved = false }
        return moved
    }

    private func localPoint(_ point: CGPoint, for reference: Element) -> CGPoint? {
        let id = ObjectIdentifier(reference)
        if let cached = locals[id] { return cached }
        let local = (reference.layoutParent.map { Painter.content($0, bodies, scrollPaths).inverse?.apply(point) } ?? point)
            .map { CGPoint(x: $0.x, y: $0.y - PinnedRow.shift(of: reference)) }
        locals[id] = local
        return local
    }

    static func flat(_ m: LoomTransform3D, size: CGSize, anchor: CGPoint, turns: Bool) -> Affine {
        let w = Double(size.width), h = Double(size.height), ax = w * Double(anchor.x), ay = h * Double(anchor.y)
        func project(_ x: Double, _ y: Double) -> (x: Double, y: Double) {
            let k = max(0.01, x * Double(m.m14) + y * Double(m.m24) + Double(m.m44))
            return ((x * Double(m.m11) + y * Double(m.m21) + Double(m.m41)) / k, (x * Double(m.m12) + y * Double(m.m22) + Double(m.m42)) / k)
        }
        guard w > 0, h > 0 else { return .translation(Double(m.m41), Double(m.m42)) }
        let a = project(-ax, -ay), b = project(w - ax, -ay), c = project(-ax, h - ay), d = project(w - ax, h - ay)
        var out = Affine(a: (b.x + d.x - a.x - c.x) / (2 * w), b: (b.y + d.y - a.y - c.y) / (2 * w), c: (c.x + d.x - a.x - b.x) / (2 * h), d: (c.y + d.y - a.y - b.y) / (2 * h))
        if !turns {
            out.b = 0
            out.c = 0
        }
        let x = w / 2, y = h / 2
        out.tx = (a.x + b.x + c.x + d.x) / 4 + ax - out.a * x - out.c * y
        out.ty = (a.y + b.y + c.y + d.y) / 4 + ay - out.b * x - out.d * y
        return out
    }
}
