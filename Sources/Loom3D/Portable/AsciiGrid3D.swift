import Foundation
import CLoomBridge
import LoomSIMD

struct AsciiGrid3D {
    static let maxFineCells = 4096
    static let maxFineRects = 8

    let cellPixels: SIMD2<Int>
    let grid: SIMD2<Int>
    let sceneSize: SIMD2<Int>
    var gridPixels: SIMD2<Int> { grid &* cellPixels }
    var cellBytes: Int { grid.x * grid.y * 8 }

    init(drawable: SIMD2<Int>, scale: Float, config: Ascii3DConfig, budget: Int, bytesPerPixel: Int) {
        self = Self.layout(drawable, scale, config, budget, bytesPerPixel) ?? Self(cellPixels: .zero, grid: .zero, sceneSize: .zero)
    }

    private init(cellPixels: SIMD2<Int>, grid: SIMD2<Int>, sceneSize: SIMD2<Int>) {
        self.cellPixels = cellPixels
        self.grid = grid
        self.sceneSize = sceneSize
    }

    static func desktop(drawable: SIMD2<Int>, scale: Float, config: Ascii3DConfig, budget: Int) -> AsciiGrid3D? {
        layout(drawable, scale, config, budget, nil)
    }

    private static func layout(_ drawable: SIMD2<Int>, _ scale: Float, _ config: Ascii3DConfig, _ budget: Int, _ pixel: Int?) -> AsciiGrid3D? {
        guard let w = UInt32(exactly: drawable.x), let h = UInt32(exactly: drawable.y) else { return nil }
        var settings = [w, h, scale.bitPattern, config.cell.x.bitPattern, config.cell.y.bitPattern]
        if let pixel { settings.append(UInt32(clamping: pixel)) }
        var result = [UInt32](repeating: 0, count: 6)
        guard loom_ascii_3d_grid(settings, settings.count, max(0, budget), &result, 6) == LOOM_BRIDGE_DONE else { return nil }
        func pair(_ i: Int) -> SIMD2<Int> { SIMD2(Int(result[i]), Int(result[i + 1])) }
        return AsciiGrid3D(cellPixels: pair(0), grid: pair(2), sceneSize: pair(4))
    }

    static func projection(gridPixels: SIMD2<Int>, view: SIMD2<Int>) -> M4 {
        let sx = Float(view.x) / Float(max(1, gridPixels.x)), sy = Float(view.y) / Float(max(1, gridPixels.y))
        var m = M4(diagonal: F4(sx, sy, 1, 1))
        m.columns.3 = F4(sx - 1, 1 - sy, 0, 1)
        return m
    }

    static func fineCellRects(cellPixels: SIMD2<Int>, grid: SIMD2<Int>, _ rects: [SIMD4<Float>], target: SIMD2<Int>) -> [SIMD4<Float>] {
        guard !rects.isEmpty else { return [] }
        var result = [SIMD4<Float>](repeating: .zero, count: maxFineRects)
        let count = loom_ascii_3d_fine(cellPixels.x, cellPixels.y, grid.x, grid.y, target.x, target.y,
                                       rects, min(rects.count, 32) * 4, &result, maxFineRects * 4)
        return Array(result.prefix(count))
    }
}

extension Scene3DModel {
    func asciiDetailRects(_ viewProj: M4) -> ([SIMD4<Float>], Int) {
        var rects: [SIMD4<Float>] = []
        var level = 2
        for n in nodes where n.hasBounds && n.shown && (n.asciiStyle == AsciiNodeStyle.heroDetail.rawValue || n.asciiStyle == AsciiNodeStyle.standardDetail.rawValue) {
            var lo = SIMD2<Float>(repeating: .greatestFiniteMagnitude), hi = SIMD2<Float>(repeating: -.greatestFiniteMagnitude)
            var visible = true
            for corner in 0 ..< 8 {
                let p = F3(corner & 1 == 0 ? n.lo.x : n.hi.x, corner & 2 == 0 ? n.lo.y : n.hi.y, corner & 4 == 0 ? n.lo.z : n.hi.z)
                let c = viewProj * F4(p, 1)
                guard c.w > 1e-3 else { visible = false; break }
                let uv = SIMD2<Float>((c.x / c.w + 1) / 2, (1 - c.y / c.w) / 2)
                lo = simd_min(lo, uv)
                hi = simd_max(hi, uv)
            }
            guard visible, hi.x > 0, hi.y > 0, lo.x < 1, lo.y < 1 else { continue }
            rects.append(SIMD4(lo.x, lo.y, hi.x, hi.y))
            level = max(level, Int(n.asciiDetail))
            if rects.count >= 32 { break }
        }
        return (rects, level)
    }
}
