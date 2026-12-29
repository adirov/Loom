#if !LOOM_ANDROID_DEMO
import CLoomHost
import Foundation
import Loom3D
import LoomCore

public final class PictureSheet {
    public enum Result {
        case failed, unchanged
        case drawn(width: Int, height: Int, texels: [SIMD4<UInt8>])
    }

    private static var last: UInt32 = 0
    private let id: UInt32

    public init() {
        Self.last &+= 1
        id = Self.last
    }

    deinit { loom_panel_close(id) }

    public func draw(_ size: CGSize, scale: Double, with painter: Painter? = nil, _ paint: (Canvas) -> Void) -> Result {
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

final class ScenePanels {
    private(set) var driver: SceneDriver3D?
    private weak var scene: Element?
    func hold(_ driver: SceneDriver3D?, of scene: Element?) {
        self.scene = scene
        guard driver !== self.driver else { return }
        self.driver?.holdsPanels = false
        driver?.holdsPanels = true
        self.driver = driver
    }

    func hits(in scene: Element, at point: CGPoint) -> [Element] {
        guard let driver, scene === self.scene else { return [] }
        return driver.panelHits(at: point).map(\.element)
    }

    func letsPointerThrough(_ element: Element) -> Bool {
        driver?.letsPointerThrough(element) == true
    }
}
#endif
