import Foundation
import LoomCore
import LoomGeometry

struct LoomPixelGrid {
    let width: Int
    let height: Int
    let bytesPerRow: Int
    let pixels: [UInt8]

    init(width: Int, height: Int, bytesPerRow: Int, pixels: [UInt8]) {
        (self.width, self.height, self.bytesPerRow, self.pixels) = (width, height, bytesPerRow, pixels)
    }

    var colorsFitAlpha: Bool {
        for y in 0 ..< height {
            let row = y * bytesPerRow
            for x in 0 ..< width {
                let start = row + x * 4, alpha = pixels[start + 3]
                if pixels[start] > alpha || pixels[start + 1] > alpha || pixels[start + 2] > alpha { return false }
            }
        }
        return true
    }

    func bytes(_ x: Int, _ y: Int) -> SIMD4<UInt8> {
        let start = max(0, min(height - 1, y)) * bytesPerRow + max(0, min(width - 1, x)) * 4
        return SIMD4(pixels[start], pixels[start + 1], pixels[start + 2], pixels[start + 3])
    }

    func pixel(_ x: Int, _ y: Int) -> SIMD4<Float> {
        let color = bytes(x, y)
        return SIMD4(Float(color.x), Float(color.y), Float(color.z), Float(color.w)) / 255
    }

    func smooth(_ x: CGFloat, _ y: CGFloat) -> SIMD4<Float> {
        let left = (x - 0.5).rounded(.down), top = (y - 0.5).rounded(.down)
        let fx = Float(LoomPixelTaps.blend(Double(x - 0.5 - left))), fy = Float(LoomPixelTaps.blend(Double(y - 0.5 - top))), column = Int(left), row = Int(top)
        if fx == 0, fy == 0 { return pixel(column, row) }
        let upper = pixel(column, row) * (1 - fx) + pixel(column + 1, row) * fx
        let lower = pixel(column, row + 1) * (1 - fx) + pixel(column + 1, row + 1) * fx
        return upper * (1 - fy) + lower * fy
    }

    @inline(__always)
    static func level(_ value: Float) -> UInt8 { level(Double(value)) }

    @inline(__always)
    static func level(_ value: Double) -> UInt8 {
        let inside = max(0, min(255, value)), whole = Int32(inside)
        return UInt8(truncatingIfNeeded: inside - Double(whole) >= 0.5 ? whole &+ 1 : whole)
    }

    func resampled(columns: [LoomPixelTaps], rows: [LoomPixelTaps]) -> LoomPixelGrid {
        let left = columns.map(\.first).min() ?? 0, right = columns.map { $0.first + $0.weights.count }.max() ?? 0, row = columns.count * 4
        var result = [UInt8](repeating: 0, count: row * rows.count), sums = [Double](repeating: 0, count: (right - left) * 4)
        let places = columns.allSatisfy { $0.weights == [1] } ? columns.map { $0.first * 4 } : nil
        for (y, down) in rows.enumerated() {
            if let places, down.weights == [1] {
                for (x, place) in places.enumerated() {
                    let start = down.first * bytesPerRow + place, target = y * row + x * 4, alpha = pixels[start + 3]
                    for channel in 0 ..< 3 { result[target + channel] = min(alpha, pixels[start + channel]) }
                    result[target + 3] = alpha
                }
                continue
            }
            for index in 0 ..< sums.count { sums[index] = 0 }
            for (line, weight) in down.weights.enumerated() {
                let start = (down.first + line) * bytesPerRow + left * 4
                for index in 0 ..< sums.count { sums[index] += Double(pixels[start + index]) * weight }
            }
            for (x, across) in columns.enumerated() {
                var sum = SIMD4<Double>.zero
                var start = (across.first - left) * 4
                for weight in across.weights {
                    sum += SIMD4(sums[start], sums[start + 1], sums[start + 2], sums[start + 3]) * weight
                    start += 4
                }
                let alpha = Self.level(sum.w), target = y * row + x * 4
                result[target] = min(alpha, Self.level(sum.x))
                result[target + 1] = min(alpha, Self.level(sum.y))
                result[target + 2] = min(alpha, Self.level(sum.z))
                result[target + 3] = alpha
            }
        }
        return LoomPixelGrid(width: columns.count, height: rows.count, bytesPerRow: row, pixels: result)
    }
}

struct LoomPixelTaps {
    private static let blends = [0, 0.0625, 0.125, 0.25, 0.5, 0.75, 0.875, 0.9375, 1]

    let first: Int
    let weights: [Double]

    init(at center: Double, step: Double, count: Int, quality: LoomPictureDrawing.Quality) {
        let center = max(0, min(Double(count), center)), step = min(step, Double(count))
        let reach = quality == .medium ? step / 2 : step * 2
        guard step > 1.0001, quality != .low else {
            let left = (center - 0.5).rounded(.down), blend = Self.blend(center - 0.5 - left), low = Int(left)
            if blend == 0 || low + 1 >= count || low < 0 {
                (first, weights) = (max(0, min(count - 1, low)), [1])
            } else {
                (first, weights) = (low, [1 - blend, blend])
            }
            return
        }
        let from = max(0, center - reach), to = min(Double(count), center + reach), start = min(count - 1, Int(from))
        let pixels = start ..< max(start + 1, Int(to.rounded(.up)))
        let shares = pixels.map { pixel in
            quality == .medium ? min(to, Double(pixel + 1)) - max(from, Double(pixel)) : Self.lanczos((Double(pixel) + 0.5 - center) / step)
        }
        let total = shares.reduce(0, +)
        (first, weights) = (start, shares.map { $0 / total })
    }

    static func blend(_ part: Double) -> Double { blends[Int((max(0, min(1, part)) * 8).rounded())] }

    private static func lanczos(_ distance: Double) -> Double {
        let angle = abs(distance) * .pi
        if angle < 1e-6 { return 1 }
        return angle < 2 * .pi ? sin(angle) / angle * sin(angle / 2) / (angle / 2) : 0
    }
}

struct LoomPixelSampler {
    private let grid: LoomPixelGrid
    private let rect: CGRect
    private let nearest: Bool
    private let place: CGAffineTransform
    private let size: CGSize
    private let origin: CGPoint
    private let corner: (x: Int, y: Int)?

    init?(_ grid: LoomPixelGrid, in rect: CGRect, quality: LoomPictureDrawing.Quality, place: CGAffineTransform, visible: CGRect) {
        guard rect.width > 0, rect.height > 0, grid.width > 0, grid.height > 0 else { return nil }
        (self.rect, self.place, nearest) = (rect, place, quality == .none)
        let across = CGFloat(grid.width) / rect.width, down = CGFloat(grid.height) / rect.height
        let stepX = hypot(place.a, place.c) * across, stepY = hypot(place.b, place.d) * down
        guard stepX.isFinite, stepY.isFinite, across.isFinite, down.isFinite, place.tx.isFinite, place.ty.isFinite else { return nil }
        let isSmaller = max(stepX, stepY) > 1.0001, reduces = isSmaller && !nearest && quality != .low
        if !nearest, !isSmaller, place.b == 0, place.c == 0 {
            let left = (place.a * (visible.minX + 0.5) + place.tx - rect.minX) * across, top = (rect.maxY - place.d * (visible.minY + 0.5) - place.ty) * down
            let columns = (0 ..< Int(visible.width)).map { LoomPixelTaps(at: Double(left + CGFloat($0) * place.a * across), step: Double(stepX), count: grid.width, quality: quality) }
            let rows = (0 ..< Int(visible.height)).map { LoomPixelTaps(at: Double(top - CGFloat($0) * place.d * down), step: Double(stepY), count: grid.height, quality: quality) }
            func unchanged(_ taps: [LoomPixelTaps], count: Int) -> Bool {
                taps.count == count && taps.indices.allSatisfy { taps[$0].first == $0 && taps[$0].weights == [1] }
            }
            let direct = unchanged(columns, count: grid.width) && unchanged(rows, count: grid.height) && grid.colorsFitAlpha
            self.grid = direct ? grid : grid.resampled(columns: columns, rows: rows)
            (size, origin, corner) = (.zero, .zero, (Int(visible.minX), Int(visible.minY)))
            return
        }
        corner = nil
        func side(_ count: Int, _ step: CGFloat) -> Int { reduces && step > 1.0001 ? max(1, Int((CGFloat(count) / step - 0.001).rounded(.up))) : count }
        let width = side(grid.width, stepX), height = side(grid.height, stepY)
        size = CGSize(width: CGFloat(width), height: CGFloat(height))
        guard width < grid.width || height < grid.height else {
            (self.grid, origin) = (grid, .zero)
            return
        }
        func span(_ low: CGFloat, _ high: CGFloat, _ count: Int) -> Range<Int> {
            let limit = CGFloat(count), start = max(0, min(limit - 1, (low * limit).rounded(.down) - 1))
            return Int(start) ..< Int(max(start + 1, min(limit, (high * limit).rounded(.up) + 1)))
        }
        func taps(_ range: Range<Int>, _ count: Int, from length: Int) -> [LoomPixelTaps] {
            let step = Double(length) / Double(count), stride = quality == .medium || count == 1 ? step : Double(length - 1) / Double(count - 1)
            let start = quality == .medium || count == 1 ? step / 2 : 0.5
            return range.map { LoomPixelTaps(at: start + Double($0) * stride, step: step, count: length, quality: quality) }
        }
        let shown = visible.applying(place)
        let columns = span((shown.minX - rect.minX) / rect.width, (shown.maxX - rect.minX) / rect.width, width)
        let rows = span((rect.maxY - shown.maxY) / rect.height, (rect.maxY - shown.minY) / rect.height, height)
        self.grid = grid.resampled(columns: taps(columns, width, from: grid.width), rows: taps(rows, height, from: grid.height))
        origin = CGPoint(x: CGFloat(columns.lowerBound), y: CGFloat(rows.lowerBound))
    }

    var isCopied: Bool { corner != nil }

    func bytes(x: Int, y: Int) -> SIMD4<UInt8> { corner.map { grid.bytes(x - $0.x, y - $0.y) } ?? .zero }

    func color(x: Int, y: Int) -> SIMD4<Float> {
        if let corner { return grid.pixel(x - corner.x, y - corner.y) }
        let point = CGPoint(x: CGFloat(x) + 0.5, y: CGFloat(y) + 0.5).applying(place)
        let u = (point.x - rect.minX) / rect.width * size.width - origin.x, v = (rect.maxY - point.y) / rect.height * size.height - origin.y
        guard abs(u) < 1e9, abs(v) < 1e9 else { return .zero }
        return nearest ? grid.pixel(Int(u.rounded(.down)), Int(v.rounded(.down))) : grid.smooth(u, v)
    }
}

struct LoomShapeCoverage {
    enum Shape {
        case rect(CGRect)
        case ellipse(CGRect)

        var bounds: CGRect {
            switch self {
            case let .rect(rect), let .ellipse(rect): return rect
            }
        }

        func contains(_ point: CGPoint) -> Bool {
            switch self {
            case let .rect(rect):
                return point.x >= rect.minX && point.x < rect.maxX && point.y >= rect.minY && point.y < rect.maxY
            case let .ellipse(rect):
                let x = (point.x - rect.midX) / (rect.width / 2), y = (point.y - rect.midY) / (rect.height / 2)
                return x * x + y * y <= 1
            }
        }
    }

    private static let grid = 8

    private let shape: Shape
    private let place: CGAffineTransform
    private let frame: CGRect
    private let isUpright: Bool

    init?(_ shape: Shape, transform: CGAffineTransform) {
        let bounds = shape.bounds, determinant = transform.a * transform.d - transform.b * transform.c
        guard bounds.width > 0, bounds.height > 0, determinant != 0, determinant.isFinite else { return nil }
        self.shape = shape
        place = transform.inverted()
        frame = bounds.applying(transform)
        guard LoomRuntimeLimits.isSane(frame) else { return nil }
        if case .rect = shape { isUpright = (transform.b == 0 && transform.c == 0) || (transform.a == 0 && transform.d == 0) } else { isUpright = false }
    }

    func visible(in width: Int, _ height: Int) -> CGRect? {
        let columns = columns(in: width), rows = rows(in: height)
        guard !columns.isEmpty, !rows.isEmpty else { return nil }
        return CGRect(x: CGFloat(columns.lowerBound), y: CGFloat(rows.lowerBound), width: CGFloat(columns.count), height: CGFloat(rows.count))
    }

    func columns(in width: Int) -> Range<Int> { Self.span(frame.minX, frame.maxX, limit: width) }
    func rows(in height: Int) -> Range<Int> { Self.span(frame.minY, frame.maxY, limit: height) }

    private static func span(_ low: CGFloat, _ high: CGFloat, limit: Int) -> Range<Int> {
        let start = max(0, min(CGFloat(limit), low.rounded(.down))), end = max(start, min(CGFloat(limit), high.rounded(.up)))
        return Int(start) ..< Int(end)
    }

    struct Row {
        fileprivate(set) var values: [Float]
        fileprivate var widths: [CGFloat] = []
        fileprivate var height: CGFloat = -1
        fileprivate var corners: [Bool] = []
        fileprivate var line = Int.min
    }

    func row(over columns: Range<Int>) -> Row {
        var row = Row(values: [Float](repeating: 0, count: columns.count))
        if isUpright { row.widths = columns.map { max(0, min(CGFloat($0) + 1, frame.maxX) - max(CGFloat($0), frame.minX)) } }
        return row
    }

    func fill(_ row: inout Row, columns: Range<Int>, y: Int) {
        if isUpright {
            let height = max(0, min(CGFloat(y) + 1, frame.maxY) - max(CGFloat(y), frame.minY))
            guard height != row.height else { return }
            row.height = height
            for index in row.values.indices { row.values[index] = Float(row.widths[index] * height) }
            return
        }
        let above = row.line == y ? row.corners : corners(columns, y), below = corners(columns, y + 1)
        for (index, x) in columns.enumerated() {
            row.values[index] = above[index] && above[index + 1] && below[index] && below[index + 1] ? 1 : part(x: x, y: y)
        }
        (row.corners, row.line) = (below, y + 1)
    }

    private func corners(_ columns: Range<Int>, _ y: Int) -> [Bool] {
        (columns.lowerBound ... columns.upperBound).map { shape.contains(CGPoint(x: CGFloat($0), y: CGFloat(y)).applying(place)) }
    }

    private func part(x: Int, y: Int) -> Float {
        let left = CGFloat(x), top = CGFloat(y)
        if case let .ellipse(rect) = shape {
            let a = CGPoint(x: left, y: top).applying(place)
            let b = CGPoint(x: left + 1, y: top).applying(place)
            let c = CGPoint(x: left, y: top + 1).applying(place)
            let d = CGPoint(x: left + 1, y: top + 1).applying(place)
            func nearest(_ center: CGFloat, _ a: CGFloat, _ b: CGFloat, _ c: CGFloat, _ d: CGFloat) -> CGFloat {
                let low = min(min(a, b), min(c, d)), high = max(max(a, b), max(c, d))
                return min(high, max(low, center))
            }
            let closest = CGPoint(x: nearest(rect.midX, a.x, b.x, c.x, d.x), y: nearest(rect.midY, a.y, b.y, c.y, d.y))
            if !shape.contains(closest) { return 0 }
        }
        func holds(_ dx: CGFloat, _ dy: CGFloat) -> Bool { shape.contains(CGPoint(x: left + dx, y: top + dy).applying(place)) }
        return Self.share { holds($0.x, $0.y) }
    }

    private static func share(_ holds: (CGPoint) -> Bool) -> Float {
        var hits = 0
        let side = CGFloat(grid)
        for row in 0 ..< grid {
            for column in 0 ..< grid where holds(CGPoint(x: (CGFloat(column) + 0.5) / side, y: (CGFloat(row) + 0.5) / side)) { hits += 1 }
        }
        return Float(hits) / Float(grid * grid)
    }

    static func joined(_ areas: [LoomShapeCoverage], evenOdd: Bool, width: Int, height: Int) -> [Float] {
        var whole = [Int32](repeating: 0, count: width * height), parts = whole, values = [Float](repeating: 0, count: whole.count)
        for area in areas {
            let columns = area.columns(in: width)
            var row = area.row(over: columns)
            for y in area.rows(in: height) {
                area.fill(&row, columns: columns, y: y)
                for (index, x) in columns.enumerated() where row.values[index] > 0 {
                    if row.values[index] == 1 { whole[y * width + x] += 1 } else { (parts[y * width + x], values[y * width + x]) = (parts[y * width + x] + 1, row.values[index]) }
                }
            }
        }
        for index in values.indices {
            let covers = evenOdd ? whole[index] % 2 == 1 : whole[index] > 0
            if parts[index] == 0 || covers && !evenOdd {
                values[index] = covers ? 1 : 0
            } else if parts[index] > 1 {
                let corner = CGPoint(x: CGFloat(index % width), y: CGFloat(index / width))
                values[index] = share { spot in
                    let count = areas.filter { $0.shape.contains(CGPoint(x: corner.x + spot.x, y: corner.y + spot.y).applying($0.place)) }.count
                    return evenOdd ? count % 2 == 1 : count > 0
                }
            } else if covers {
                values[index] = 1 - values[index]
            }
        }
        return values
    }
}

struct LoomLinearRamp {
    private let colors: [SIMD4<Float>]
    private let start: CGPoint
    private let axis: CGPoint
    private let place: CGAffineTransform

    init?(_ colors: [SIMD4<Float>], from start: CGPoint, to end: CGPoint, place: CGAffineTransform) {
        let dx = end.x - start.x, dy = end.y - start.y, length = dx * dx + dy * dy
        guard !colors.isEmpty, length > 0, length.isFinite else { return nil }
        (self.colors, self.start, self.place, axis) = (colors, start, place, CGPoint(x: dx / length, y: dy / length))
    }

    func color(x: Int, y: Int) -> SIMD4<Float> {
        let point = CGPoint(x: CGFloat(x) + 0.5, y: CGFloat(y) + 0.5).applying(place)
        let part = (point.x - start.x) * axis.x + (point.y - start.y) * axis.y
        let position = Float(max(0, min(1, part))) * Float(colors.count - 1), index = min(Int(position), colors.count - 1)
        let next = min(index + 1, colors.count - 1), fraction = position - Float(index)
        return LoomSoftwarePicture.premultiplied(colors[index] * (1 - fraction) + colors[next] * fraction)
    }
}

struct LoomSoftwarePicture {
    private enum Source {
        case color(SIMD4<Float>)
        case ramp(LoomLinearRamp)
        case picture(LoomPixelSampler)
    }

    private struct Cut {
        let area: LoomShapeCoverage
        let sampler: LoomPixelSampler
    }

    struct Clip {
        let columns: Range<Int>
        let rows: Range<Int>
        let mask: [Float]?
        let isCrisp: Bool

        static func crisp(_ value: Float) -> Float { value > 1 / 512 ? 1 : 0 }
    }

    let width: Int
    let height: Int
    let bytesPerRow: Int
    private(set) var pixels: [UInt8]
    private let isOpaque: Bool

    init?(_ drawing: LoomPictureDrawing, packedRows: Bool = false, grid: (LoomPixelImage) -> LoomPixelGrid?) {
        guard let (width, height) = LoomRuntimeLimits.bitmap(width: CGFloat(drawing.pixelWidth), height: CGFloat(drawing.pixelHeight), scale: 1) else { return nil }
        (self.width, self.height, isOpaque) = (width, height, drawing.isOpaque)
        bytesPerRow = packedRows ? width * 4 : LoomBitmapPlan.rowBytes(width)
        pixels = [UInt8](repeating: 0, count: bytesPerRow * height)
        if isOpaque { for index in stride(from: 3, to: pixels.count, by: 4) { pixels[index] = 255 } }
        let base = CGAffineTransform(a: drawing.scale, b: 0, c: 0, d: -drawing.scale, tx: 0, ty: CGFloat(height))
        var mask: LoomPictureDrawing.Mask?, cut: Cut?
        for step in drawing.steps {
            if step.mask != mask {
                mask = step.mask
                cut = mask.flatMap { Self.cut($0, base: base, width: width, height: height, grid: grid) }
            }
            if mask == nil || cut != nil { draw(step, transform: step.transform.concatenating(base), cut: cut, grid: grid) }
        }
    }

    mutating func paint(_ content: LoomPictureDrawing.Content, transform: CGAffineTransform, clip: Clip, grid: (LoomPixelImage) -> LoomPixelGrid?) {
        draw(.init(content: content, blend: .normal, opacity: 1, transform: transform, mask: nil), transform: transform, cut: nil, clip: clip, grid: grid)
    }

    var grid: LoomPixelGrid {
        LoomPixelGrid(width: width, height: height, bytesPerRow: bytesPerRow, pixels: pixels)
    }

    consuming func adjusted(_ adjust: (inout [UInt8], Int, Int, Int) -> Void) -> LoomPixelGrid {
        adjust(&pixels, width, height, bytesPerRow)
        return grid
    }

    static func premultiplied(_ color: SIMD4<Float>) -> SIMD4<Float> {
        SIMD4(color.x * color.w, color.y * color.w, color.z * color.w, color.w)
    }

    private static func parts(_ color: LoomColor?) -> SIMD4<Float> {
        guard let parts = color?.components, let first = parts.first, let alpha = parts.last, parts.count > 1 else { return SIMD4(0, 0, 0, 1) }
        return parts.count == 4 ? SIMD4(Float(parts[2]), Float(parts[1]), Float(first), Float(alpha)) : SIMD4(Float(first), Float(first), Float(first), Float(alpha))
    }

    private static func cut(_ mask: LoomPictureDrawing.Mask, base: CGAffineTransform, width: Int, height: Int, grid: (LoomPixelImage) -> LoomPixelGrid?) -> Cut? {
        let transform = mask.transform.concatenating(base)
        guard let area = LoomShapeCoverage(.rect(mask.rect), transform: transform), let visible = area.visible(in: width, height), let grid = grid(mask.image),
              let sampler = LoomPixelSampler(grid, in: mask.rect, quality: mask.quality, place: transform.inverted(), visible: visible) else { return nil }
        return Cut(area: area, sampler: sampler)
    }

    private mutating func draw(_ step: LoomPictureDrawing.Step, transform: CGAffineTransform, cut: Cut?, clip: Clip? = nil, grid: (LoomPixelImage) -> LoomPixelGrid?) {
        let shape: LoomShapeCoverage.Shape?, source: Source?
        switch step.content {
        case let .clear(rect):
            (shape, source) = (.rect(rect), nil)
        case let .fill(color, rect):
            (shape, source) = (.rect(rect), .color(Self.premultiplied(Self.parts(color))))
        case let .ellipse(color, rect):
            (shape, source) = (.ellipse(rect), .color(Self.premultiplied(Self.parts(color))))
        case let .image(image, rect, quality):
            guard let visible = LoomShapeCoverage(.rect(rect), transform: transform)?.visible(in: width, height), let grid = grid(image),
                  let sampler = LoomPixelSampler(grid, in: rect, quality: quality, place: transform.inverted(), visible: visible) else { return }
            (shape, source) = (.rect(rect), .picture(sampler))
        case let .gradient(colors, start, end):
            guard transform.a * transform.d - transform.b * transform.c != 0,
                  let ramp = LoomLinearRamp(colors.map(Self.parts), from: start, to: end, place: transform.inverted()) else { return }
            (shape, source) = (nil, .ramp(ramp))
        }
        let area = shape.flatMap { LoomShapeCoverage($0, transform: transform) }
        guard shape == nil || area != nil else { return }
        let columns = (area?.columns(in: width) ?? 0 ..< width).clamped(to: clip?.columns ?? 0 ..< width), opacity = Float(max(0, min(1, step.opacity)))
        guard !columns.isEmpty else { return }
        let clears = source == nil
        var row = area?.row(over: columns), cutRow = cut?.area.row(over: columns)
        var coverage = [Float](repeating: 1, count: columns.count), colors = [SIMD4<Float>](repeating: .zero, count: columns.count)
        let replaces = step.blend == .copy && !isOpaque
        var plain: SIMD4<UInt8>?, copied: LoomPixelSampler?
        switch source {
        case nil: plain = levels(.zero)
        case let .color(color)?:
            let color = color * opacity
            for index in colors.indices { colors[index] = color }
            if step.blend == .copy || step.blend == .normal && color.w == 1 { plain = levels(color * 255) }
        case let .picture(sampler)? where sampler.isCopied && opacity == 1 && (step.blend == .normal || replaces): copied = sampler
        default: break
        }
        for y in (area?.rows(in: height) ?? 0 ..< height).clamped(to: clip?.rows ?? 0 ..< height) {
            if let area, row != nil { area.fill(&row!, columns: columns, y: y) }
            if let cut, cutRow != nil {
                cut.area.fill(&cutRow!, columns: columns, y: y)
                for (index, x) in columns.enumerated() { coverage[index] = (row?.values[index] ?? 1) * (cutRow!.values[index] * cut.sampler.color(x: x, y: y).w) }
            } else if let row {
                coverage = row.values
            }
            if let clip {
                if clip.isCrisp { for index in coverage.indices { coverage[index] = Clip.crisp(coverage[index]) } }
                if let mask = clip.mask { for (index, x) in columns.enumerated() { coverage[index] *= mask[y * width + x] } }
            }
            let start = y * bytesPerRow + columns.lowerBound * 4
            if let plain {
                for index in coverage.indices {
                    if coverage[index] == 1 {
                        put(plain, at: start + index * 4)
                    } else if coverage[index] > 0 {
                        blend(clears ? nil : colors[index], step.blend, coverage: coverage[index], at: start + index * 4)
                    }
                }
                continue
            }
            if let copied {
                for (index, x) in columns.enumerated() where coverage[index] > 0 {
                    let bytes = copied.bytes(x: x, y: y)
                    if coverage[index] == 1, replaces || bytes.w == 255 {
                        put(bytes, at: start + index * 4)
                    } else {
                        blend(SIMD4<Float>(Float(bytes.x), Float(bytes.y), Float(bytes.z), Float(bytes.w)) / 255, step.blend, coverage: coverage[index], at: start + index * 4)
                    }
                }
                continue
            }
            switch source {
            case let .ramp(ramp)?:
                for (index, x) in columns.enumerated() where coverage[index] > 0 { colors[index] = ramp.color(x: x, y: y) * opacity }
            case let .picture(sampler)?:
                for (index, x) in columns.enumerated() where coverage[index] > 0 { colors[index] = sampler.color(x: x, y: y) * opacity }
            default: break
            }
            for index in coverage.indices where coverage[index] > 0 {
                blend(colors[index], step.blend, coverage: coverage[index], at: start + index * 4)
            }
        }
    }

    private func levels(_ color: SIMD4<Float>) -> SIMD4<UInt8> {
        SIMD4(LoomPixelGrid.level(color.x), LoomPixelGrid.level(color.y), LoomPixelGrid.level(color.z), isOpaque ? 255 : LoomPixelGrid.level(color.w))
    }

    @inline(__always)
    private mutating func put(_ color: SIMD4<UInt8>, at start: Int) {
        pixels[start] = color.x
        pixels[start + 1] = color.y
        pixels[start + 2] = color.z
        pixels[start + 3] = color.w
    }

    @inline(__always)
    private mutating func blend(_ source: SIMD4<Float>?, _ mode: LoomPictureDrawing.Blend, coverage: Float, at start: Int) {
        let under = SIMD4(Float(pixels[start]), Float(pixels[start + 1]), Float(pixels[start + 2]), Float(pixels[start + 3])) / 255
        var result = SIMD4<Float>.zero
        if let source {
            switch mode {
            case .normal: result = source + under * (1 - source.w)
            case .copy: result = source
            case .softLight: result = Self.softLight(source, over: under)
            case .sourceIn: result = source * under.w
            case .destinationIn: result = under * source.w
            }
        }
        put(levels((coverage < 1 ? under * (1 - coverage) + result * coverage : result) * 255), at: start)
    }

    private static func softLight(_ source: SIMD4<Float>, over under: SIMD4<Float>) -> SIMD4<Float> {
        guard source.w > 0, under.w > 0 else { return source + under * (1 - source.w) }
        var result = source * (1 - under.w) + under * (1 - source.w)
        for channel in 0 ..< 3 {
            let top = source[channel] / source.w, below = under[channel] / under.w
            let value = below + (2 * top - 1) * below * (1 - below)
            result[channel] += value * source.w * under.w
        }
        result.w = source.w + under.w * (1 - source.w)
        return result
    }
}
