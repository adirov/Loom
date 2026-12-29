import LoomCore

typealias LoomShaderInstance = LoomShaderInstanceSpec

@_spi(LoomDesktop) public struct LoomAtlasCell: Equatable {
    public var uv: [Float]
    public var size: (Float, Float)
    public var offset: (Float, Float)

    public init(uv: [Float], size: (Float, Float), offset: (Float, Float)) {
        self.uv = uv
        self.size = size
        self.offset = offset
    }

    public static func == (a: LoomAtlasCell, b: LoomAtlasCell) -> Bool {
        a.uv == b.uv && a.size == b.size && a.offset == b.offset
    }
}

@_spi(LoomDesktop) public class LoomShaderAtlas {
    public final var columns = 1
    public final var rows = 1
    public final var glyphCells: [String: LoomAtlasCell] = [:]
    public final var orderedCells: [LoomAtlasCell] = []

    public init() {}

    public convenience init(_ grid: LoomShaderInstanceGrid) {
        self.init()
        columns = grid.columns
        rows = grid.rows
    }

    public final func cell(index: Int, glyph: String?) -> LoomAtlasCell? {
        if let glyph { return glyphCells[glyph] }
        if !orderedCells.isEmpty { return index < orderedCells.count ? orderedCells[index] : nil }
        guard columns > 1 || rows > 1, let grid = LoomShaderInstanceGrid(columns: columns, rows: rows) else { return nil }
        let rect = grid.rect(at: index)
        return LoomAtlasCell(uv: [rect.x, rect.y, rect.z, rect.w], size: (0, 0), offset: (0, 0))
    }
}

@_spi(LoomDesktop) extension LoomShaderInstanceSpec {
    public static func pack(_ instances: [LoomShaderInstanceSpec], shown: [[Float]], atlas: LoomShaderAtlas?) -> [Float] {
        var out = [Float]()
        out.reserveCapacity(instances.count * floatsPerInstance)
        for (i, instance) in instances.enumerated() {
            let v = i < shown.count ? shown[i] : instance.values
            var x = v[0], y = v[1], w = v[2], h = v[3]
            var rect: [Float] = [0, 0, 1, 1]
            var box: [Float] = [0, 0, 0, 0]
            if let atlas, let cell = atlas.cell(index: instance.cell, glyph: instance.glyph) {
                rect = cell.uv
                box = [cell.offset.0 - cell.size.0 / 2, cell.offset.1 - cell.size.1 / 2, cell.size.0, cell.size.1]
                if w == 0 && h == 0 {
                    w = cell.size.0
                    h = cell.size.1
                    x += cell.offset.0
                    y += cell.offset.1
                }
            }
            out.append(x)
            out.append(y)
            out.append(w)
            out.append(h)
            out.append(v[4])
            out.append(v[5] * .pi / 180)
            out.append(max(0, min(1, v[6])))
            out.append(Float(instance.cell))
            out.append(contentsOf: rect)
            out.append(contentsOf: v[7..<11])
            out.append(contentsOf: box)
        }
        return out
    }
}
