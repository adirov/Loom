#if !LOOM_ANDROID_DEMO
import CLoomHost
import Foundation
import Loom2D
import LoomCore
import LoomUI

struct BodySyncStamp: Equatable {
    let changes: Int
    let moves: Int
    let rows: Int
    let scale: CGFloat
    let isFocused: Bool
    let actions: UInt64
}

extension Screen: LoomPhysicsHost {
    #if !LOOM_PORTABLE
    public var effectBudget: LoomEffectBudget? { nil }
    #else
    public var effectBudget: LoomEffectBudget? { hostingView?.effectBudget }
    #endif
    public var pixelsPerPoint: CGFloat { scale }
    public var usesPortableEffects: Bool { true }
    public var physicsTheme: LoomTheme {
        LoomTheme(colors: painter.palette.colors.mapValues {
            LoomColor.loomSRGB(red: CGFloat($0.r), green: CGFloat($0.g), blue: CGFloat($0.b), alpha: CGFloat($0.a))
        }, isDark: painter.palette.isDark)
    }
    public var isPhysicsFocused: Bool { painter.glass.keyWindow() }
    public var hasPhysicsWindow: Bool { true }

    public func beginPhysicsLetters(_ element: Element) -> LoomPhysicsLetters? {
        let key = ObjectIdentifier(element)
        guard let letters = DesktopPhysicsLetters(element: element, type: type, onEnd: { [weak self] in self?.physicsLetterSets[key] = nil }) else { return nil }
        physicsLetterSets[key] = WeakPhysicsLetters(value: letters)
        return letters
    }

    func paintConfetti(in container: Element, _ canvas: Canvas) {
        guard container.style.physics != .null, let samples = physicsSimulation?.particleSamples(in: container), !samples.isEmpty else { return }
        let area = canvas.t.area(CGRect(origin: .zero, size: container.frame.size))
        loom_clip_push(Float(area.left), Float(area.top), Float(area.width), Float(area.height))
        defer { loom_clip_pop() }
        for sample in samples {
            let ink = Ink(rgb: sample.rgb, Double(sample.alpha))
            let px = Double(sample.px), py = Double(sample.py)
            let axx = Double(sample.axx), axy = Double(sample.axy)
            let ayx = Double(sample.ayx), ayy = Double(sample.ayy)
            func point(_ u: Double, _ v: Double) -> CGPoint {
                CGPoint(x: px + u * axx + v * ayx, y: py + u * axy + v * ayy)
            }
            let polygon = sample.shape == 1 ? (0..<12).map { i in
                let angle = Double.pi * Double(i) / 6
                return point(cos(angle), sin(angle))
            } : [point(-1, -1), point(1, -1), point(1, 1), point(-1, 1)]
            canvas.fill(polygon, ink)
        }
    }

    func paintPhysicsLetters(_ element: Element, _ placed: Typesetter.Placed, _ canvas: Canvas, _ visible: Area) -> Bool {
        let key = ObjectIdentifier(element)
        guard let letters = physicsLetterSets[key]?.value, letters.isActive else {
            physicsLetterSets[key] = nil
            return false
        }
        return letters.draw(placed, canvas, visible)
    }

    func makePhysics() -> LoomPhysicsSimulation? {
        guard runtime.pageSession == nil, LoomPhysicsSimulation.applies(to: document) else { return nil }
        return LoomPhysicsSimulation(host: self, document: document, pointerTime: { [clock] in clock.now })
    }

    public func physicsPoint(_ point: CGPoint, in container: Element) -> CGPoint? { inside(point, of: container) }

    public func shownPoint(_ point: CGPoint, of container: Element) -> CGPoint { window(container).apply(point) }

    public func interactiveElement(at point: CGPoint) -> Element? { hit(point, Self.interactive)?.element }

    public func handlePhysics(_ name: String, _ arguments: [Value]) { _ = runtime.handle(name, arguments) }

    public func physicsPictureChanged() { loom_host_redraw() }

    @discardableResult func bodyPointer(_ phase: BodyPointer, _ p: CGPoint) -> Bool {
        #if LOOM_PORTABLE && !os(Android)
        if drawsRustPage, painter.bodies != nil { return hostedPage?.physicsPointer(phase.rawValue, p) == true }
        #endif
        guard let physicsSimulation else { return false }
        switch phase {
        case .down: return physicsSimulation.pointerDown(at: p)
        case .drag: return physicsSimulation.pointerDragged(to: p)
        case .up: return physicsSimulation.pointerUp(at: p)
        case .cancel: physicsSimulation.pointerCancelled(); return false
        }
    }
}

extension LoomPhysicsSimulation: ElementBodies {
    func placement(of element: Element) -> BodyPlacement? {
        pose(of: element).map { BodyPlacement(shift: CGPoint(x: $0.dx, y: $0.dy), cos: Double($0.cos), sin: Double($0.sin)) }
    }

    func hides(_ element: Element) -> Bool { isBroken(element) }

    func chains(in container: Element) -> [BodyChain] {
        chainLines(in: container).map { BodyChain(points: $0.points, width: Double($0.width), color: $0.color.flatMap { ColorRef($0) }) }
    }

    func softBodies(in container: Element) -> [SoftBody] { deformableLooks(in: container).map(SoftBody.init) }

    func softBody(of element: Element) -> SoftBody? { deformableLook(of: element).map(SoftBody.init) }

    func camera(of container: Element) -> Affine? {
        camera(of: container).map { Affine.scale(Double($0.zoom), Double($0.zoom)).then(.translation(Double($0.offset.x), Double($0.offset.y))) }
    }
}

private extension SoftBody {
    init(_ look: LoomDeformableLook) {
        element = look.element
        switch look.form {
        case let .body(outline): form = .body(outline)
        case let .edges(edges, width): form = .edges(edges, width: Double(width))
        case let .particles(centers, radius): form = .particles(centers, radius: Double(radius))
        }
    }
}
#else
import Foundation

extension Screen {
    @discardableResult func bodyPointer(_ phase: BodyPointer, _ p: CGPoint) -> Bool { false }
}
#endif

enum BodyPointer: Int { case down = 4, drag, up, cancel }
