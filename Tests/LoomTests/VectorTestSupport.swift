@testable import LoomCore

extension Writer {
    mutating func float(_ value: Float) {
        for shift in [0, 8, 16, 24] { bytes.append(UInt8(truncatingIfNeeded: value.bitPattern >> UInt32(shift))) }
    }

    mutating func u32(_ value: UInt32) {
        for shift in [24, 16, 8, 0] { bytes.append(UInt8(truncatingIfNeeded: value >> UInt32(shift))) }
    }
}

extension VectorEffect {
    static func pack(_ effects: [VectorEffect], _ nodes: [VectorNode]) -> [Float] {
        guard !effects.isEmpty else { return [] }
        var out: [Float] = [Float(effects.count)]
        func signed(_ v: Float) -> [Float] { [max(v, 0), max(-v, 0)] }
        for effect in effects {
            out += [effect.blur, Float(effect.kind), Float(effect.shadows.count)]
            for shadow in effect.shadows {
                out += signed(shadow.dx) + signed(shadow.dy)
                out += [shadow.blur, Float(shadow.color >> 16), Float(shadow.color & 0xffff), Float(shadow.kind)]
            }
        }
        let used = nodes.indices.filter { nodes[$0].effect >= 0 }
        out.append(Float(used.count))
        for index in used { out += [Float(index), Float(nodes[index].effect)] }
        return out + [Float(out.count), 8_675_309, 4_242_421]
    }
}
