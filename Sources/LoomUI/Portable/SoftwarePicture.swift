import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

extension [UInt8] {
    package subscript(pixel start: Int) -> SIMD4<UInt8> {
        @inline(__always) get {
            precondition(start >= 0 && start < count - 3)
            return SIMD4(self[start], self[start &+ 1], self[start &+ 2], self[start &+ 3])
        }
        @inline(__always) set {
            precondition(start >= 0 && start < count - 3)
            self[start] = newValue.x
            self[start &+ 1] = newValue.y
            self[start &+ 2] = newValue.z
            self[start &+ 3] = newValue.w
        }
    }
}

struct LoomPixelGrid {
    let width: Int
    let height: Int
    let bytesPerRow: Int
    let pixels: [UInt8]

    var holdsItsRows: Bool { LoomBitmapPlan.holds(pixels.count, width: width, height: height, bytesPerRow: bytesPerRow) }

    @inline(__always)
    func bytes(_ x: Int, _ y: Int) -> SIMD4<UInt8> {
        pixels[pixel: max(0, min(height - 1, y)) * bytesPerRow + max(0, min(width - 1, x)) * 4]
    }

    func pixel(_ x: Int, _ y: Int) -> SIMD4<Float> { Self.color(bytes(x, y)) }

    @inline(__always)
    static func color(_ bytes: SIMD4<UInt8>) -> SIMD4<Float> { SIMD4<Float>(SIMD4<Int32>(truncatingIfNeeded: bytes)) / 255 }

    func smooth(_ x: Double, _ y: Double) -> SIMD4<Float> { mixed(LoomPixelSpot(x), LoomPixelSpot(y)) }

    @inline(__always)
    func mixed(_ x: LoomPixelSpot, _ y: LoomPixelSpot) -> SIMD4<Float> {
        func line(_ row: Int) -> SIMD4<Float> { x.blend == 0 ? pixel(x.first, row) : pixel(x.first, row) * (1 - x.blend) + pixel(x.first + 1, row) * x.blend }
        return y.blend == 0 ? line(y.first) : line(y.first) * (1 - y.blend) + line(y.first + 1) * y.blend
    }

    @inline(__always)
    static func levels(_ color: SIMD4<Float>) -> SIMD4<UInt8> {
        let below = SIMD4(repeating: 255).replacing(with: color, where: color .< 255), inside = SIMD4<Float>.zero.replacing(with: below, where: below .>= 0)
        let whole: Float = 12_582_912, near = inside + whole
        let level = near + SIMD4<Float>.zero.replacing(with: SIMD4(repeating: 1), where: inside - (near - whole) .>= 0.5)
        return SIMD4<UInt8>(truncatingIfNeeded: SIMD4(level.x.bitPattern, level.y.bitPattern, level.z.bitPattern, level.w.bitPattern))
    }
}

struct LoomPixelSpot {
    private static let blends: [Float] = [0, 0.0625, 0.125, 0.25, 0.5, 0.75, 0.875, 0.9375, 1]

    let first: Int
    let blend: Float

    init(_ at: Double) {
        let at = max(-1e9, min(1e9, at)) - 0.5, whole = Int(at)
        first = Double(whole) > at ? whole - 1 : whole
        let place = (at - Double(first)) * 8, step = Int(place)
        blend = Self.blends[place - Double(step) < 0.5 ? step : step + 1]
    }

    init(whole: Int) { (first, blend) = (whole, 0) }
}

final class LoomPathArea: LoomPathSink {
    private var numbers: [Double] = []
    private var count = 0
    private var start = CGPoint.zero
    private var last = CGPoint.zero
    private let place: CGAffineTransform
    var evenOdd = false

    #if LOOM_PORTABLE
    init(_ path: LoomShapePath) {
        place = .identity
        for element in path.elements {
            switch element {
            case let .move(point): pathMove(point)
            case let .line(point): pathLine(point)
            case let .curve(first, second, end): pathCurve(end, control1: first, control2: second)
            case .close: pathClose()
            }
        }
    }
    #endif

    init?(_ data: String, box: CGSize, in rect: CGRect) {
        guard box.width > 0, box.height > 0 else { return nil }
        place = CGAffineTransform(a: rect.width / box.width, b: 0, c: 0, d: -(rect.height / box.height), tx: rect.minX, ty: rect.maxY)
        guard LoomPathData.parse(data, into: self) else { return nil }
    }

    fileprivate var program: [Double] { [evenOdd ? 1 : 0, Double(count)] + numbers }

    private(set) lazy var bounds: CGRect = {
        let program = program
        var box = [Double](repeating: 0, count: 4)
        guard loom_pixels_bounds(program, program.count, &box, box.count) == LOOM_BRIDGE_DONE else { return .null }
        return CGRect(x: box[0], y: box[1], width: box[2], height: box[3])
    }()

    private func add(_ kind: Double) {
        count += 1
        numbers.append(kind)
    }

    private func add(_ point: CGPoint) {
        last = point.applying(place)
        numbers.append(Double(last.x))
        numbers.append(Double(last.y))
    }

    func pathMove(_ point: CGPoint) {
        add(0)
        add(point)
        start = last
    }

    func pathLine(_ point: CGPoint) {
        add(1)
        add(point)
    }

    func pathCurve(_ point: CGPoint, control1: CGPoint, control2: CGPoint) {
        add(2)
        for point in [control1, control2, point] { add(point) }
    }

    func pathQuad(_ point: CGPoint, control: CGPoint) {
        let from = last.applying(place.inverted())
        pathCurve(point, control1: CGPoint(x: (from.x + control.x * 2) / 3, y: (from.y + control.y * 2) / 3), control2: CGPoint(x: (point.x + control.x * 2) / 3, y: (point.y + control.y * 2) / 3))
    }

    func pathClose() {
        add(3)
        last = start
    }
}

struct LoomShapeCoverage {
    enum Shape {
        case rect(CGRect)
        case ellipse(CGRect)
        case roundedRect(CGRect, CGFloat)
        case path(LoomPathArea)

        var bounds: CGRect {
            switch self {
            case let .rect(rect), let .ellipse(rect), let .roundedRect(rect, _): return rect
            case let .path(area): return area.bounds
            }
        }
    }

    private let shape: Shape
    private let transform: CGAffineTransform
    private let frame: CGRect

    init?(_ shape: Shape, transform: CGAffineTransform) {
        let bounds = shape.bounds, determinant = transform.a * transform.d - transform.b * transform.c
        guard bounds.width > 0, bounds.height > 0, determinant != 0, determinant.isFinite else { return nil }
        (self.shape, self.transform, frame) = (shape, transform, bounds.applying(transform))
        guard LoomRuntimeLimits.isSane(frame) else { return nil }
    }

    func visible(in width: Int, _ height: Int) -> CGRect? {
        let left = max(0, min(CGFloat(width), frame.minX.rounded(.down))), top = max(0, min(CGFloat(height), frame.minY.rounded(.down)))
        let right = max(left, min(CGFloat(width), frame.maxX.rounded(.up))), bottom = max(top, min(CGFloat(height), frame.maxY.rounded(.up)))
        return right > left && bottom > top ? CGRect(x: left, y: top, width: right - left, height: bottom - top) : nil
    }

    static func joined(_ areas: [LoomShapeCoverage], evenOdd: Bool, width: Int, height: Int, isCrisp: Bool = false, within mask: [Float]? = nil) -> [Float] {
        var program = LoomPixelProgram([Double(width), Double(height), evenOdd ? 1 : 0, isCrisp ? 1 : 0]), values = [Float](repeating: 0, count: width * height)
        for area in areas {
            program.add(area.transform)
            program.add(area.shape, area.transform)
        }
        let mask = mask ?? []
        return loom_pixels_coverage(program.numbers, program.numbers.count, mask, mask.count, &values, values.count) == LOOM_BRIDGE_DONE ? values : values.map { _ in 0 }
    }
}

struct LoomPixelProgram {
    private static let blends: [LoomPictureDrawing.Blend] = [.normal, .copy, .softLight, .sourceIn, .destinationIn, .destinationOut, .difference]
    private static let qualities: [LoomPictureDrawing.Quality] = [.high, .none, .low, .medium]

    private(set) var numbers: [Double]
    private(set) var images: [(image: LoomPixelImage, grid: LoomPixelGrid)] = []
    private var masks: [LoomPictureDrawing.Mask] = []
    private var isHidden = false

    init(_ numbers: [Double] = []) { self.numbers = numbers }

    func holdsAnotherImage(than step: LoomPictureDrawing.Step) -> Bool {
        guard !images.isEmpty else { return false }
        func missing(_ image: LoomPixelImage) -> Bool { !images.contains { $0.image == image } }
        if case let .image(image, _, _) = step.content, missing(image) { return true }
        for case let .image(image, _) in step.masks.lazy.map(\.shape) where missing(image) { return true }
        return false
    }

    mutating func add(_ step: LoomPictureDrawing.Step, _ transform: CGAffineTransform, base: CGAffineTransform, width: Int, height: Int, grid: (LoomPixelImage) -> LoomPixelGrid?) {
        if step.masks != masks {
            masks = step.masks
            let start = numbers.count
            numbers += [1, Double(masks.count)]
            isHidden = !masks.allSatisfy { add($0, $0.transform.concatenating(base), width: width, height: height, grid: grid) }
            if isHidden { numbers.removeSubrange(start...) }
        }
        guard !isHidden else { return }
        let start = numbers.count
        add(0, CGFloat(Self.blends.firstIndex(of: step.blend) ?? 0), step.opacity)
        switch step.content {
        case let .clear(rect):
            numbers.append(0)
            add(transform)
            add(.rect(rect), transform)
        case let .fill(color, rect), let .ellipse(color, rect):
            numbers.append(1)
            add(color)
            add(transform)
            if case .ellipse = step.content { add(.ellipse(rect), transform) }
            else { add(.rect(rect), transform) }
        case let .ellipseStroke(color, rect, width):
            let hasHole = min(rect.width, rect.height) > width
            numbers.append(2)
            add(color)
            numbers.append(hasHole ? 1 : 0)
            add(transform)
            add(.ellipse(width > 0 ? rect.insetBy(dx: width / -2, dy: width / -2) : .zero), transform)
            if hasHole { add(.ellipse(rect.insetBy(dx: width / 2, dy: width / 2)), transform) }
        case let .image(image, rect, quality):
            numbers.append(3)
            if !add(image, in: rect, quality, transform, width: width, height: height, grid: grid) { numbers.removeSubrange(start...) }
        case let .gradient(colors, locations, from, to):
            numbers.append(4)
            add(transform)
            add(from.x, from.y, to.x, to.y, CGFloat(colors.count))
            colors.forEach { add($0) }
            add(CGFloat(locations?.count ?? 0))
            locations?.forEach { add($0) }
        case .line: numbers.removeSubrange(start...)
        }
    }

    private mutating func add(_ mask: LoomPictureDrawing.Mask, _ transform: CGAffineTransform, width: Int, height: Int, grid: (LoomPixelImage) -> LoomPixelGrid?) -> Bool {
        let shape: LoomShapeCoverage.Shape
        switch mask.shape {
        case let .image(image, quality):
            numbers.append(1)
            return add(image, in: mask.rect, quality, transform, width: width, height: height, grid: grid)
        case let .roundedRect(radius): shape = .roundedRect(mask.rect, radius)
        case let .path(data, box):
            guard let area = LoomPathArea(data, box: box, in: mask.rect) else { return false }
            shape = .path(area)
        }
        numbers.append(0)
        add(transform)
        add(shape, transform)
        return true
    }

    private mutating func add(_ image: LoomPixelImage, in rect: CGRect, _ quality: LoomPictureDrawing.Quality, _ transform: CGAffineTransform, width: Int, height: Int, grid: (LoomPixelImage) -> LoomPixelGrid?) -> Bool {
        guard let visible = LoomShapeCoverage(.rect(rect), transform: transform)?.visible(in: width, height) else { return false }
        if !images.contains(where: { $0.image == image }) {
            guard let grid = grid(image), grid.holdsItsRows else { return false }
            images.append((image, grid))
        }
        add(transform)
        add(bounds: rect)
        add(frame: rect.applying(transform))
        numbers.append(Double(Self.qualities.firstIndex(of: quality) ?? 0))
        add(frame: visible.applying(transform.inverted()))
        numbers.append(Double(images.firstIndex { $0.image == image } ?? 0))
        return true
    }

    fileprivate mutating func add(_ transform: CGAffineTransform) {
        for place in [transform, transform.inverted()] { add(place.a, place.b, place.c, place.d, place.tx, place.ty) }
    }

    fileprivate mutating func add(_ shape: LoomShapeCoverage.Shape, _ transform: CGAffineTransform) {
        switch shape {
        case .rect: numbers.append(0)
        case .ellipse: numbers.append(1)
        case let .roundedRect(_, radius): add(2, radius)
        case let .path(area):
            numbers.append(3)
            return numbers += area.program
        }
        add(bounds: shape.bounds)
        add(frame: shape.bounds.applying(transform))
    }

    private mutating func add(bounds rect: CGRect) {
        add(rect.minX, rect.minY, rect.maxX, rect.maxY, rect.midX, rect.midY, rect.width, rect.height)
    }

    private mutating func add(frame rect: CGRect) { add(rect.minX, rect.minY, rect.maxX, rect.maxY) }

    @inline(__always)
    private mutating func add(_ values: CGFloat...) {
        for value in values { numbers.append(Double(value)) }
    }

    private mutating func add(_ color: LoomColor?) {
        guard let parts = color?.components, let first = parts.first, let alpha = parts.last, parts.count > 1 else { return add(0, 0, 0, 1) }
        if parts.count == 4 { add(parts[2], parts[1], first, alpha) } else { add(first, first, first, alpha) }
    }
}

private extension LoomPictureDrawing.Step {
    func withPicture(_ transform: CGAffineTransform) -> Self? {
        guard case let .line(label, rect) = content else { return self }
        return label.centeredPicture(size: rect.size, scale: hypot(transform.a, transform.b)).map {
            Self(content: .image($0, rect, .automatic), blend: blend, opacity: opacity, transform: self.transform, masks: masks)
        }
    }
}

struct LoomSoftwarePicture {
    struct Clip {
        let columns: Range<Int>
        let rows: Range<Int>
        let mask: [Float]?
        let isCrisp: Bool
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
        let whole = Clip(columns: 0 ..< width, rows: 0 ..< height, mask: nil, isCrisp: false)
        var program = LoomPixelProgram()
        for step in drawing.steps {
            let transform = step.transform.concatenating(base)
            guard let step = step.withPicture(transform) else { continue }
            if program.holdsAnotherImage(than: step) {
                guard draw(program, in: whole) else { return nil }
                program = LoomPixelProgram()
            }
            program.add(step, transform, base: base, width: width, height: height, grid: grid)
        }
        guard draw(program, in: whole) else { return nil }
    }

    @discardableResult
    mutating func paint(_ content: LoomPictureDrawing.Content, blend: LoomPictureDrawing.Blend, transform: CGAffineTransform, clip: Clip, grid: (LoomPixelImage) -> LoomPixelGrid?) -> Bool {
        let step = LoomPictureDrawing.Step(content: content, blend: blend, opacity: 1, transform: transform, masks: [])
        guard let step = step.withPicture(transform) else { return true }
        var program = LoomPixelProgram()
        program.add(step, transform, base: .identity, width: width, height: height, grid: grid)
        return draw(program, in: clip)
    }

    private mutating func draw(_ program: LoomPixelProgram, in clip: Clip) -> Bool {
        guard !program.numbers.isEmpty else { return true }
        let images = program.images.map(\.grid), columns = clip.columns, rows = clip.rows, mask = clip.mask ?? []
        var numbers: [Double] = []
        numbers.reserveCapacity(10 + images.count * 4 + program.numbers.count)
        func add(_ sizes: Int...) { for size in sizes { numbers.append(Double(size)) } }
        add(width, height, bytesPerRow, isOpaque ? 1 : 0, columns.lowerBound, columns.upperBound, rows.lowerBound, rows.upperBound, clip.isCrisp ? 1 : 0, images.count)
        for image in images { add(image.width, image.height, image.bytesPerRow, image.pixels.count) }
        numbers += program.numbers
        let bytes = images.count == 1 ? images[0].pixels : images.reduce(into: []) { $0 += $1.pixels }
        return loom_pixels_draw(numbers, numbers.count, bytes, bytes.count, mask, mask.count, &pixels, pixels.count) == LOOM_BRIDGE_DONE
    }

    var grid: LoomPixelGrid { LoomPixelGrid(width: width, height: height, bytesPerRow: bytesPerRow, pixels: pixels) }

    consuming func adjusted(_ adjust: (inout [UInt8], Int, Int, Int) -> Void) -> LoomPixelGrid {
        adjust(&pixels, width, height, bytesPerRow)
        return grid
    }
}
