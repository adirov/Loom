import CLoomBridge
import CLoomHost
import Foundation
import LoomGeometry

struct ScrollBend {
    let head: Area
    let edge: Area
    let source: Area
    public let fade: Float
    let geometry: [Float]

    private static let alphas = LoomScrollBendLayout.maskAlphas.map { Float($0) }
    private static let length = loom_scroll_bend_length()

    init?(_ size: CGSize, _ canvas: Canvas, _ clips: [RoundedClip]) {
        #if LOOM_ANDROID_DEMO
        return nil
        #else
        let t = canvas.t
        let view = LoomBendView(a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty, width: size.width, height: size.height, scale: canvas.scale)
        var corners = [Double]()
        corners.reserveCapacity(8 * clips.count)
        for clip in clips {
            let rect = clip.rect, r = clip.radii
            corners += [rect.minX, rect.minY, rect.maxX, rect.maxY, r.tl, r.tr, r.br, r.bl]
        }
        var values = [Float](repeating: 0, count: Self.length)
        let plan = loom_scroll_bend(view, corners, corners.count, &values, values.count)
        guard plan.valid else { return nil }
        func area(_ r: LoomControlRect) -> Area { Area(left: r.x, top: r.y, right: r.x + r.width, bottom: r.y + r.height) }
        (head, edge, source, fade, geometry) = (area(plan.head), area(plan.edge), area(plan.source), plan.fade, values)
        #endif
    }

    func finish(cancelled: Bool) -> Bool {
        loom_bend_finish(
            cancelled ? 0 : Float(edge.height), fade, Float(head.height),
            geometry, geometry.count, Self.alphas, Self.alphas.count
        )
    }
}
