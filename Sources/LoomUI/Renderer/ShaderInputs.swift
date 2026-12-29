import CLoomHost
import Foundation
import LoomCore

struct BoundInput: Equatable {
    let texture: UInt32
    let wrap: UInt32
    let linear: Bool

    func sample(_ uv: SIMD2<Float>, level: Float) -> SIMD4<Float> {
        let texel = loom_texture_sample(texture, wrap, linear, uv.x, uv.y, level)
        return SIMD4(texel.r, texel.g, texel.b, texel.a)
    }

    static func give(_ inputs: [BoundInput]) {
        for (slot, input) in inputs.enumerated() { loom_program_input(UInt32(slot), input.texture, input.wrap, input.linear) }
    }
}

final class ShaderTextures {
    private enum Key: Hashable {
        case made(Int)
        case image(UInt32, UInt32, isReduced: Bool)
    }

    private struct Parsed {
        let value: Value
        let inputs: [(input: LoomShaderTextureSpec, number: Int)]
        var last: [Key?]
        var turn: Int
    }

    let elements = ElementPictures()
    private var parsed: [ObjectIdentifier: Parsed] = [:]
    private var numbers: [LoomShaderTextureSpec.Source: Int] = [:]
    private var count = 0
    private var held: [Key: (texture: UInt32, turn: Int)] = [:]
    private var refused: [Key: (turn: Int, closed: Int)] = [:]
    private static var closed = 0
    private(set) var opened = 0
    private(set) var movesPictures = false
    private(set) var isLoading = false
    var openCount: Int { held.count }

    func bind(_ value: Value, for e: Element, size: CGSize, magnitude: Double = 1, scale: Double = 1, in painter: Painter) -> [BoundInput] {
        (movesPictures, isLoading) = (false, false)
        guard value != .null, painter.trusted else { return [] }
        let id = ObjectIdentifier(e)
        var known: Parsed
        if let found = parsed[id], found.value == value {
            known = found
        } else {
            let inputs = (LoomShaderTextureSpec.list(value) ?? []).map { ($0, number(of: $0.source)) }
            known = Parsed(value: value, inputs: inputs, last: Array(repeating: nil, count: inputs.count), turn: painter.turn)
        }
        known.turn = painter.turn
        let bound = known.inputs.enumerated().map { slot, made in
            BoundInput(texture: texture(made.input, made.number, for: e, size, magnitude, scale, painter, last: &known.last[slot]), wrap: made.input.wrap.rawIndex, linear: made.input.linear)
        }
        parsed[id] = known
        return bound
    }

    private func number(of source: LoomShaderTextureSpec.Source) -> Int {
        switch source {
        case .noise, .values: break
        case .asset, .element, .glyphs: return 0
        }
        if let known = numbers[source] { return known }
        count += 1
        numbers[source] = count
        return count
    }

    private func texture(_ input: LoomShaderTextureSpec, _ number: Int, for e: Element, _ size: CGSize, _ magnitude: Double, _ scale: Double, _ painter: Painter, last: inout Key?) -> UInt32 {
        switch input.source {
        case .glyphs: return 0
        case let .values(numbers, width, height): return keep(.made(number), painter.turn) { load(numbers, width, height) }
        case let .noise(seed, width, height): return keep(.made(number), painter.turn) { load(LoomShaderTextureSpec.noiseFloats(seed: seed, count: width * height), width, height) }
        case let .element(id):
            let made = elements.texture(id, isReduced: input.mipmapped, for: e, scale: scale, in: painter)
            if made.isRefused, close(before: painter.turn - 1) {
                elements.retry()
                painter.again(1.0 / 60)
            }
            if made.moves { movesPictures = true }
            return made.texture
        case let .asset(name):
            let wanted = Self.request(size, magnitude), host = painter.images.host?(name, wanted)
            if let next = host?.next { painter.pace(next) }
            guard let image = host?.id ?? painter.images.picture(name) else {
                isLoading = true
                return 0
            }
            _ = loom_image_keep(image, 0)
            if host?.next != nil { movesPictures = true }
            let key = Key.image(image, loom_image_stamp(image), isReduced: input.mipmapped)
            var isRead = true
            let texture = keep(key, painter.turn) {
                let width = Int(loom_image_width(image)), height = Int(loom_image_height(image))
                isRead = width > 0 && height > 0
                guard isRead else { return nil }
                guard LoomShaderTextureSpec.valid(width, height) else { return 0 }
                var bgra = [UInt8](repeating: 0, count: width * height * 4)
                isRead = loom_image_copy(image, &bgra, bgra.count)
                return isRead ? loom_texture_load(UInt32(width), UInt32(height), bgra, bgra.count, [], 0, input.mipmapped) : nil
            }
            if !isRead {
                isLoading = true
                if let last, let old = held[last]?.texture {
                    held[last]?.turn = painter.turn
                    return old
                }
            }
            last = texture > 0 ? key : nil
            return texture
        }
    }

    static func request(_ size: CGSize, _ magnitude: Double) -> CGSize {
        let width = max(1, (Double(size.width) * magnitude).rounded(.up)), height = max(1, (Double(size.height) * magnitude).rounded(.up))
        let fit = min(1, Double(LoomShaderTextureSpec.pixelLimit - 4096) / (width * height)).squareRoot(), side = min(1, Double(LoomShaderTextureSpec.sideLimit) / max(width, height))
        return CGSize(width: Double(size.width) * min(fit, side), height: Double(size.height) * min(fit, side))
    }

    private func load(_ numbers: [Float], _ width: Int, _ height: Int) -> UInt32 {
        loom_texture_load(UInt32(width), UInt32(height), [], 0, numbers, numbers.count, false)
    }

    private func keep(_ key: Key, _ turn: Int, _ make: () -> UInt32?) -> UInt32 {
        if let known = held[key]?.texture {
            held[key]?.turn = turn
            return known
        }
        if refused[key]?.closed == Self.closed {
            refused[key]?.turn = turn
            return 0
        }
        refused[key] = nil
        guard var texture = make() else { return 0 }
        opened += 1
        if texture == 0, close(before: turn - 1) { texture = make() ?? 0 }
        if texture > 0 { held[key] = (texture, turn) } else { refused[key] = (turn, Self.closed) }
        return texture
    }

    private func close(before turn: Int) -> Bool {
        let old = held.filter { $0.value.turn < turn }
        for (key, entry) in old {
            loom_texture_close(entry.texture)
            held[key] = nil
        }
        let closesElement = elements.close(before: turn)
        Self.closed += old.count + (closesElement ? 1 : 0)
        return !old.isEmpty || closesElement
    }

    func finish(turn: Int) -> Bool {
        guard !parsed.isEmpty || !held.isEmpty || elements.openCount > 0 else { return false }
        let oldest = turn - PortableFills.keptTurns
        if parsed.values.contains(where: { $0.turn < oldest }) { parsed = parsed.filter { $0.value.turn >= oldest } }
        let used = Set(parsed.values.flatMap { $0.inputs.map(\.number) })
        if numbers.count > used.count { numbers = numbers.filter { used.contains($0.value) } }
        refused = refused.filter { $0.value.turn >= turn }
        return close(before: refused.isEmpty ? oldest : turn) && !refused.isEmpty
    }

    deinit { held.values.forEach { loom_texture_close($0.texture) } }
}
