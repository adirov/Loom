#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

final class LoomBitmapContext: LoomDrawingContext {
    private struct State {
        var transform = CGAffineTransform.identity
        var color = LoomColor(red: 0, green: 0, blue: 0, alpha: 1)
        var area: CGRect
        var mask: [Float]?
        var antialiases = true
    }

    private var picture: LoomSoftwarePicture
    private var state: State
    private var saved: [State] = []
    private var path: [(rect: CGRect, transform: CGAffineTransform)] = []
    private var allowsAntialiasing = true
    private var isWhole = true

    init?(width: Int, height: Int) {
        guard width > 0, height > 0, let picture = LoomSoftwarePicture(LoomPictureDrawing(size: CGSize(width: width, height: height)), packedRows: LoomPixelImage.packsBGRARows, grid: { _ in nil }) else { return nil }
        self.picture = picture
        state = State(area: CGRect(x: 0, y: 0, width: width, height: height))
    }

    private var flip: CGAffineTransform { CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: CGFloat(picture.height)) }
    private var device: CGAffineTransform { state.transform.concatenating(flip) }
    private var isCrisp: Bool { !(allowsAntialiasing && state.antialiases) }

    var boundingBoxOfClipPath: CGRect {
        state.area.isNull ? .null : state.area.applying(device.inverted())
    }

    func saveGState() { saved.append(state) }
    func restoreGState() { if let last = saved.popLast() { state = last } }
    func translateBy(x: CGFloat, y: CGFloat) { state.transform = state.transform.translatedBy(x: x, y: y) }
    func scaleBy(x: CGFloat, y: CGFloat) { state.transform = state.transform.scaledBy(x: x, y: y) }
    func concatenate(_ transform: CGAffineTransform) { state.transform = transform.concatenating(state.transform) }
    func setFillColor(_ color: LoomColor) { state.color = color }
    func setAllowsAntialiasing(_ allows: Bool) { allowsAntialiasing = allows }
    func setShouldAntialias(_ antialiases: Bool) { state.antialiases = antialiases }
    func setAllowsFontSmoothing(_ allows: Bool) {}
    func setShouldSmoothFonts(_ smooths: Bool) {}
    func addRect(_ rect: CGRect) { path.append((rect, device)) }
    func addRects(_ rects: [CGRect]) { rects.forEach(addRect) }

    func clip(to rect: CGRect) { clip([(rect, device)], snaps: isCrisp) }
    func clip(to rects: [CGRect]) { clip(rects.map { ($0, device) }) }
    func clip(using rule: LoomPathFillRule) { clip(path, evenOdd: rule == .evenOdd, snaps: isCrisp) }

    func fill(_ rect: CGRect) {
        path = []
        paint(.fill(state.color, rect), device)
    }

    func draw(_ text: LoomHostTextLayout?, at origin: CGPoint) {
        let device = device, scale = device.a, point = origin.applying(device)
        guard let text, scale > 0, device.d == scale, device.b == 0, device.c == 0,
              let image = (LoomPictureBackends.current as? LoomTextPictureBackend)?.image(
                  of: [LoomPlacedText(layout: text, origin: CGPoint(x: point.x / scale, y: point.y / scale))], width: picture.width, height: picture.height, scale: scale)
        else { return isWhole = false }
        paint(.image(image, CGRect(x: 0, y: 0, width: picture.width, height: picture.height), .none), flip)
    }

    private func paint(_ content: LoomPictureDrawing.Content, _ transform: CGAffineTransform) {
        guard state.area.width > 0, state.area.height > 0 else { return }
        let box = state.area.integral
        picture.paint(content, transform: transform, clip: .init(columns: Int(box.minX) ..< Int(box.maxX), rows: Int(box.minY) ..< Int(box.maxY), mask: state.mask, isCrisp: isCrisp)) { LoomPixelGrid($0) }
    }

    func makeImage() -> LoomPixelImage? { isWhole ? picture.grid.image : nil }

    private func clip(_ shapes: [(rect: CGRect, transform: CGAffineTransform)], evenOdd: Bool = false, snaps: Bool = false) {
        path = []
        let shapes = shapes.filter { !$0.rect.isNull }
        guard !shapes.isEmpty else { return }
        let frame = shapes.reduce(CGRect.null) { $0.union($1.rect.applying($1.transform)) }, first = shapes[0].transform
        state.area = state.area.intersection(snaps ? frame.integral : frame)
        guard state.area.width > 0, state.area.height > 0 else { return state.mask = nil }
        if shapes.count == 1, first.b == 0 && first.c == 0 || first.a == 0 && first.d == 0, state.area == state.area.integral { return }
        var mask = LoomShapeCoverage.joined(shapes.compactMap { LoomShapeCoverage(.rect($0.rect), transform: $0.transform) }, evenOdd: evenOdd, width: picture.width, height: picture.height)
        if isCrisp { mask = mask.map(LoomSoftwarePicture.Clip.crisp) }
        state.mask = state.mask.map { zip($0, mask).map { $0 * $1 } } ?? mask
    }
}
#endif
