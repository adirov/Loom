#if !os(Android)
import CLoomHost
import Loom3D
import LoomCore

final class SceneMaterialProgram: SceneMaterialRunner3D {
    private let id: UInt32

    init?(_ program: LoomShaderProgram) {
        guard program.kind == .material, let words = try? ShaderCode(program).words else { return nil }
        id = loom_surface_load(words, words.count)
        guard id > 0 else { return nil }
    }

    deinit { loom_surface_close(id) }

    func bind(_ textures: [SceneMaterialTexture3D?]) -> Bool {
        loom_surface_clear(id)
        return textures.enumerated().allSatisfy { slot, texture in
            guard let texture else { return true }
            return texture.levels.allSatisfy {
                loom_surface_show(id, UInt32(slot), texture.spec.wrap.rawIndex, texture.spec.linear, UInt32($0.width), UInt32($0.height), $0.texels, $0.texels.count * 4, texture.numbers, texture.numbers.count)
            }
        }
    }

    func colors(_ batch: SceneMaterialBatch3D) -> [SIMD3<Float>] {
        var out = [Float](repeating: 0, count: batch.lanes * 3)
        guard loom_surface_paint(id, batch.settings, batch.settings.count, batch.values, batch.values.count, &out, out.count) else { return Array(repeating: .zero, count: batch.lanes) }
        return (0..<batch.lanes).map { SIMD3(out[$0 * 3], out[$0 * 3 + 1], out[$0 * 3 + 2]) }
    }
}
#endif
