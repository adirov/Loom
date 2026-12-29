import CLoomBridge
import LoomBridge
import LoomSIMD

private extension AsciiGlyphSet {
    var counts: UInt32 {
        UInt32(ramp.count) | UInt32(water.count) << 8 | UInt32(grass.count) << 16 | UInt32(stars.count) << 24
    }
}

struct AsciiBridge3D {
    private let handle = try? LoomBridgeObject(loom_ascii_3d_new())
    private var words: [UInt32] = []

    var bytes: Int {
        let buffers = handle.map { object in withExtendedLifetime(object) { loom_ascii_3d_bytes(object.id) } } ?? 0
        return buffers + words.capacity * MemoryLayout<UInt32>.stride
    }

    private mutating func render<T: BitwiseCopyable>(_ action: UInt32, _ frame: AsciiInput3D, glyphs: AsciiGlyphSet? = nil,
                                                     width: Int = 0, height: Int = 0, atlas: AsciiMasks3D? = nil, fine: AsciiMasks3D? = nil,
                                                     parent: [AsciiCell3D] = [], detail: [AsciiCell3D] = [], into output: inout [T]) throws {
        guard let handle, !output.isEmpty else { throw LoomBridgeError.failed }
        let c = frame.config
        var flags: UInt32 = c.edges ? 1 : 0
        if c.animate { flags |= 2 }
        if c.crisp { flags |= 4 }
        if c.background != nil { flags |= 8 }
        if c.horizon != nil { flags |= 16 }
        if c.fogColor != nil { flags |= 32 }
        if c.outlineColor != nil { flags |= 64 }
        if c.fog != nil { flags |= 128 }
        if c.aerialRange != nil { flags |= 256 }
        words.removeAll(keepingCapacity: true)
        words.reserveCapacity(154)
        words.append(action)
        for n in [frame.width, frame.height, frame.cols, frame.rows, frame.cellWidth, frame.cellHeight, frame.fineLevel,
                  width, height, fine?.slot.x ?? 0, fine?.slot.y ?? 0] {
            guard let word = UInt32(exactly: n) else { throw LoomBridgeError.refused }
            words.append(word)
        }
        let shapes: UInt32 = glyphs?.counts ?? atlas?.glyphs.counts ?? 0x01010101
        let smaller: UInt32 = fine?.glyphs.counts ?? 0
        let background: UInt32 = c.background ?? 0, horizon: UInt32 = c.horizon ?? 0
        let fog: UInt32 = c.fogColor ?? 0, outline: UInt32 = c.outlineColor ?? 0
        words.append(contentsOf: [shapes, smaller, flags, UInt32(clamping: c.levels), frame.background, frame.fogColor,
                                  background, horizon, fog, outline])
        let near: Float = c.fog?.x ?? 0, far: Float = c.fog?.y ?? 0
        let aerialNear: Float = c.aerialRange?.x ?? 0, aerialFar: Float = c.aerialRange?.y ?? 0
        let numbers: [Float] = [frame.time, c.vignette, c.stars, c.hueShift, c.shade, c.exposure, c.edgeThreshold, c.glow, c.quiet,
                                c.outline, c.focus, c.groundDim, c.aerial, near, far, aerialNear, aerialFar]
        for v in numbers { words.append(v.bitPattern) }
        let vectors = [frame.sets, frame.tints, frame.fineRects]
        for group in vectors { words.append(UInt32(min(group.count, 8))) }
        for group in vectors {
            for v in group.prefix(8) { for part in 0..<4 { words.append(v[part].bitPattern) } }
        }
        words.append(contentsOf: c.palette.prefix(Ascii3DConfig.maxPalette))
        let alpha = atlas?.alpha ?? [], small = fine?.alpha ?? []
        let state = withExtendedLifetime(handle) {
            loom_ascii_3d_render(handle.id, words, words.count, frame.depth, frame.depth.count,
                                 frame.pixels, frame.pixels.count, frame.info, frame.info.count * 4,
                                 alpha, alpha.count, small, small.count, parent, parent.count * 8, detail, detail.count * 8,
                                 &output, output.count * MemoryLayout<T>.stride)
        }
        guard state == LOOM_BRIDGE_DONE else { throw state == LOOM_BRIDGE_REFUSED ? LoomBridgeError.refused : .failed }
    }

    mutating func uniforms(_ frame: AsciiInput3D, glyphs: AsciiGlyphSet, target: SIMD2<Int>) -> [F4] {
        var block = [F4](repeating: .zero, count: 55)
        do {
            try render(LOOM_ASCII_UNIFORMS, frame, glyphs: glyphs, width: target.x, height: target.y, into: &block)
            return block
        } catch {
            return []
        }
    }

    mutating func draw(_ frame: AsciiInput3D, width: Int, height: Int, atlas: AsciiMasks3D, fine: AsciiMasks3D?,
                       cells: AsciiImage3D? = nil, pixels: inout [UInt8]) -> Bool {
        guard (1...16384).contains(width), (1...16384).contains(height) else { return false }
        let size = width * height * 4
        if pixels.count != size { pixels = Array(repeating: 0, count: size) }
        do {
            try render(cells == nil ? LOOM_ASCII_DRAW : LOOM_ASCII_COMPOSE, frame, width: width, height: height,
                       atlas: atlas, fine: fine, parent: cells?.coarse ?? [], detail: cells?.detail ?? [], into: &pixels)
            return true
        } catch {
            pixels = []
            return false
        }
    }

    mutating func cells(_ frame: AsciiInput3D, glyphs: AsciiGlyphSet, parent: [AsciiCell3D]? = nil) -> [AsciiCell3D] {
        guard frame.valid else { return [] }
        var count = frame.cols * frame.rows
        if let parent {
            guard (2...4).contains(frame.fineLevel), parent.count == count else { return [] }
            let marked = parent.count { $0.mode == 0.5 }
            guard (1...AsciiGrid3D.maxFineCells).contains(marked) else { return [] }
            count = marked * frame.fineLevel * frame.fineLevel
        }
        var out = [AsciiCell3D](repeating: .zero, count: count)
        do {
            try render(parent == nil ? LOOM_ASCII_CELLS : LOOM_ASCII_REFINE, frame, glyphs: glyphs, parent: parent ?? [], into: &out)
            return out
        } catch { return [] }
    }

    mutating func edges(_ frame: AsciiInput3D, into output: inout [UInt8]) {
        guard frame.valid else { output = []; return }
        if output.count != frame.info.count { output = Array(repeating: 0, count: frame.info.count) }
        do { try render(LOOM_ASCII_EDGES, frame, into: &output) } catch { output = [] }
    }
}

struct AsciiCells3D {
    static let samplesX = 6
    static let samplesY = 8
    private var bridge: AsciiBridge3D?
    var bytes: Int { bridge?.bytes ?? 0 }

    mutating func analyze(_ frame: AsciiInput3D, glyphs: AsciiGlyphSet) -> [AsciiCell3D] {
        if bridge == nil { bridge = AsciiBridge3D() }
        defer { if !frame.config.edges && frame.config.outline <= 0 { bridge = nil } }
        return bridge?.cells(frame, glyphs: glyphs) ?? []
    }

    mutating func refine(_ frame: AsciiInput3D, glyphs: AsciiGlyphSet, parent: [AsciiCell3D]) -> [AsciiCell3D] {
        if bridge == nil { bridge = AsciiBridge3D() }
        return bridge?.cells(frame, glyphs: glyphs, parent: parent) ?? []
    }
}

struct AsciiEdges3D {
    struct Scratch {
        fileprivate var bridge: AsciiBridge3D?
        var bytes: Int { bridge?.bytes ?? 0 }
        mutating func clear() { bridge = nil }
    }
    private let frame: AsciiInput3D
    private var scratch = Scratch()

    init(_ frame: AsciiInput3D) { self.frame = frame }

    mutating func find(into output: inout [UInt8]) {
        Self.run(frame, scratch: &scratch, into: &output)
    }

    static func run(_ frame: AsciiInput3D, scratch: inout Scratch, into output: inout [UInt8]) {
        if scratch.bridge == nil { scratch.bridge = AsciiBridge3D() }
        scratch.bridge?.edges(frame, into: &output)
    }
}

struct AsciiImage3D {
    let frame: AsciiInput3D
    let atlas: AsciiMasks3D
    let coarse: [AsciiCell3D]
    let fine: AsciiMasks3D?
    let detail: [AsciiCell3D]

    func compose(width: Int, height: Int, pixels: inout [UInt8]) {
        var bridge = AsciiBridge3D()
        _ = bridge.draw(frame, width: width, height: height, atlas: atlas, fine: fine, cells: self, pixels: &pixels)
    }
}
