import Foundation
import LoomCore

protocol LoomGradientSpaceLayer: AnyObject {
    associatedtype Color
    associatedtype Root
    func gradientExtent(in root: Root) -> (top: CGFloat, height: CGFloat)?
    func showGradientColors(_ colors: [Color]?)
}

protocol LoomGradientSpaceStore: AnyObject {
    func set(_ name: String, offset: CGFloat, color: @escaping (CGFloat) -> LoomColor)
    func move(_ name: String, offset: CGFloat) -> Bool
    func remove(_ name: String) -> Bool
}

extension LoomGradientSpaces: LoomGradientSpaceStore where Layer.Color == LoomColor {}

final class LoomGradientSpaces<Layer: LoomGradientSpaceLayer> {
    private struct Space {
        var offset: CGFloat
        var color: (CGFloat) -> Layer.Color
        var generation: Int
    }

    final class Binding {
        fileprivate weak var layer: Layer?
        fileprivate(set) var space: String
        fileprivate(set) var samples: Int
        fileprivate(set) var sampleAt: CGFloat?
        fileprivate var sampled: (top: CGFloat, height: CGFloat, generation: Int)?

        fileprivate init(layer: Layer, space: String, samples: Int, sampleAt: CGFloat?) {
            self.layer = layer
            self.space = space
            self.samples = samples
            self.sampleAt = sampleAt
        }
    }

    private var spaces: [String: Space] = [:]
    private var bindings: [ObjectIdentifier: Binding] = [:]
    private var generation = 0

    var hasBindings: Bool { !bindings.isEmpty }

    var count: Int { spaces.count }
    var registrations: [(name: String, offset: CGFloat, generation: Int)] {
        spaces.map { ($0.key, $0.value.offset, $0.value.generation) }
    }

    func color(in name: String) -> ((CGFloat) -> Layer.Color)? { spaces[name]?.color }

    func set(_ name: String, offset: CGFloat, color: @escaping (CGFloat) -> Layer.Color) {
        generation &+= 1
        spaces[name] = Space(offset: offset, color: color, generation: generation)
    }

    func move(_ name: String, offset: CGFloat) -> Bool {
        guard var space = spaces[name], space.offset != offset else { return false }
        space.offset = offset
        spaces[name] = space
        return true
    }

    func remove(_ name: String) -> Bool {
        spaces.removeValue(forKey: name) != nil
    }

    func binding(_ layer: Layer) -> Binding? {
        guard let b = bindings[ObjectIdentifier(layer)], b.layer === layer else { return nil }
        return b
    }

    func bind(_ layer: Layer, space: String, samples: Int, sampleAt: CGFloat? = nil) {
        guard let b = binding(layer) else {
            bindings[ObjectIdentifier(layer)] = Binding(layer: layer, space: space, samples: samples, sampleAt: sampleAt)
            return
        }
        guard b.space != space || b.samples != samples || b.sampleAt != sampleAt else { return }
        b.space = space
        b.samples = samples
        b.sampleAt = sampleAt
        b.sampled = nil
    }

    func unbind(_ layer: Layer) -> Bool {
        guard binding(layer) != nil else { return false }
        bindings[ObjectIdentifier(layer)] = nil
        return true
    }

    func resample(in root: Layer.Root, only name: String? = nil) {
        for (id, b) in bindings {
            guard let layer = b.layer else {
                bindings[id] = nil
                continue
            }
            if name == nil || b.space == name { resample(layer, b, in: root) }
        }
    }

    func resample(_ layer: Layer, in root: Layer.Root) {
        guard let b = binding(layer) else { return }
        resample(layer, b, in: root)
    }

    private func resample(_ layer: Layer, _ b: Binding, in root: Layer.Root) {
        guard let extent = layer.gradientExtent(in: root) else { return }
        guard let space = spaces[b.space] else {
            b.sampled = nil
            layer.showGradientColors(nil)
            return
        }
        let top = space.offset + extent.top
        let height = extent.height
        if let s = b.sampled, s.top == top, s.height == height, s.generation == space.generation { return }
        b.sampled = (top, height, space.generation)
        layer.showGradientColors(LoomGradientSampling.colors(top: top, height: height, samples: b.samples, sampleAt: b.sampleAt, color: space.color))
    }
}

enum LoomGradientSampling {
    static let defaultSamples = 8
    static let maxSamples = 64

    static func colors<Color>(top: CGFloat, height: CGFloat, samples: Int, sampleAt: CGFloat? = nil, color: (CGFloat) -> Color) -> [Color] {
        let n = max(2, samples)
        if let sampleAt {
            let solid = color(top + sampleAt)
            return Array(repeating: solid, count: n)
        }
        return (0 ..< n).map { i in color(top + height * CGFloat(i) / CGFloat(n - 1)) }
    }

    static func sampleAt(_ g: LoomRecord) -> CGFloat? {
        guard let y = g["sampleAt"]?.asDouble, y.isFinite else { return nil }
        return CGFloat(y)
    }

    static func samples(_ g: LoomRecord) -> Int {
        guard let n = g["samples"]?.asDouble, n.isFinite else { return defaultSamples }
        return Int(max(2, min(Double(maxSamples), n)))
    }
}
