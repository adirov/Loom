import LoomModelPayload
import LoomSIMD

struct RasterVertex3D {
    static let left: UInt8 = 1, right: UInt8 = 2, below: UInt8 = 4, above: UInt8 = 8, near: UInt8 = 16, far: UInt8 = 32
    static let outside: UInt8 = 63, wide: UInt8 = 64, invalid: UInt8 = 128
    static let guardBand: Float = 8
    static let subpixels: Float = 256

    var clip: F4
    var world: F3
    var normal: F3
    var color: F4
    var uv = SIMD2<Float>(0, 0)
    var screen = SIMD4<Float>(0, 0, 0, 0)
    var code: UInt8 = 0
    var glyph = -1

    @inline(__always)
    init(clip: F4, world: F3, normal: F3, color: F4, uv: SIMD2<Float> = .zero, half: SIMD2<Float>) {
        (self.clip, self.world, self.normal, self.color, self.uv) = (clip, world, normal, color, uv)
        let w = clip.w
        guard (clip * 0 + F4(world * 0, 0) + F4(normal * 0, 0)).sum() == 0 else {
            code = Self.invalid
            return
        }
        if abs(clip.x) <= w, abs(clip.y) <= w, clip.z >= 0, clip.z <= w {
            project(half)
            return
        }
        if clip.x < -w { code |= Self.left }
        if clip.x > w { code |= Self.right }
        if clip.y < -w { code |= Self.below }
        if clip.y > w { code |= Self.above }
        if clip.z < 0 { code |= Self.near }
        if clip.z > w { code |= Self.far }
        let reach = w * Self.guardBand
        if abs(clip.x) > reach || abs(clip.y) > reach { code |= Self.wide }
        if code & (Self.near | Self.wide) == 0 { project(half) }
    }

    @inline(__always)
    mutating func project(_ half: SIMD2<Float>) {
        guard clip.w > 0 else {
            code = Self.invalid
            return
        }
        let inverse = 1 / clip.w
        screen = SIMD4(Self.nearest((clip.x * inverse + 1) * half.x * Self.subpixels) / Self.subpixels,
                       Self.nearest((1 - clip.y * inverse) * half.y * Self.subpixels) / Self.subpixels, clip.z * inverse, inverse)
    }

    @inline(__always)
    static func nearest(_ value: Float) -> Float {
        guard abs(value) < 0x1p23 else { return value.rounded() }
        let whole = Float(Int32(value)), rest = value - whole
        return rest >= 0.5 ? whole + 1 : rest <= -0.5 ? whole - 1 : whole
    }

    func mixed(_ other: RasterVertex3D, _ share: Float) -> RasterVertex3D {
        var made = self
        made.clip += (other.clip - clip) * share
        made.world += (other.world - world) * share
        made.normal += (other.normal - normal) * share
        made.color += (other.color - color) * share
        made.uv += (other.uv - uv) * share
        made.code = 0
        return made
    }
}

struct RasterEdge3D {
    enum Side: UInt8 { case left, right, open, closed }

    var side = Side.open
    var start = 0.0
    var slope = 0.0

    @inline(__always)
    init(_ a: SIMD2<Double>, _ b: SIMD2<Double>) {
        let across = a.y - b.y, down = b.x - a.x, offset = b.y * a.x - b.x * a.y
        if across == 0 {
            side = down > 0 ? .closed : .open
            (start, slope) = (offset, down)
        } else {
            side = across > 0 ? .left : .right
            let line = SIMD2(-offset, -down) / across
            (start, slope) = (line.x, line.y)
        }
    }

    @inline(__always)
    static func whole(_ value: Double) -> Int {
        let whole = Int(value)
        return Double(whole) < value ? whole + 1 : whole
    }
}

struct RasterTriangle3D {
    var a: Int32, b: Int32, c: Int32
    var surface: Int32
    var turned: Bool
    var isEven: Bool
    var even: F4
    var minX: Int32, maxX: Int32, minY: Int32, maxY: Int32
    var edges: (RasterEdge3D, RasterEdge3D, RasterEdge3D)
    var depth: SIMD3<Float>
    var weight: F3, weightX: F3, weightY: F3
}

struct RasterFrame3D {
    var width = 0
    var height = 0
    var clear = SIMD4<UInt8>(0, 0, 0, 0)
    var light = RasterLight3D()
    var gloss: RasterGlossScene3D?
    var asciiSets: AsciiNodeSets?
    var vertices: [RasterVertex3D] = []
    var partSlots: [UInt32] = []
    var triangles: [RasterTriangle3D] = []
    var surfaces: [RasterSurface3D] = []
    var textures: [RasterTexture3D] = []
    var glyphs: RasterGlyphs3D?
    var materials: [RasterMaterial3D] = []
    var locals: [RasterGlyphs3D.Vertex] = []
    var shading: RasterMaterialLane3D?

    func glyphTriangle(_ a: Int, _ b: Int, _ c: Int, _ surface: RasterSurface3D) -> RasterGlyphTriangle3D? {
        glyphs?.triangle(vertices[a], vertices[b], vertices[c], surface)
    }
    func isShaded(_ triangle: Int) -> Bool { !triangles[triangle].isEven && surfaces[Int(triangles[triangle].surface)].shader >= 0 }
    var bands: [[UInt32]] = []
    var firstBlend = UInt32.max
    var blended: [RasterBlend3D] = []
    var finishes: [RasterFinish3D] = []
    var firstPanel = UInt32.max
    var panels: [PanelPaint3D] = []
    var firstEmission = UInt32.max
    var emissions: [RasterEmission3D] = []
    var cards: RasterCards3D?
    var half = SIMD2<Float>(0, 0)
    var time = 0.0
    var drawnTriangles = 0
    var polygon: [RasterVertex3D] = []
    var clipped: [RasterVertex3D] = []
}

final class RasterLane3D {
    static let bandHeight = 16
    static let samplesX = SIMD4<Float>(0.375, 0.875, 0.125, 0.625)
    static let samplesY = SIMD4<Float>(0.125, 0.375, 0.625, 0.875)
    private static let wholeDoubles = 0x1p52
    private static let wholeFloats: Float = 0x1p23

    private var textures: [(shared: RasterTexture3D, own: RasterTexture3D)] = []
    private var depth: [SIMD4<Float>] = []
    private var owner: [SIMD4<UInt32>] = []
    private var samples: [SIMD4<UInt32>] = []
    private(set) var pixels: [UInt8] = []
    private(set) var ascii = AsciiBuffer3D()
    private var blank: [UInt8] = []
    private var blankColor = SIMD4<UInt8>(0, 0, 0, 0)

    var bytes: Int { (depth.capacity + owner.capacity + samples.capacity) * 16 + pixels.capacity + blank.capacity + ascii.bytes }

    func resize(width: Int, bands: Int, ascii: Bool) {
        let area = width * Self.bandHeight
        if ascii {
            self.ascii.resize(area: area, bands: bands)
        } else if depth.count != area {
            depth = Array(repeating: .zero, count: area)
            owner = Array(repeating: .zero, count: area)
        }
        if pixels.count != area * bands * 4 { pixels = Array(repeating: 0, count: area * bands * 4) }
    }

    func ownTextures(_ shared: [RasterTexture3D]) -> [RasterTexture3D] {
        if textures.count > shared.count { textures.removeLast(textures.count - shared.count) }
        for (i, texture) in shared.enumerated() {
            if i == textures.count { textures.append((texture, RasterTexture3D(sharing: texture))) }
            if textures[i].shared !== texture { textures[i] = (texture, RasterTexture3D(sharing: texture)) }
        }
        return textures.map(\.own)
    }

    func draw(_ frame: RasterFrame3D, bands: StrideTo<Int>) {
        var frame = frame
        frame.textures = ownTextures(frame.textures)
        frame.glyphs = frame.glyphs.map(RasterGlyphs3D.init(sharing:))
        if frame.asciiSets != nil { return Self.drawAscii(frame, bands, &ascii, &pixels) }
        var depth: [SIMD4<Float>] = [], owner: [SIMD4<UInt32>] = [], pixels: [UInt8] = []
        swap(&depth, &self.depth)
        swap(&owner, &self.owner)
        swap(&pixels, &self.pixels)
        let size = frame.width * Self.bandHeight * 4
        if blank.count != size || blankColor != frame.clear {
            blankColor = frame.clear
            blank = (0..<size).map { blankColor[$0 & 3] }
        }
        var slot = 0
        for band in bands {
            let top = band * Self.bandHeight, bottom = min(frame.height, top + Self.bandHeight)
            let start = slot * size, length = (bottom - top) * frame.width * 4
            slot += 1
            pixels.replaceSubrange(start..<start + length, with: blank[0..<length])
            let cards = frame.cards?.draws(band) == true
            if !cards && frame.bands[band].isEmpty { continue }
            let ids = frame.bands[band], (first, columns) = Self.see(frame, ids, top: top, bottom: bottom, &depth, &owner)
            frame.shading?.enter(frame, band)
            if cards || first < ids.endIndex {
                Self.blend(frame, ids[first...], columns, top: top, bottom: bottom, depth: &depth, owner: owner, samples: &samples, pixels: &pixels, start: start)
            } else if let gloss = frame.gloss {
                Self.shade(frame, gloss, columns, top: top, bottom: bottom, owner, &pixels, start)
            } else {
                Self.shade(frame, columns, top: top, bottom: bottom, owner, &pixels, start)
            }
        }
        swap(&depth, &self.depth)
        swap(&owner, &self.owner)
        swap(&pixels, &self.pixels)
    }

    private static func see(_ frame: RasterFrame3D, _ ids: [UInt32], top: Int, bottom: Int, _ depth: inout [SIMD4<Float>], _ owner: inout [SIMD4<UInt32>]) -> (first: Int, columns: Range<Int>) {
        for i in depth.indices { depth[i] = SIMD4(repeating: 1) }
        for i in owner.indices { owner[i] = .zero }
        let edge = min(frame.firstBlend, frame.firstPanel, frame.firstEmission)
        var first = ids.endIndex, left = Int32.max, right = Int32.min
        if let last = ids.last, last >= edge {
            first = ids.firstIndex { $0 >= edge } ?? first
        }
        for index in ids[..<first] {
            let t = frame.triangles[Int(index)]
            (left, right) = (min(left, t.minX), max(right, t.maxX))
            if frame.glyphs != nil, frame.surfaces[Int(t.surface)].cutout,
               let glyph = frame.glyphTriangle(Int(t.a), Int(t.b), Int(t.c), frame.surfaces[Int(t.surface)]) {
                coverGlyph(t, index &+ 1, top: top, bottom: bottom, frame, glyph, &depth, &owner)
            } else if frame.surfaces[Int(t.surface)].finish >= 0,
                      let opacity = RasterOpacity3D(frame, Int(t.a), Int(t.b), Int(t.c), frame.surfaces[Int(t.surface)]) {
                coverCutout(t, index &+ 1, top: top, bottom: bottom, width: frame.width, opacity, &depth, &owner)
            } else {
                cover(t, index &+ 1, top: top, bottom: bottom, width: frame.width, &depth, &owner)
            }
        }
        return (first, Int(left)..<max(Int(left), Int(right) + 1))
    }

    func collect(_ frame: RasterFrame3D, bands: StrideTo<Int>, into shading: RasterMaterialLane3D) -> [(band: Int, seen: RasterBandPoints3D)] {
        var frame = frame
        frame.textures = ownTextures(frame.textures)
        frame.glyphs = frame.glyphs.map(RasterGlyphs3D.init(sharing:))
        return bands.compactMap { band in
            let ids = frame.bands[band], top = band * Self.bandHeight, bottom = min(frame.height, top + Self.bandHeight)
            guard ids.contains(where: { $0 < frame.firstBlend && frame.isShaded(Int($0)) }) else { return nil }
            let columns = Self.see(frame, ids, top: top, bottom: bottom, &depth, &owner).columns
            return (band, shading.collect(frame, owner, columns, top: top, bottom: bottom))
        }
    }

    @inline(__always)
    static func put(_ color: SIMD4<UInt8>, _ pixels: inout [UInt8], _ at: Int) {
        pixels[at] = color.x
        pixels[at + 1] = color.y
        pixels[at + 2] = color.z
        pixels[at + 3] = color.w
    }

    @inline(__always)
    private static func firstAfter(_ crossing: Double, _ low: Double, _ high: Double) -> Int32 {
        let x = min(max(crossing, low), high), whole = Int32(x)
        return Double(whole) < x ? whole + 1 : whole
    }

    @inline(__always)
    private static func firstAfter(_ crossing: SIMD4<Double>, _ low: Double, _ high: Double) -> SIMD4<Int32> {
        let least = SIMD4(repeating: low), most = SIMD4(repeating: high)
        let above = least.replacing(with: crossing, where: crossing .> least), x = most.replacing(with: above, where: above .< most)
        let near = x + wholeDoubles, next = near.replacing(with: near + 1, where: near - wholeDoubles .< x)
        return SIMD4(Int32(truncatingIfNeeded: next.x.bitPattern), Int32(truncatingIfNeeded: next.y.bitPattern),
                     Int32(truncatingIfNeeded: next.z.bitPattern), Int32(truncatingIfNeeded: next.w.bitPattern))
    }

    @inline(__always)
    private static func narrow(_ edge: RasterEdge3D, _ lines: SIMD4<Double>, _ from: inout SIMD4<Double>, _ to: inout SIMD4<Double>) {
        let value = edge.start + edge.slope * lines, crossing = value - SIMD4(0.375, 0.875, 0.125, 0.625)
        switch edge.side {
        case .left: from.replace(with: crossing, where: crossing .> from)
        case .right: to.replace(with: crossing, where: crossing .< to)
        case .open: to.replace(with: -.infinity, where: value .<= 0)
        case .closed: to.replace(with: -.infinity, where: value .< 0)
        }
    }

    @inline(__always)
    private static func narrow(_ edge: RasterEdge3D, _ x: Double, _ y: Double, _ low: Double, _ high: Double, _ from: inout Int32, _ to: inout Int32) {
        let value = edge.start + edge.slope * y
        switch edge.side {
        case .left: from = max(from, firstAfter(value - x, low, high))
        case .right: to = min(to, firstAfter(value - x, low, high) - 1)
        case .open: if value <= 0 { to = .min }
        case .closed: if value < 0 { to = .min }
        }
    }

    @inline(__always)
    private static func centers(_ t: RasterTriangle3D, top: Int, bottom: Int, _ row: (Int, ClosedRange<Int32>, Float) -> Void) {
        let low = Double(t.minX), high = Double(t.maxX) + 1
        let first = max(top, Int(t.minY)), end = min(bottom, Int(t.maxY) + 1)
        guard first < end else { return }
        for y in first..<end {
            var from = t.minX, to = t.maxX
            let line = Double(y) + 0.5
            narrow(t.edges.0, 0.5, line, low, high, &from, &to)
            narrow(t.edges.1, 0.5, line, low, high, &from, &to)
            narrow(t.edges.2, 0.5, line, low, high, &from, &to)
            guard from <= to else { continue }
            row(y, from...to, t.depth.x + t.depth.z * (Float(y - Int(t.minY)) + 0.5))
        }
    }

    private static func coverCenter(_ t: RasterTriangle3D, _ id: UInt32, top: Int, bottom: Int, width: Int,
                                    _ depth: inout [Float], _ owner: inout [UInt32], _ start: Int) {
        centers(t, top: top, bottom: bottom) { y, across, base in
            let row = (y - top) * width
            for x in across {
                let i = row + Int(x), z = base + t.depth.y * (Float(x - t.minX) + 0.5)
                if z < depth[start + i] {
                    depth[start + i] = max(0, z)
                    owner[i] = id
                }
            }
        }
    }

    private static func layCenter(_ frame: RasterFrame3D, _ panel: inout PanelBrush3D, _ t: RasterTriangle3D, top: Int, bottom: Int,
                                  _ buffer: inout AsciiBuffer3D, _ pixels: inout [UInt8], _ start: Int) {
        var isTurned = false
        centers(t, top: top, bottom: bottom) { y, across, base in
            let row = start + (y - top) * frame.width
            let weight = RasterQuad3D(F4(t.weight + t.weightY * Float(y - Int(t.minY)), 0)), step = RasterQuad3D(F4(t.weightX, 0))
            for x in stride(from: Int(across.lowerBound), through: Int(across.upperBound), by: 4) {
                let i = row + x, dx = SIMD4<Float>(0, 1, 2, 3) + Float(x - Int(t.minX)), z = base + t.depth.y * (dx + 0.5)
                var under = SIMD4<UInt32>.zero, closer = SIMDMask<SIMD4<Int32>>(repeating: false)
                for s in 0..<min(4, Int(across.upperBound) - x + 1) where z[s] < buffer.depth[i + s] {
                    let at = (i + s) * 4
                    (under[s], closer[s]) = (packed(SIMD4(pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3])), true)
                }
                guard any(closer) else { continue }
                if !isTurned { panel.turn(to: t, frame) }
                isTurned = true
                let made = panel.ascii(frame, weight + step * dx, over: under, seen: closer)
                for s in 0..<4 where made.seen[s] {
                    buffer.depth[i + s] = max(0, z[s])
                    buffer.info[i + s] = unpacked(made.infos[s])
                    put(unpacked(made.colors[s]), &pixels, (i + s) * 4)
                }
            }
        }
    }

    @inline(__always)
    static func rows(_ t: RasterTriangle3D, top: Int, bottom: Int) -> Range<Int> {
        let first = max(top, Int(t.minY))
        return first..<max(first, min(bottom, Int(t.maxY) + 1))
    }

    @inline(__always)
    static func span(_ t: RasterTriangle3D, _ y: Int) -> (from: SIMD4<Int32>, to: SIMD4<Int32>, depth: SIMD4<Float>) {
        let low = Double(t.minX), high = Double(t.maxX) + 1, lines = Double(y) + SIMD4(0.125, 0.375, 0.625, 0.875)
        let spread = samplesX * t.depth.y + samplesY * t.depth.z
        var left = SIMD4(repeating: low), right = SIMD4(repeating: high)
        narrow(t.edges.0, lines, &left, &right)
        narrow(t.edges.1, lines, &left, &right)
        narrow(t.edges.2, lines, &left, &right)
        return (firstAfter(left, low, high), firstAfter(right, low, high) &- 1, spread + (t.depth.x + t.depth.z * Float(y - Int(t.minY))))
    }

    private static func cover(_ t: RasterTriangle3D, _ id: UInt32, top: Int, bottom: Int, width: Int, _ depth: inout [SIMD4<Float>], _ owner: inout [SIMD4<UInt32>]) {
        let mark = SIMD4(repeating: id)
        for y in rows(t, top: top, bottom: bottom) {
            let (from, to, base) = span(t, y), first = from.min(), last = to.max(), row = (y - top) * width
            guard first <= last else { continue }
            var at = SIMD4(repeating: first), across = SIMD4<Float>(repeating: Float(first - t.minX))
            for i in row + Int(first)...row + Int(last) {
                let z = base + t.depth.y * across, before = depth[i], closer = z .< before .& (at .>= from) .& (at .<= to)
                depth[i] = before.replacing(with: z, where: closer)
                owner[i] = owner[i].replacing(with: mark, where: closer)
                at &+= 1
                across += 1
            }
        }
    }

    private static func coverGlyph(_ t: RasterTriangle3D, _ id: UInt32, top: Int, bottom: Int, _ frame: RasterFrame3D,
                                   _ cutout: RasterGlyphTriangle3D, _ depth: inout [SIMD4<Float>], _ owner: inout [SIMD4<UInt32>]) {
        let mark = SIMD4(repeating: id)
        for y in rows(t, top: top, bottom: bottom) {
            let (from, to, base) = span(t, y), first = from.min(), last = to.max(), yOffset = (y - top) * frame.width
            guard first <= last else { continue }
            let origin = RasterQuad3D(F4(t.weight + t.weightY * Float(y - Int(t.minY)), 0)), step = RasterQuad3D(F4(t.weightX, 0))
            @inline(__always)
            func reach(_ x: Int32, _ before: SIMD4<Float>) -> (z: SIMD4<Float>, closer: SIMDMask<SIMD4<Int32>>) {
                let z = base + t.depth.y * Float(x - t.minX), at = SIMD4(repeating: x)
                return (z, (z .< before) .& (at .>= from) .& (at .<= to))
            }
            for start in stride(from: first, through: last, by: 4) {
                var open = SIMDMask<SIMD4<Int32>>(repeating: false)
                let end = min(start + 3, last), steps = SIMD4<Float>(0, 1, 2, 3) + Float(start - t.minX)
                for x in start...end { open[Int(x - start)] = any(reach(x, depth[yOffset + Int(x)]).closer) }
                guard any(open) else { continue }
                open = cutout.covers(origin + step * steps, t, frame, seen: open)
                for x in start...end where open[Int(x - start)] {
                    let i = yOffset + Int(x), (z, closer) = reach(x, depth[i])
                    depth[i] = depth[i].replacing(with: z, where: closer)
                    owner[i] = owner[i].replacing(with: mark, where: closer)
                }
            }
        }
    }

    private static func coverCutout(_ t: RasterTriangle3D, _ id: UInt32, top: Int, bottom: Int, width: Int, _ opacity: RasterOpacity3D,
                                    _ depth: inout [SIMD4<Float>], _ owner: inout [SIMD4<UInt32>]) {
        let mark = SIMD4(repeating: id)
        for y in rows(t, top: top, bottom: bottom) {
            let (from, to, base) = span(t, y), first = from.min(), last = to.max(), row = (y - top) * width
            guard first <= last else { continue }
            let weight = t.weight + t.weightY * Float(y - Int(t.minY))
            for x in first...last {
                let i = row + Int(x), across = Float(x - t.minX), z = base + t.depth.y * across, before = depth[i], at = SIMD4(repeating: x)
                let closer = (z .< before) .& (at .>= from) .& (at .<= to)
                guard any(closer), opacity.covers(weight + t.weightX * across) else { continue }
                depth[i] = before.replacing(with: z, where: closer)
                owner[i] = owner[i].replacing(with: mark, where: closer)
            }
        }
    }

    @inline(__always)
    private static func write(_ color: UInt32, _ pixels: inout [UInt8], _ at: Int) {
        guard at >= 0, at <= pixels.count &- 4 else { return }
        pixels[at] = UInt8(truncatingIfNeeded: color)
        pixels[at &+ 1] = UInt8(truncatingIfNeeded: color >> 8)
        pixels[at &+ 2] = UInt8(truncatingIfNeeded: color >> 16)
        pixels[at &+ 3] = UInt8(truncatingIfNeeded: color >> 24)
    }

    @inline(__always)
    static func average(_ colors: SIMD4<UInt32>) -> UInt32 {
        guard any(colors .!= colors.x) else { return colors.x }
        let redBlue = (colors & 0x00FF_00FF).wrappedSum() &+ 0x0002_0002, greenAlpha = (colors &>> 8 & 0x00FF_00FF).wrappedSum() &+ 0x0002_0002
        return redBlue >> 2 & 0x00FF_00FF | greenAlpha << 6 & 0xFF00_FF00
    }

    @inline(__always)
    private static func mixed(_ colors: SIMD4<UInt32>, where covered: SIMDMask<SIMD4<Int32>>, _ mix: (SIMD4<UInt8>) -> SIMD4<UInt8>) -> SIMD4<UInt32> {
        guard any(colors .!= colors.x) else { return colors.replacing(with: packed(mix(unpacked(colors.x))), where: covered) }
        var made = colors, under: UInt32?, over: UInt32 = 0
        for s in 0..<4 where covered[s] {
            if colors[s] != under { (under, over) = (colors[s], packed(mix(unpacked(colors[s])))) }
            made[s] = over
        }
        return made
    }

    @inline(__always)
    static func packed(_ color: SIMD4<UInt8>) -> UInt32 {
        UInt32(color.x) | UInt32(color.y) << 8 | UInt32(color.z) << 16 | UInt32(color.w) << 24
    }

    @inline(__always)
    static func unpacked(_ color: UInt32) -> SIMD4<UInt8> {
        SIMD4(UInt8(truncatingIfNeeded: color), UInt8(truncatingIfNeeded: color >> 8), UInt8(truncatingIfNeeded: color >> 16), UInt8(truncatingIfNeeded: color >> 24))
    }

    private static func blend(_ frame: RasterFrame3D, _ ids: ArraySlice<UInt32>, _ columns: Range<Int>, top: Int, bottom: Int, depth: inout [SIMD4<Float>],
                              owner: [SIMD4<UInt32>], samples: inout [SIMD4<UInt32>], pixels: inout [UInt8], start: Int) {
        let count = (bottom - top) * frame.width, clear = SIMD4(repeating: packed(frame.clear)), columns = columns.clamped(to: 0..<frame.width)
        if samples.count < count { samples = Array(repeating: .zero, count: count) }
        for row in stride(from: 0, to: count, by: frame.width) {
            for x in 0..<columns.lowerBound { samples[row + x] = clear }
            for x in columns.upperBound..<frame.width { samples[row + x] = clear }
        }
        if let gloss = frame.gloss {
            fill(frame, gloss, columns, top: top, bottom: bottom, owner, &samples)
        } else {
            var brushes = [Brush](repeating: Brush(), count: 8)
            let joinsPixels = frame.shading == nil
            for y in top..<bottom {
                let row = (y - top) * frame.width
                var x = columns.lowerBound, single = 0
                while x < columns.upperBound {
                    let i = row + x, ids = owner[i], id = ids.x
                    if joinsPixels, single == 0, x + 4 <= columns.upperBound {
                        if !any(((ids ^ id) | (owner[i + 1] ^ id) | (owner[i + 2] ^ id) | (owner[i + 3] ^ id)) .!= 0) {
                            let colors = brushes[Int(id & 7)].four(frame, id, x: x, y: y)
                            samples[i] = SIMD4(repeating: colors.x)
                            samples[i + 1] = SIMD4(repeating: colors.y)
                            samples[i + 2] = SIMD4(repeating: colors.z)
                            samples[i + 3] = SIMD4(repeating: colors.w)
                            x += 4
                            continue
                        }
                        single = 4
                    }
                    var last = brushes[Int(id & 7)].color(frame, id, x: x, y: y, owner, row), colors = SIMD4(repeating: last)
                    if any(ids .!= id) {
                        for s in 1..<4 {
                            if ids[s] != ids[s - 1] { last = brushes[Int(ids[s] & 7)].color(frame, ids[s], x: x, y: y, owner, row) }
                            colors[s] = last
                        }
                    }
                    samples[i] = colors
                    x += 1
                    single = max(0, single - 1)
                }
            }
        }
        frame.cards?.draw(frame, top: top, bottom: bottom, depth: &depth, samples: &samples)
        let edge = min(frame.firstPanel, frame.firstEmission)
        for id in ids where id < edge {
            let t = frame.triangles[Int(id)]
            guard let paint = RasterOpacity3D(frame, Int(t.a), Int(t.b), Int(t.c), frame.surfaces[Int(t.surface)]) else { continue }
            var brush = Brush()
            for y in rows(t, top: top, bottom: bottom) {
                let (from, to, base) = span(t, y), first = from.min(), last = to.max(), row = (y - top) * frame.width
                guard first <= last else { continue }
                let weight = t.weight + t.weightY * Float(y - Int(t.minY))
                for x in first...last {
                    let i = row + Int(x), at = SIMD4(repeating: x), across = Float(x - t.minX), z = base + t.depth.y * across
                    let covered = (at .>= from) .& (at .<= to) .& (z .<= depth[i])
                    guard any(covered) else { continue }
                    let opacity = paint.value(weight + t.weightX * across)
                    guard opacity > 0, opacity < RasterFinish3D.solid else { continue }
                    let color = unpacked(brush.color(frame, id &+ 1, x: Int(x), y: y))
                    let source = F4(Float(color.x), Float(color.y), Float(color.z), 255) * opacity + 0.5
                    samples[i] = mixed(samples[i], where: covered) { under in
                        let over = source + F4(Float(under.x), Float(under.y), Float(under.z), Float(under.w)) * (1 - opacity)
                        return SIMD4(UInt8(over.x), UInt8(over.y), UInt8(over.z), UInt8(min(255, over.w)))
                    }
                }
            }
        }
        if let first = ids.first(where: { $0 >= edge && $0 < frame.firstEmission }) {
            var panel = frame.panelBrush(frame.triangles[Int(first)].surface)
            for id in ids where id >= edge && id < frame.firstEmission {
                let t = frame.triangles[Int(id)]
                if panel.surface != t.surface {
                    panel.flush(frame, &depth, &samples)
                    panel = frame.panelBrush(t.surface)
                }
                panel.lay(frame, t, top: top, bottom: bottom, &depth, &samples)
            }
            panel.flush(frame, &depth, &samples)
        }
        for id in ids where id >= frame.firstEmission {
            let t = frame.triangles[Int(id)]
            lay(RasterSpriteBrush3D(frame, t), t, top: top, bottom: bottom, width: frame.width, &depth, &samples)
        }
        if frame.emissions.first?.linear == true {
            for i in 0..<count {
                let colors = samples[i]
                let pixel = RasterSpriteBrush3D.resolveLinear(unpacked(colors.x), unpacked(colors.y), unpacked(colors.z), unpacked(colors.w))
                put(pixel, &pixels, start + i * 4)
            }
        } else {
            for i in 0..<count { write(average(samples[i]), &pixels, start + i * 4) }
        }
    }

    private static func lay(_ paint: RasterSpriteBrush3D, _ t: RasterTriangle3D, top: Int, bottom: Int, width: Int,
                            _ depth: inout [SIMD4<Float>], _ samples: inout [SIMD4<UInt32>]) {
        for y in rows(t, top: top, bottom: bottom) {
            let (from, to, base) = span(t, y), first = from.min(), last = to.max(), row = (y - top) * width
            guard first <= last else { continue }
            let weight = t.weight + t.weightY * Float(y - Int(t.minY))
            for x in first...last {
                let i = row + Int(x), at = SIMD4(repeating: x)
                let dx = Float(x - t.minX), z = base + t.depth.y * dx
                let covered = (at .>= from) .& (at .<= to) .& (z .<= depth[i])
                guard any(covered) else { continue }
                let source = paint.color(weight + t.weightX * dx)
                guard source.w > 0 else { continue }
                samples[i] = mixed(samples[i], where: covered) { paint.blend(source, over: $0) }
            }
        }
    }

    @inline(__always)
    static func bytes(_ color: F4) -> SIMD4<UInt8> {
        func byte(_ part: Float) -> UInt8 { UInt8((part > 0 ? min(part, 1) : 0) * 255 + 0.5) }
        return SIMD4(byte(color.x), byte(color.y), byte(color.z), 255)
    }

    private struct Brush {
        private var id = UInt32.max
        private var from = 0
        private var reach: UInt = 0
        private(set) var colors = SIMD4<UInt32>(repeating: 0)
        private(set) var infos = SIMD4<UInt32>(repeating: 0)

        @inline(__always)
        mutating func color(_ frame: RasterFrame3D, _ next: UInt32, x: Int, y: Int, _ owner: [SIMD4<UInt32>], _ row: Int) -> UInt32 {
            let place = y &* (2 * SceneRaster3D.maxSide) &+ x
            if next != id || UInt(bitPattern: place &- from) >= reach {
                (id, from) = (next, place)
                var seen = SIMDMask<SIMD4<Int32>>(repeating: true)
                for i in 1..<4 { seen[i] = x + i < frame.width && any(owner[row + x + i] .== next) }
                load(frame, next, x: x, y: y, seen)
            }
            return colors[(place &- from) & 3]
        }

        @inline(__always)
        mutating func four(_ frame: RasterFrame3D, _ next: UInt32, x: Int, y: Int) -> SIMD4<UInt32> {
            if next != id || reach < .max {
                (id, from) = (next, y &* (2 * SceneRaster3D.maxSide) &+ x)
                load(frame, next, x: x, y: y, SIMDMask(repeating: true))
            }
            return colors
        }

        @inline(__always)
        mutating func color(_ frame: RasterFrame3D, _ id: UInt32, x: Int, y: Int) -> UInt32 {
            let place = y &* (2 * SceneRaster3D.maxSide) &+ x
            if UInt(bitPattern: place &- from) >= reach {
                from = place
                load(frame, id, x: x, y: y, SIMDMask(repeating: true))
            }
            return colors[(place &- from) & 3]
        }

        mutating func fill(_ frame: RasterFrame3D, _ next: UInt32, _ run: Range<Int>, y: Int, _ owner: [SIMD4<UInt32>], _ row: Int,
                           _ pixels: inout [UInt8], _ start: Int) {
            for x in run { RasterLane3D.put(unpacked(color(frame, next, x: x, y: y, owner, row)), &pixels, start + x * 4) }
        }

        @inline(never)
        mutating func load(_ frame: RasterFrame3D, _ id: UInt32, x: Int, y: Int, _ seen: SIMDMask<SIMD4<Int32>>) {
            reach = .max
            guard id > 0 else {
                colors = SIMD4(repeating: RasterLane3D.packed(frame.clear))
                return infos = SIMD4(repeating: RasterLane3D.packed(AsciiBuffer3D.clear))
            }
            let t = frame.triangles[Int(id) - 1]
            guard !t.isEven || frame.light.fogs && frame.surfaces[Int(t.surface)].shader == -1 else { return colors = Self.bytes(RasterQuad3D(t.even)) }
            reach = 4
            colors = shaded(frame, t, id, x: x, y: y, seen)
        }

        @inline(__always)
        private static func bytes(_ color: RasterQuad3D) -> SIMD4<UInt32> {
            @inline(__always)
            func byte(_ part: F4) -> SIMD4<UInt32> {
                let level = F4.zero.replacing(with: part.replacing(with: 1, where: part .> 1), where: part .> 0) * 255 + 0.5
                let near = level + wholeFloats, whole = near.replacing(with: near - 1, where: near - wholeFloats .> level)
                return SIMD4(whole.x.bitPattern, whole.y.bitPattern, whole.z.bitPattern, whole.w.bitPattern) & 255
            }
            return byte(color.x) | byte(color.y) &<< 8 | byte(color.z) &<< 16 | 0xFF00_0000
        }

        @inline(__always)
        private mutating func shaded(_ frame: RasterFrame3D, _ t: RasterTriangle3D, _ id: UInt32, x: Int, y: Int, _ seen: SIMDMask<SIMD4<Int32>>) -> SIMD4<UInt32> {
            let across = SIMD4<Float>(0, 1, 2, 3) + Float(x - Int(t.minX)), down = Float(y - Int(t.minY))
            var shares = RasterQuad3D(t.weight, t.weightX, t.weightY, shares: RasterQuad3D(F4(repeating: 1), across, F4(repeating: down)))
            let sum = shares.x + shares.y + shares.z
            shares = shares / sum
            for i in 0..<4 where !(sum[i] > 0) { (shares.x[i], shares.y[i], shares.z[i]) = (1 / 3, 1 / 3, 1 / 3) }
            let a = frame.vertices[Int(t.a)], b = frame.vertices[Int(t.b)], c = frame.vertices[Int(t.c)]
            let world = RasterQuad3D(a.world, b.world, c.world, shares: shares)
            if t.isEven { return Self.bytes(frame.light.fogged(RasterQuad3D(t.even), at: world)) }
            let surface = frame.surfaces[Int(t.surface)]
            if surface.shader >= 0, let shading = frame.shading { return Self.bytes(shading.colors(frame, id &- 1, surface.shader, x: x, y: y, seen)) }
            var base = RasterQuad3D(shares.mixed(a.color.x, b.color.x, c.color.x), shares.mixed(a.color.y, b.color.y, c.color.y),
                                    shares.mixed(a.color.z, b.color.z, c.color.z))
            if surface.shader == RasterSurface3D.shadedAtVertices { return Self.bytes(base) }
            let finish = surface.finish >= 0 ? frame.finishes[surface.finish] : nil
            if surface.texture >= 0 {
                let u = shares.mixed(a.uv.x, b.uv.x, c.uv.x), v = shares.mixed(a.uv.y, b.uv.y, c.uv.y)
                let texture = frame.textures[surface.texture]
                if let finish {
                    for i in 0..<4 where seen[i] {
                        let uv = SIMD2(u[i], v[i]), texel = finish.readsAlpha ? texture.color(uv, finish.wrap) : texture.sample(uv, finish.wrap)
                        base.x[i] *= texel.x
                        base.y[i] *= texel.y
                        base.z[i] *= texel.z
                    }
                } else {
                    base = base * texture.sample(u, v, seen)
                }
            }
            let normal = RasterQuad3D(a.normal, b.normal, c.normal, shares: shares)
            if frame.asciiSets != nil { infos = AsciiBuffer3D.sample(surface, eye: frame.light.eye, world: world, normal: normal) }
            var occlusion = finish?.readsAlpha == true ? F4(repeating: 1) : shares.mixed(a.color.w, b.color.w, c.color.w)
            if surface.glyph >= 0, let glyph = frame.glyphTriangle(Int(t.a), Int(t.b), Int(t.c), surface) {
                if glyph.g.isWater { return Self.bytes(glyph.water(base, t, sum, world: world, light: frame.light, seen: seen)) }
                let marks = glyph.sample(shares, t, sum, world: world, normal: normal, light: frame.light, seen: seen)
                return Self.bytes(glyph.color(marks, frame.light, surface, base: base, occlusion: occlusion, world: world, normal: normal, turned: t.turned, seen: seen))
            }
            var lit = surface.normalMap >= 0 || surface.finishMap >= 0
                ? mapped(frame, surface, (a, b, c), shares, turned: t.turned, base: base, occlusion: &occlusion, world: world, normal: normal, wrap: finish?.wrap ?? .init(), seen)
                : frame.light.color(surface, base: base, occlusion: occlusion, world: world, normal: t.turned ? -normal : normal, seen: seen)
            if let finish, finish.emission != .zero {
                var glow = RasterQuad3D(finish.emission)
                if finish.emissionTexture >= 0 {
                    let u = shares.mixed(a.uv.x, b.uv.x, c.uv.x), v = shares.mixed(a.uv.y, b.uv.y, c.uv.y)
                    for i in 0..<4 where seen[i] {
                        let texel = frame.textures[finish.emissionTexture].sample(SIMD2(u[i], v[i]), finish.emissionWrap)
                        glow.x[i] *= texel.x
                        glow.y[i] *= texel.y
                        glow.z[i] *= texel.z
                    }
                }
                lit = lit + glow
            }
            return Self.bytes(frame.light.fogged(lit, at: world))
        }

        @inline(never)
        private func mapped(_ frame: RasterFrame3D, _ surface: RasterSurface3D, _ corners: (RasterVertex3D, RasterVertex3D, RasterVertex3D), _ shares: RasterQuad3D, turned: Bool,
                            base: RasterQuad3D, occlusion: inout F4, world: RasterQuad3D, normal: RasterQuad3D, wrap: ModelPreviewPayload.Wrap, _ seen: SIMDMask<SIMD4<Int32>>) -> RasterQuad3D {
            let (a, b, c) = corners
            let u = shares.mixed(a.uv.x, b.uv.x, c.uv.x), v = shares.mixed(a.uv.y, b.uv.y, c.uv.y)
            var normal = normal, polish = RasterPolish3D(surface)
            if surface.normalMap >= 0 {
                normal = RasterRelief3D(a, b, c).normal(normal, frame.textures[surface.normalMap].sample(u, v, seen, wrap), scale: surface.normalScale)
            }
            if surface.finishMap >= 0 {
                let texel = frame.textures[surface.finishMap].sample(u, v, seen, wrap)
                occlusion *= texel.x
                polish = RasterPolish3D(surface, roughness: texel.y, metalness: texel.z)
            }
            return frame.light.color(surface, polish, base: base, occlusion: occlusion, world: world, normal: turned ? -normal : normal, seen: seen)
        }
    }

    private static func drawAscii(_ frame: RasterFrame3D, _ bands: StrideTo<Int>, _ buffer: inout AsciiBuffer3D, _ pixels: inout [UInt8]) {
        var start = 0
        for band in bands {
            let top = band * bandHeight, bottom = min(frame.height, top + bandHeight)
            let area = (bottom - top) * frame.width
            buffer.clear(start, count: area)
            let ids = frame.bands[band], first = (ids.lastIndex { $0 < frame.firstPanel } ?? -1) + 1
            for index in ids[..<first] {
                coverCenter(frame.triangles[Int(index)], index &+ 1, top: top, bottom: bottom, width: frame.width, &buffer.depth, &buffer.owner, start)
            }
            shadeAscii(frame, top: top, bottom: bottom, buffer.owner, &buffer.info, &pixels, start)
            frame.cards?.drawAscii(frame, top: top, bottom: bottom, start: start, buffer: &buffer, pixels: &pixels)
            if first < ids.endIndex {
                var panel = frame.panelBrush(frame.triangles[Int(ids[first])].surface)
                for index in ids[first...] {
                    let t = frame.triangles[Int(index)]
                    if panel.surface != t.surface { panel = frame.panelBrush(t.surface) }
                    layCenter(frame, &panel, t, top: top, bottom: bottom, &buffer, &pixels, start)
                }
            }
            start += area
        }
    }

    private static func shadeAscii(_ frame: RasterFrame3D, top: Int, bottom: Int, _ owner: [UInt32], _ info: inout [SIMD4<UInt8>], _ pixels: inout [UInt8], _ start: Int) {
        var brush = Brush()
        for y in top..<bottom {
            let row = (y - top) * frame.width
            var x = 0
            while x < frame.width {
                let id = owner[row + x], from = x
                repeat { x += 1 } while x < min(from + 4, frame.width) && owner[row + x] == id
                brush.load(frame, id, x: from, y: y, SIMD4(0, 1, 2, 3) .< Int32(x - from))
                for i in from..<x {
                    put(unpacked(brush.colors[i - from]), &pixels, (start + row + i) * 4)
                    info[start + row + i] = unpacked(brush.infos[i - from])
                }
            }
        }
    }

    private static func shade(_ frame: RasterFrame3D, _ columns: Range<Int>, top: Int, bottom: Int, _ owner: [SIMD4<UInt32>], _ pixels: inout [UInt8], _ start: Int) {
        var brushes = [Brush](repeating: Brush(), count: 8)
        for y in top..<bottom {
            let row = (y - top) * frame.width, line = start + row * 4
            var x = columns.lowerBound
            while x < columns.upperBound {
                let ids = owner[row + x], id = ids.x
                if ids == SIMD4(repeating: id) {
                    let from = x
                    repeat { x += 1 } while x < columns.upperBound && owner[row + x] == ids
                    if id > 0 { brushes[Int(id & 7)].fill(frame, id, from..<x, y: y, owner, row, &pixels, line) }
                    continue
                }
                var last: UInt32 = 0, redBlue: UInt32 = 0x0002_0002, greenAlpha: UInt32 = 0x0002_0002
                for s in 0..<4 {
                    if s == 0 || ids[s] != ids[s - 1] { last = brushes[Int(ids[s] & 7)].color(frame, ids[s], x: x, y: y, owner, row) }
                    redBlue &+= last & 0x00FF_00FF
                    greenAlpha &+= last >> 8 & 0x00FF_00FF
                }
                put(unpacked(redBlue >> 2 & 0x00FF_00FF | greenAlpha << 6 & 0xFF00_FF00), &pixels, line + x * 4)
                x += 1
            }
        }
    }
}
