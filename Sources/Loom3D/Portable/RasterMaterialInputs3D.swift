import LoomCore
import LoomUI

final class RasterMaterialInputs3D: MaterialInputs3D {
    private final class Texture {
        let spec: LoomShaderTextureSpec
        private let storage: LoomTextureReservation?
        private let values: [Float]
        private let width, height: Int
        private var image: SceneSprite3D?
        private var sampler: RasterSampler3D?
        private var space: LoomTextureReservation?
        private var lacksSpace = false
        private(set) var changes = 0

        var picture: SceneMaterialTexture3D? {
            guard values.isEmpty else { return SceneMaterialTexture3D(spec: spec, numbers: values, levels: [(width, height, [])]) }
            return image.map { SceneMaterialTexture3D(spec: spec, numbers: [], levels: $0.levels.prefix(spec.mipmapped ? $0.levels.count : 1).map { ($0.width, $0.height, $0.texels) }) }
        }

        init?(_ spec: LoomShaderTextureSpec) {
            self.spec = spec
            switch spec.source {
            case let .noise(seed, w, h):
                guard let space = LoomTextureReservation(width: w, height: h) else { return nil }
                (storage, width, height) = (space, w, h)
                values = LoomShaderTextureSpec.noiseFloats(seed: seed, count: w * h)
            case let .values(list, w, h):
                guard let space = LoomTextureReservation(width: w, height: h) else { return nil }
                (storage, width, height, values) = (space, w, h, list)
            case .asset, .element: (storage, width, height, values) = (nil, 0, 0, [])
            case .glyphs: return nil
            }
        }

        func use(_ next: SceneSprite3D?, arrived: () -> Void = {}) {
            guard image !== next else { return }
            changes += 1
            (image, sampler, space) = (nil, nil, nil)
            if case .element = spec.source, let picture = next?.levels.first {
                space = LoomTextureReservation(width: picture.width, height: picture.height, mipmapped: spec.filter == .trilinear)
                guard space != nil else { return lacksSpace = true }
                if lacksSpace { arrived() }
                lacksSpace = false
            }
            image = next
            sampler = next.map { RasterSampler3D($0, spec, decodes: false) }
        }

        func sample(_ uv: SIMD2<Float>, _ lod: Float?) -> F4 {
            guard !values.isEmpty else { return sampler?.sample(uv, lod: lod ?? 0) ?? .zero }
            let x = RasterSampler3D.place(uv.x, width, spec.wrap), y = RasterSampler3D.place(uv.y, height, spec.wrap)
            if spec.filter == .nearest { return F4(value(x.share < 0.5 ? x.first : x.second, y.share < 0.5 ? y.first : y.second), 0, 0, 1) }
            let upper = value(x.first, y.first) * (1 - x.share) + value(x.second, y.first) * x.share
            let lower = value(x.first, y.second) * (1 - x.share) + value(x.second, y.second) * x.share
            return F4(upper * (1 - y.share) + lower * y.share, 0, 0, 1)
        }

        private func value(_ x: Int, _ y: Int) -> Float { x >= 0 && y >= 0 ? values[y * width + x] : 0 }
    }

    private var slots: [Texture?]
    private var waiting: [Int: LoomShaderTextureSpec] = [:]
    private let changed: () -> Void
    let hasImages: Bool
    private var arrivals = 0
    var stamp: Int { slots.reduce(arrivals) { $0 + ($1?.changes ?? 0) } }
    var pictures: [SceneMaterialTexture3D?] { slots.map { $0?.picture } }

    init?(_ value: Value, changed: @escaping () -> Void) {
        guard let specs = LoomShaderTextureSpec.list(value), !specs.isEmpty else { return nil }
        self.changed = changed
        slots = specs.map(Texture.init)
        var images = false
        for (index, spec) in specs.enumerated() {
            switch spec.source {
            case .asset, .element: images = true
            case .values, .noise:
                if slots[index] == nil { waiting[index] = spec }
            case .glyphs: break
            }
        }
        hasImages = images
    }

    func refresh() {
        if hasImages { for slot in slots { slot?.use(nil) } }
        for (index, spec) in waiting {
            if let texture = Texture(spec) {
                slots[index] = texture
                waiting[index] = nil
                arrivals += 1
                changed()
            }
        }
    }

    func loadImages(_ load: (String) -> SceneSprite3D?, element: (String) -> SceneSprite3D? = { _ in nil }) {
        for case let slot? in slots {
            switch slot.spec.source {
            case let .asset(name): slot.use(load(name))
            case let .element(id): slot.use(element(id), arrived: changed)
            case .noise, .values, .glyphs: break
            }
        }
    }

    func sample(_ image: LoomShaderImage, _ uv: SIMD2<Float>, _ lod: Float?) -> F4 {
        guard uv.x.isFinite, uv.y.isFinite, slots.indices.contains(image.rawValue) else { return .zero }
        return slots[image.rawValue]?.sample(uv, lod) ?? .zero
    }
}
