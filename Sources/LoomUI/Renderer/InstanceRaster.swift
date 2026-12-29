import CLoomHost
import Foundation
import LoomCore
@_spi(LoomDesktop) import LoomUI

struct InstancePixels {
    let width: Int
    let height: Int
    let bgra: [UInt8]
}

struct InstanceTexture {
    let grid: LoomShaderInstanceGrid
    let width: Int
    let height: Int
    let bgra: [UInt8]
    let linear: Bool

    static func accepts(width: Int, height: Int) -> Bool {
        LoomShaderTextureSpec.valid(width, height)
    }

    init?(width: Int, height: Int, bgra: [UInt8], columns: Int = 1, rows: Int = 1, linear: Bool = true) {
        guard Self.accepts(width: width, height: height), bgra.count == width * height * 4,
              let grid = LoomShaderInstanceGrid(columns: columns, rows: rows) else { return nil }
        self.grid = grid
        self.width = width
        self.height = height
        self.bgra = bgra
        self.linear = linear
    }

    init?(_ pixels: InstancePixels, columns: Int, rows: Int, linear: Bool) {
        self.init(width: pixels.width, height: pixels.height, bgra: pixels.bgra, columns: columns, rows: rows, linear: linear)
    }
}

enum InstanceRaster {
    static func draw(_ packed: [Float], width: Int, height: Int, size: CGSize, fragment: LoomShaderMachine?,
                     texture: InstanceTexture?, inputs: [BoundInput], arguments: [SIMD4<Float>], time: Float, covers: Bool) -> [UInt8] {
        var color = [SIMD4<Float>](repeating: .zero, count: width * height)
        if !inputs.isEmpty {
            fragment?.sampler = { image, uv, level in
                guard image == .input0 || image == .input1, let input = image == .input0 ? inputs.first : inputs.dropFirst().first else { return .zero }
                return input.sample(uv, level: level ?? 0)
            }
        }
        defer { if !inputs.isEmpty { fragment?.sampler = { _, _, _ in .zero } } }
        guard packed.isEmpty || LoomShaderMachine.drawRecords(packed, fragment: fragment, width: width, size: SIMD2(Float(size.width), Float(size.height)),
                                                              arguments: arguments, time: time, texture: texture?.bgra ?? [], columns: texture?.width ?? 0,
                                                              linear: texture?.linear ?? false, into: &color) else { return [] }
        return LoomShaderMachine.bgra(color, covers: covers)
    }
}
