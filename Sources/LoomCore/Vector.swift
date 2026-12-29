import CLoomBridge
import LoomBridge
import LoomGeometry

public struct VectorLimits: Hashable {
    public var maxNodes: Int
    public var maxPoints: Int
    public var maxStops: Int
    public var maxDepth: Int
    public var maxGradients: Int
    public var maxClips: Int
    public var maxDash: Int
    public var maxSourceBytes: Int
    public var maxUseDepth: Int

    public static let app = VectorLimits(maxNodes: 50_000, maxPoints: 1_000_000, maxStops: 256, maxDepth: 48, maxGradients: 4_096, maxClips: 4_096, maxDash: 32, maxSourceBytes: 8 << 20, maxUseDepth: 8)
    public static let untrusted = VectorLimits(maxNodes: 2_000, maxPoints: 40_000, maxStops: 32, maxDepth: 24, maxGradients: 256, maxClips: 128, maxDash: 16, maxSourceBytes: 256 << 10, maxUseDepth: 4)
    public static let skinIcon = VectorLimits(maxNodes: 256, maxPoints: 8_192, maxStops: 16, maxDepth: 12, maxGradients: 16, maxClips: 16, maxDash: 8, maxSourceBytes: 32 << 10, maxUseDepth: 2)

    public static func of(_ trust: LoomTrust) -> VectorLimits { trust == .untrusted ? .untrusted : .app }
}

public enum VectorVerb: UInt8 {
    case move, line, quad, cubic, close

    public var pointCount: Int {
        switch self {
        case .move, .line: return 1
        case .quad: return 2
        case .cubic: return 3
        case .close: return 0
        }
    }
}

public enum VectorPaint: Hashable {
    case none
    case color(UInt32)
    case current
    case gradient(Int32)

    public var isNone: Bool { if case .none = self { return true } else { return false } }
}

public struct VectorNode: Hashable {
    public var group = false
    public var end: Int32 = 0
    public var transform: Int32 = -1
    public var opacity: Float = 1
    public var clip: Int32 = -1
    public var verbStart: Int32 = 0
    public var verbCount: Int32 = 0
    public var pointStart: Int32 = 0
    public var fill: VectorPaint = .color(0x0000_00ff)
    public var fillOpacity: Float = 1
    public var evenOdd = false
    public var stroke: VectorPaint = .none
    public var strokeOpacity: Float = 1
    public var strokeWidth: Float = 1
    public var cap: UInt8 = 0
    public var join: UInt8 = 0
    public var miter: Float = 4
    public var dashStart: Int32 = 0
    public var dashCount: Int32 = 0
    public var dashOffset: Float = 0
    public var effect: Int32 = -1

    public var isStroked: Bool { !stroke.isNone && strokeWidth > 0 }

    public init() {}
}

public struct VectorGradient: Hashable {
    public var radial = false
    public var userSpace = false
    public var spread: UInt8 = 0
    public var transform: Int32 = -1
    public var coords: [Float] = []
    public var offsets: [Float] = []
    public var colors: [UInt32] = []

    public init() {}
}

public struct VectorClip: Hashable {
    public var userSpace = true
    public var transform: Int32 = -1
    public var start: Int32 = 0
    public var end: Int32 = 0

    public init() {}
}

public struct VectorContent: Hashable {
    public var width: Float = 0
    public var height: Float = 0
    public var viewBox: [Float] = [0, 0, 0, 0]
    public var align: UInt8 = 5
    public var slice = false
    public var nodes: [VectorNode] = []
    public var clipNodes: [VectorNode] = []
    public var verbs: [UInt8] = []
    public var points: [Float] = []
    public var transforms: [Float] = []
    public var dashes: [Float] = []
    public var gradients: [VectorGradient] = []
    public var clips: [VectorClip] = []
    public var effects: [VectorEffect] = []

    public init() {}

    public var pointCount: Int { points.count / 2 }

    public func transform(_ index: Int32) -> CGAffineTransform {
        let i = Int(index) * 6
        guard index >= 0, i + 6 <= transforms.count else { return .identity }
        let t = transforms
        return CGAffineTransform(a: CGFloat(t[i]), b: CGFloat(t[i + 1]), c: CGFloat(t[i + 2]), d: CGFloat(t[i + 3]), tx: CGFloat(t[i + 4]), ty: CGFloat(t[i + 5]))
    }

    public func validate(_ limits: VectorLimits) -> String? {
        let answer = VectorParts(self).problem(LoomVectorLimits(limits))
        return answer.state == LOOM_BRIDGE_DONE && answer.reason == 0 ? nil : answer.text
    }
}

public final class LoomVector: Hashable {
    public let content: VectorContent
    public let digest: UInt64
    public var renderCache: AnyObject?

    public init(_ content: VectorContent) {
        self.content = content
        var nothing: [UInt8] = []
        self.digest = VectorParts(content).encode(&nothing, from: 0).digest
    }

    init(_ content: VectorContent, digest: UInt64) {
        self.content = content
        self.digest = digest
    }

    public var size: CGSize { CGSize(width: CGFloat(content.width), height: CGFloat(content.height)) }

    public static func == (a: LoomVector, b: LoomVector) -> Bool { a === b || (a.digest == b.digest && a.content == b.content) }
    public func hash(into h: inout Hasher) { h.combine(digest) }

    public func encoded() -> [UInt8] { LoomVector.encodedBytes(content) }

    package static func encodedBytes(_ content: VectorContent) -> [UInt8] {
        var w = Writer()
        encode(content, &w)
        return w.bytes
    }

    public static func decode(_ bytes: [UInt8], limits: VectorLimits = .app) throws -> LoomVector {
        let (vector, end) = try decode(bytes, from: 0, limits: limits)
        guard end == bytes.count else { throw DecodeError(message: "trailing bytes", offset: end) }
        return vector
    }

    package static func decode(_ bytes: [UInt8], from start: Int, limits: VectorLimits = .app, checked: Bool = true) throws -> (vector: LoomVector, end: Int) {
        var dl = DecodeLimits()
        (dl.vectors, dl.checksVectors) = (limits, checked)
        var r = Reader(bytes, limits: dl)
        r.pos = start
        return (try decode(&r), r.pos)
    }

    static func encode(_ c: VectorContent, _ w: inout Writer) {
        let parts = VectorParts(c), start = w.bytes.count
        var length = 40 + c.verbs.count + (c.points.count + c.transforms.count + c.dashes.count + parts.words.count) * 4 + parts.nodes.reduce(0) { $0 + ($1.stroke_kind == 0 ? 28 : 50) }
        w.bytes += repeatElement(0, count: length)
        length = parts.encode(&w.bytes, from: start).length
        if start + length > w.bytes.count {
            w.bytes += repeatElement(0, count: start + length - w.bytes.count)
            length = parts.encode(&w.bytes, from: start).length
        }
        w.bytes.removeLast(w.bytes.count - start - length)
    }

    static func decode(_ r: inout Reader) throws -> LoomVector {
        let bytes = r.bytes, start = r.pos, checked = r.limits.checksVectors
        let limits = LoomVectorLimits(r.limits.vectors), remaining = bytes.count - start
        var first = LoomVectorNode()
        var nodes: [LoomVectorNode] = []
        var head: LoomVectorHead
        if remaining < 320 {
            head = loom_vector_open(bytes, bytes.count, start, limits, checked, &first, 1)
        } else {
            nodes = Array(repeatElement(first, count: min(remaining / 160, 16)))
            head = loom_vector_open(bytes, bytes.count, start, limits, checked, &nodes, nodes.count)
        }
        let count = head.clip_nodes + head.nodes
        if count > max(nodes.count, 1) {
            nodes = Array(repeatElement(first, count: count))
            head = loom_vector_open(bytes, bytes.count, start, limits, false, &nodes, count)
        }
        r.pos = head.end
        guard head.state == LOOM_BRIDGE_DONE else {
            throw r.fail(loom_vector_refusal(bytes, bytes.count, start, limits, checked).text)
        }
        var c = VectorContent()
        (c.width, c.height, c.align, c.slice) = (head.width, head.height, head.align, head.is_slice)
        c.clipNodes = (0..<head.clip_nodes).map { VectorNode(nodes.isEmpty ? first : nodes[$0]) }
        c.nodes = (head.clip_nodes..<count).map { VectorNode(nodes.isEmpty ? first : nodes[$0]) }
        nodes = []
        if head.words > 0 {
            var words = VectorWords(list: Array(repeatElement(0, count: head.words)))
            _ = loom_vector_words(bytes, bytes.count, start, head, limits, &words.list, head.words)
            c.gradients = words.many(head.gradients) { $0.gradient() }
            c.clips = words.many(head.clips) { $0.clip() }
            c.effects = words.many(head.effects) { $0.effect() }
        }
        c.viewBox = [head.view_box.0, head.view_box.1, head.view_box.2, head.view_box.3]
        c.verbs = Array(bytes[head.verbs.start..<head.verbs.start + head.verbs.count])
        func floats(_ part: LoomVectorPart) -> [Float] {
            guard part.count > 0 else { return [] }
            var out = [Float](repeating: 0, count: part.count)
            _ = loom_vector_floats(bytes, bytes.count, part.start, &out, out.count)
            return out
        }
        (c.points, c.transforms, c.dashes) = (floats(head.points), floats(head.transforms), floats(head.dashes))
        return LoomVector(c, digest: head.digest)
    }
}

private extension LoomBridgeAnswer {
    var text: String { String(decoding: (try? Self(id: id, length: length, state: state).bytes()) ?? [], as: UTF8.self) }
}

private extension LoomVectorLimits {
    init(_ l: VectorLimits) {
        self.init(max_nodes: l.maxNodes, max_points: l.maxPoints, max_stops: l.maxStops, max_depth: l.maxDepth, max_gradients: l.maxGradients, max_clips: l.maxClips, max_dash: l.maxDash, max_source_bytes: l.maxSourceBytes, max_use_depth: l.maxUseDepth)
    }
}

private struct VectorWords {
    var list: [UInt32]
    var at = 0

    @inline(__always) mutating func next() -> UInt32 { at += 1; return list[at - 1] }
    @inline(__always) mutating func int() -> Int32 { Int32(bitPattern: next()) }
    @inline(__always) mutating func float() -> Float { Float(bitPattern: next()) }

    @inline(__always)
    mutating func many<T>(_ count: Int, _ read: (inout VectorWords) -> T) -> [T] {
        guard count > 0 else { return [] }
        var out: [T] = []
        out.reserveCapacity(count)
        for _ in 0..<count { out.append(read(&self)) }
        return out
    }

    mutating func gradient() -> VectorGradient {
        var g = VectorGradient()
        let flags = next()
        (g.radial, g.userSpace, g.spread, g.transform) = (flags & 1 != 0, flags & 2 != 0, UInt8(flags >> 2), int())
        let stops = Int(next())
        g.coords = many(g.radial ? 6 : 4) { $0.float() }
        g.offsets.reserveCapacity(stops)
        g.colors.reserveCapacity(stops)
        for _ in 0..<stops {
            g.offsets.append(float())
            g.colors.append(next())
        }
        return g
    }

    mutating func clip() -> VectorClip {
        var c = VectorClip()
        (c.userSpace, c.transform, c.start, c.end) = (next() != 0, int(), int(), int())
        return c
    }

    mutating func effect() -> VectorEffect {
        var e = VectorEffect()
        e.blur = float()
        let flags = next()
        (e.isLinear, e.drawsSource) = (flags & 1 != 0, flags & 2 != 0)
        e.shadows = many(Int(next())) {
            var s = VectorShadow()
            (s.dx, s.dy, s.blur, s.color) = ($0.float(), $0.float(), $0.float(), $0.next())
            let kind = $0.next()
            (s.isInner, s.isSolid, s.isCutOut) = (kind & 1 != 0, kind & 2 != 0, kind & 4 != 0)
            return s
        }
        return e
    }
}

private extension VectorPaint {
    @inline(__always)
    init(_ kind: UInt8, _ value: UInt32) {
        switch kind {
        case 0: self = .none
        case 1: self = .color(value)
        case 2: self = .current
        default: self = .gradient(Int32(bitPattern: value))
        }
    }

    @inline(__always)
    var parts: (kind: UInt8, value: UInt32) {
        switch self {
        case .none: (0, 0)
        case let .color(color): (1, color)
        case .current: (2, 0)
        case let .gradient(index): (3, UInt32(bitPattern: index))
        }
    }
}

private extension VectorNode {
    @inline(__always)
    init(_ n: LoomVectorNode) {
        self.init()
        (group, evenOdd, cap, join) = (n.is_group, n.is_even_odd, n.cap, n.join)
        (end, transform, opacity, clip, effect) = (n.end, n.transform, n.opacity, n.clip, n.effect)
        (verbStart, verbCount, pointStart) = (n.verb_start, n.verb_count, n.point_start)
        (fill, fillOpacity) = (VectorPaint(n.fill_kind, n.fill), n.fill_opacity)
        (stroke, strokeOpacity, strokeWidth, miter) = (VectorPaint(n.stroke_kind, n.stroke), n.stroke_opacity, n.stroke_width, n.miter)
        (dashStart, dashCount, dashOffset) = (n.dash_start, n.dash_count, n.dash_offset)
    }

    @inline(__always)
    var flat: LoomVectorNode {
        let fill = fill.parts, stroke = stroke.parts
        return LoomVectorNode(is_group: group, is_even_odd: evenOdd, cap: cap, join: join, fill_kind: fill.kind, stroke_kind: stroke.kind, end: end, transform: transform, clip: clip, verb_start: verbStart, verb_count: verbCount, point_start: pointStart, dash_start: dashStart, dash_count: dashCount, effect: effect, fill: fill.value, stroke: stroke.value, opacity: opacity, fill_opacity: fillOpacity, stroke_opacity: strokeOpacity, stroke_width: strokeWidth, miter: miter, dash_offset: dashOffset)
    }
}

private struct VectorParts {
    let content: VectorContent
    let nodes: [LoomVectorNode]
    var words: [UInt32] = []
    var head = LoomVectorHead()

    init(_ c: VectorContent) {
        content = c
        nodes = (c.clipNodes.isEmpty ? c.nodes : c.clipNodes + c.nodes).map(\.flat)
        for g in c.gradients {
            let stops = g.offsets.count == g.colors.count ? g.offsets.count : 0
            let coords = g.coords.count == (g.radial ? 6 : 4) ? g.coords : Array(repeating: .nan, count: g.radial ? 6 : 4)
            words += [(g.radial ? 1 : 0) | (g.userSpace ? 2 : 0) | UInt32(g.spread) << 2, UInt32(bitPattern: g.transform), UInt32(stops)]
            for f in coords { words.append(f.bitPattern) }
            for i in 0..<stops { words += [g.offsets[i].bitPattern, g.colors[i]] }
        }
        for k in c.clips { words += [k.userSpace ? 1 : 0, UInt32(bitPattern: k.transform), UInt32(bitPattern: k.start), UInt32(bitPattern: k.end)] }
        for e in c.effects {
            words += [e.blur.bitPattern, UInt32(e.kind), UInt32(e.shadows.count)]
            for s in e.shadows { words += [s.dx.bitPattern, s.dy.bitPattern, s.blur.bitPattern, s.color, UInt32(s.kind)] }
        }
        let box = c.viewBox.count == 4 ? c.viewBox : Array(repeating: .nan, count: 4)
        (head.width, head.height, head.align, head.is_slice) = (c.width, c.height, c.align, c.slice)
        head.view_box = (box[0], box[1], box[2], box[3])
        (head.verbs.count, head.points.count, head.transforms.count, head.dashes.count) = (c.verbs.count, c.points.count, c.transforms.count, c.dashes.count)
        (head.clip_nodes, head.nodes, head.words) = (c.clipNodes.count, c.nodes.count, words.count)
        (head.gradients, head.clips, head.effects) = (c.gradients.count, c.clips.count, c.effects.count)
    }

    func encode(_ output: inout [UInt8], from start: Int) -> LoomVectorEncoded {
        loom_vector_encode(head, content.verbs, content.points, content.transforms, content.dashes, nodes, words, &output, output.count, start)
    }

    func problem(_ limits: LoomVectorLimits) -> LoomBridgeAnswer {
        loom_vector_problem(head, content.verbs, content.points, content.transforms, content.dashes, nodes, words, limits)
    }
}
