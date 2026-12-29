import CLoomBridge
import Foundation
import LoomBridge

public final class LoomPlacedSpriteLayer {
    fileprivate let width: Int
    fileprivate let height: Int
    fileprivate let object: LoomBridgeObject
    var allocatedPixels: Int { loom_shader_allocated(object.id) }

    public init?(width: Int, height: Int) {
        guard let layer = try? LoomBridgeObject(loom_shader_layer(width, height)) else { return nil }
        self.width = width
        self.height = height
        object = layer
    }

    fileprivate let access = NSLock()

    public func forEachPixel(_ body: (Int, SIMD4<Float>) -> Void) {
        guard access.try() else { return }
        defer { access.unlock() }
        let capacity = Int(LOOM_SHADER_TILE_PIXELS)
        var colors = [SIMD4<Float>](repeating: .zero, count: capacity)
        var index = 0
        while true {
            let tile = loom_shader_tiles(object.id, index, &colors, capacity * 4)
            guard tile.count > 0 else { return }
            var start = tile.start
            for row in stride(from: 0, to: tile.count, by: tile.width) {
                for x in 0..<tile.width {
                    let color = colors[row + x]
                    if any(color .> 0) { body(start + x, color) }
                }
                start += width
            }
            index += 1
        }
    }
}

package struct LoomPlacedSpriteCoverage {
    private let coverage: LoomBridgeObject

    package init?(width: Int, height: Int, size: SIMD2<Float>) {
        guard let object = try? LoomBridgeObject(loom_shader_coverage(width, height, size.x, size.y)) else { return nil }
        coverage = object
    }

    package mutating func add(placer: LoomShaderMachine, count: Int, time: Float, arguments: [SIMD4<Float>]) -> Bool {
        guard count >= 0, arguments.count == 8, placer.cost.isFinite else { return false }
        return withExtendedLifetime(placer) {
            loom_shader_add(coverage.id, placer.worker.id, count, time, arguments, 32)
        }
    }
}

public enum LoomPlacedSprites {
    @discardableResult
    public static func draw(fragment: LoomShaderMachine, placer: LoomShaderMachine, count: Int, size: SIMD2<Float>, width: Int, height: Int,
                            time: Float, arguments: [SIMD4<Float>], into color: inout [SIMD4<Float>]) -> Bool {
        guard (1...16_384).contains(width), (1...16_384).contains(height), color.count == width * height, color.count <= 16 << 20 else { return false }
        return draw(fragment, placer, count, arguments) { args, length, sample, context in
            loom_shader_sprites(fragment.worker.id, placer.worker.id, count, width, height, size.x, size.y, time,
                                args, length, 0, &color, width * height * 4, sample, context)
        }
    }

    @discardableResult
    public static func draw(fragment: LoomShaderMachine, placer: LoomShaderMachine, count: Int, size: SIMD2<Float>, width: Int, height: Int,
                            time: Float, arguments: [SIMD4<Float>], into layer: LoomPlacedSpriteLayer) -> Bool {
        guard width == layer.width, height == layer.height, layer.access.try() else { return false }
        defer { layer.access.unlock() }
        return draw(fragment, placer, count, arguments) { args, length, sample, context in
            loom_shader_sprites(fragment.worker.id, placer.worker.id, count, width, height, size.x, size.y, time,
                                args, length, layer.object.id, nil, 0, sample, context)
        }
    }

    private static func draw(_ fragment: LoomShaderMachine, _ placer: LoomShaderMachine, _ count: Int, _ arguments: [SIMD4<Float>],
                             _ body: ([SIMD4<Float>], Int, LoomShaderSample?, UInt64) -> UInt32) -> Bool {
        guard count > 0, count <= LoomShaderCode.maxAppInstances, fragment.cost.isFinite, placer.cost.isFinite else { return false }
        return fragment.withSampler { sample, context in
            body(arguments.isEmpty ? [.zero] : arguments, min(arguments.count, 8) * 4, sample, context) == LOOM_BRIDGE_DONE
        }
    }
}
