import LoomCore

struct ThemeBits: OptionSet {
    let rawValue: UInt16
    static let base = ThemeBits(rawValue: 1 << 0)
    static let border = ThemeBits(rawValue: 1 << 1)
    static let configure = ThemeBits(rawValue: 1 << 2)
    static let effects = ThemeBits(rawValue: 1 << 3)
    static let vector = ThemeBits(rawValue: 1 << 4)
    static let surface = ThemeBits(rawValue: 1 << 5)
    static let shader = ThemeBits(rawValue: 1 << 6)
    static let group = ThemeBits(rawValue: 1 << 7)
    static let flat = ThemeBits(rawValue: 1 << 8)
    static let hosted = ThemeBits(rawValue: 1 << 9)
    static let all = ThemeBits(rawValue: 0x3ff)
}

public struct LoomRecolorResult {
    public var layers = 0
    public var properties = 0
    public var reshaped = 0
}

extension ColorRef {
    var isLiteral: Bool {
        switch self {
        case .rgba: return true
        case let .alpha(base, _), let .fixed(base, _): return base.isLiteral
        case let .mix(a, b, _), let .mixColors(a, b, _), let .mixHSB(a, b, _): return a.isLiteral && b.isLiteral
        case .token, .themed, .shade: return false
        }
    }
}

protocol LoomThemeBoundLayer: AnyObject {
    var owner: Element? { get }
    var themeSlot: Int32 { get set }
    var themeBits: ThemeBits { get set }
}

final class LoomThemeBindings<Layer: LoomThemeBoundLayer> {
    private(set) var slots: [Layer?] = []
    private var freed = 0

    var isEmpty: Bool { slots.isEmpty }

    @inline(__always) func bind(_ layer: Layer, _ bits: ThemeBits, keeping: ThemeBits) {
        let merged = bits.union(layer.themeBits.intersection(keeping))
        layer.themeBits = merged
        if layer.themeSlot < 0, !merged.isEmpty {
            layer.themeSlot = Int32(slots.count)
            slots.append(layer)
        }
    }

    func unbind(_ layer: Layer) {
        let slot = Int(layer.themeSlot)
        layer.themeSlot = -1
        layer.themeBits = []
        slots[slot] = nil
        freed += 1
    }

    func compact() {
        guard freed > 0, freed * 2 > slots.count else { return }
        var live: [Layer?] = []
        live.reserveCapacity(slots.count - freed)
        for case let layer? in slots {
            layer.themeSlot = Int32(live.count)
            live.append(layer)
        }
        slots = live
        freed = 0
    }

    func recolor(_ repaint: (Layer, Element, ThemeBits) -> Bool) -> LoomRecolorResult {
        var result = LoomRecolorResult()
        for slot in slots.indices {
            guard let layer = slots[slot], !layer.themeBits.isEmpty, let element = layer.owner else { continue }
            let bits = layer.themeBits
            result.layers += 1
            result.properties += bits.rawValue.nonzeroBitCount
            if !repaint(layer, element, bits) { result.reshaped += 1 }
        }
        return result
    }
}
