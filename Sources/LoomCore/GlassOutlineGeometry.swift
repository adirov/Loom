import CLoomBridge
import Foundation
import LoomBridge

public enum GlassOutlineGeometry {
    private static func path(_ content: VectorContent, _ node: VectorNode, into data: inout GlassProgramWords) -> Int {
        let start = data.words.count
        data.integer(Int(node.verbCount))
        content.steps(node) { verb, points in
            data.word(UInt64(verb.rawValue))
            for scalar in points.scalars { data.number(Double(scalar)) }
        }
        return data.words.count - start - 1
    }

    private static func steps(_ values: [Double], from start: Int) -> [MetalGlassPathSDF.Step] {
        var result: [MetalGlassPathSDF.Step] = [], index = start
        func point() -> [Double] {
            defer { index += 2 }
            return [values[index], values[index + 1]]
        }
        while index < values.count {
            let tag = values[index]
            index += 1
            switch tag {
            case 0: result.append(.move(point()))
            case 1: result.append(.line(point()))
            case 2: result.append(.quad(point(), point()))
            case 3: result.append(.cubic(point(), point(), point()))
            default: result.append(.close)
            }
        }
        return result
    }

    public static func fit(_ content: VectorContent, _ node: VectorNode, into rect: CGRect,
                           frame: (content: VectorContent, node: VectorNode)? = nil) -> (steps: [MetalGlassPathSDF.Step], box: CGRect)? {
        var data = GlassProgramWords()
        data.rect(rect)
        let size = path(content, node, into: &data)
        data.flag(frame != nil)
        let output = frame.map { path($0.content, $0.node, into: &data) } ?? size
        var values = [Double](repeating: 0, count: 4 + output)
        guard loom_glass_fit(data.words, data.words.count, &values, values.count) == LOOM_BRIDGE_DONE else { return nil }
        return (steps(values, from: 4), CGRect(glassBox: values))
    }

    public static func bounds(_ content: VectorContent, _ node: VectorNode) -> CGRect? {
        var data = GlassProgramWords()
        _ = path(content, node, into: &data)
        var box = [Double](repeating: 0, count: 4)
        guard loom_glass_bounds(data.words, data.words.count, &box, box.count) == LOOM_BRIDGE_DONE else { return nil }
        return CGRect(glassBox: box)
    }

    public static func outline(steps: [MetalGlassPathSDF.Step], box: CGRect, rect: CGRect, origin: CGPoint, scale: Double) -> GlassProgramOutline {
        var data = GlassProgramWords()
        data.rect(box)
        data.rect(rect)
        data.point(origin)
        data.number(scale)
        let start = data.words.count
        data.path(steps)
        var values = [Double](repeating: 0, count: 8 + data.words.count - start - 1)
        let answer = loom_glass_outline(data.words, data.words.count, &values, values.count)
        guard let shape = try? LoomBridgeObject(answer) else { return GlassProgramOutline(steps: [], box: [], rect: []) }
        return GlassProgramOutline(steps: self.steps(values, from: 8), box: Array(values[..<4]), rect: Array(values[4..<8])) { width, height in
            guard width > 0, height > 0, width <= 4096, height <= 4096 else { return nil }
            return try? shape.use { try loom_glass_outline_mask($0, width, height).bytes() }
        }
    }

    public static func coverage(_ rings: [[(x: Double, y: Double)]], rect: CGRect, scale: Double, width: Int, height: Int) -> [UInt8]? {
        guard width > 0, height > 0, width <= 4096, height <= 4096 else { return nil }
        var data = GlassProgramWords()
        data.rect(rect)
        data.number(scale)
        for ring in rings {
            data.integer(ring.count)
            for p in ring { data.number(p.x); data.number(p.y) }
        }
        return try? loom_glass_ring_mask(data.words, data.words.count, width, height).bytes()
    }
}
