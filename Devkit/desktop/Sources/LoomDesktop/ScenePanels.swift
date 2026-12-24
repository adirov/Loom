#if os(Linux) || os(Windows)
import CLoomHost
import Foundation
import Loom3D
import LoomCore

final class PictureSheet {
    enum Result {
        case failed, unchanged
        case drawn(width: Int, height: Int, texels: [SIMD4<UInt8>])
    }

    private static var last: UInt32 = 0
    private let id: UInt32

    init() {
        Self.last &+= 1
        id = Self.last
    }

    deinit { loom_panel_close(id) }

    func draw(_ size: CGSize, scale: Double, with painter: Painter? = nil, _ paint: (Canvas) -> Void) -> Result {
        loom_panel_begin(Float(size.width), Float(size.height))
        var canvas = Canvas()
        canvas.scale = scale
        if let painter { _ = painter.glass.capture { paint(canvas) } } else { paint(canvas) }
        let made = loom_panel_end(id, Float(scale))
        guard made.state != 0 else { return .failed }
        guard made.state == 2 else { return .unchanged }
        let width = Int(made.width), height = Int(made.height)
        var texels = [SIMD4<UInt8>](repeating: .zero, count: width * height)
        return loom_panel_copy(id, &texels, texels.count * 4) ? .drawn(width: width, height: height, texels: texels) : .failed
    }
}

final class ScenePanels: ElementBodies {
    private unowned let screen: Screen
    private(set) var driver: SceneDriver3D?
    private weak var scene: Element?
    var bodies: ElementBodies?
    private var pointer: CGPoint?
    private var sheets: [ObjectIdentifier: PictureSheet] = [:]
    private var painted: Element?
    private(set) var pictures = 0

    init(_ screen: Screen) { self.screen = screen }

    func hold(_ driver: SceneDriver3D?, of scene: Element?) {
        self.scene = scene
        guard driver !== self.driver else { return }
        self.driver?.holdsPanels = false
        driver?.holdsPanels = true
        self.driver = driver
        sheets = [:]
    }

    func release(from driver: SceneDriver3D) {
        if driver === self.driver { sheets = [:] }
    }

    func paint(in driver: SceneDriver3D, backing: Double) {
        guard driver === self.driver else { return }
        let views = driver.panelViews(backing: CGFloat(backing))
        let live = Set(views.map { ObjectIdentifier($0.element) })
        if sheets.keys.contains(where: { !live.contains($0) }) { sheets = sheets.filter { live.contains($0.key) } }
        for view in views { paint(view, driver) }
    }

    private func paint(_ view: PanelView3D, _ driver: SceneDriver3D) {
        let painter = screen.painter, element = view.element, size = element.frame.size, scale = Double(view.scale)
        let sheet = sheets[ObjectIdentifier(element)] ?? PictureSheet()
        sheets[ObjectIdentifier(element)] = sheet
        painted = element
        let made = sheet.draw(size, scale: scale, with: painter) { painter.draw(element, painter.look(element), $0, Area(CGRect(origin: .zero, size: size))) }
        painted = nil
        guard case let .drawn(width, height, texels) = made else {
            if case .failed = made { driver.show(nil, for: element) }
            return
        }
        pictures += 1
        driver.show(PanelPicture3D(width: width, height: height, extent: CGSize(width: Double(size.width) * scale, height: Double(size.height) * scale), texels: texels), for: element)
    }

    func hits(in scene: Element, at point: CGPoint) -> [Element] {
        guard let driver, scene === self.scene else { return [] }
        pointer = point
        return driver.panelHits(at: point).map(\.element)
    }

    func aim(at point: CGPoint) {
        guard let scene else { return }
        pointer = screen.window(scene).inverse?.apply(point)
    }

    func letsPointerThrough(_ element: Element) -> Bool {
        guard let driver, let panel = sequence(first: element, next: \.parent).first(where: { $0.style.panel3d != .null }) else { return false }
        return driver.letsPointerThrough(panel)
    }

    func placement(of element: Element) -> BodyPlacement? { placement(of: element, stableAnchor: nil) }

    func placement(of element: Element, stableAnchor: CGPoint?) -> BodyPlacement? {
        guard element.style.panel3d != .null else { return bodies?.placement(of: element) }
        if element === painted { return BodyPlacement(pose: Affine()) }
        guard let projection = driver?.panelProjection(of: element) else { return nil }
        let middle = CGPoint(x: element.frame.width / 2, y: element.frame.height / 2)
        let anchor = stableAnchor ?? pointer.flatMap(projection.unproject)
        guard let tangent = anchor.flatMap(projection.tangent) ?? projection.tangent(at: middle) else { return nil }
        return BodyPlacement(pose: Affine(a: tangent.a, b: tangent.b, c: tangent.c, d: tangent.d, tx: tangent.tx, ty: tangent.ty))
    }

    func hides(_ element: Element) -> Bool { bodies?.hides(element) ?? false }

    func chains(in container: Element) -> [BodyChain] { bodies?.chains(in: container) ?? [] }

    func softBodies(in container: Element) -> [SoftBody] { bodies?.softBodies(in: container) ?? [] }

    func softBody(of element: Element) -> SoftBody? { bodies?.softBody(of: element) }

    func camera(of container: Element) -> Affine? { bodies?.camera(of: container) }
}
#endif
