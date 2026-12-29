#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry

public final class LoomMenuShadowLayer: SimpleLayer {
    public static let inset = LoomMenuPlacement.shadowInset

    private struct Tile {
        var look: [CGFloat] = []
        var clear = 0
        var width = 1
        var height = 1
        var parts: [LoomPixelImage?] = []
    }

    private static let places = (0..<9).filter { $0 != 4 }.map { (row: $0 / 3, column: $0 % 3) }
    private static var last = Tile()
    private let radius: CGFloat
    private let strength: Float
    private let drop: CGFloat
    private var tile = Tile()

    public init(radius: CGFloat, opacity: Float, drop: CGFloat = 0) {
        (self.radius, strength, self.drop) = (radius, opacity, drop)
        super.init()
        for _ in Self.places { addSublayer(SimpleLayer()) }
        for part in sublayers ?? [] { part.edgeAntialiasingMask = [] }
    }

    public func update(roundedRect shape: CGRect, cornerRadius: CGFloat) {
        isHidden = shape.isEmpty
        guard !isHidden else { return }
        let scale = Self.screenScale, area = shape.insetBy(dx: -Self.inset, dy: -Self.inset), corner = LoomMenuPanelLayout.corner(cornerRadius, in: shape) * scale
        let kernel = LoomImageBlur.kernelSize(radius: Double(radius * scale)) ?? 1, reach = 3 * (kernel / 2) + Int((abs(drop) * scale).rounded(.up)) + 2
        let clear = max(0, Int(Self.inset * scale) - reach), longest = 2 * (Int(Self.inset * scale + corner) + reach) + 3
        func sides(_ length: CGFloat) -> (whole: Int, tile: Int) {
            let whole = LoomBitmapPlan.side(length + Self.inset * 2, scale: scale)
            return (whole, min(whole, longest))
        }
        let across = sides(shape.width), down = sides(shape.height)
        let size = CGSize(width: shape.width * scale - CGFloat(across.whole - across.tile), height: shape.height * scale - CGFloat(down.whole - down.tile))
        let look = [size.width, size.height, corner, scale, radius, CGFloat(strength), drop]
        if tile.look != look {
            if Self.last.look != look {
                Self.last = Tile(look: look, clear: clear, width: across.tile - 2 * clear, height: down.tile - 2 * clear)
                Self.last.parts = parts(of: Self.last, size, corner: corner, scale: scale, kernel: kernel)
            }
            tile = Self.last
            for (part, picture) in zip(sublayers ?? [], tile.parts) { part.contents = picture }
        }
        (contentsScale, frame) = (scale, area)
        layoutSublayers()
    }

    public override func layoutSublayers() {
        func stops(_ length: CGFloat, _ side: Int) -> [CGFloat] {
            let near = tile.clear + side / 2, end = LoomBitmapPlan.side(length, scale: contentsScale) - tile.clear, far = max(near, end - (side - 1) / 2)
            return [tile.clear, near, far, max(far, end)].map { CGFloat($0) / contentsScale }
        }
        let across = stops(bounds.width, tile.width), down = stops(bounds.height, tile.height)
        for (part, place) in zip(sublayers ?? [], Self.places) {
            part.frame = CGRect(x: across[place.column], y: down[place.row], width: across[place.column + 1] - across[place.column], height: down[place.row + 1] - down[place.row])
        }
    }

    private func parts(of tile: Tile, _ size: CGSize, corner: CGFloat, scale: CGFloat, kernel: Int) -> [LoomPixelImage?] {
        let width = tile.width, height = tile.height
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        LoomPixelEffect.shadow.draw(&pixels, width: width, height: height, rowBytes: width * 4,
                                    [size.width, size.height, Self.inset * scale - CGFloat(tile.clear), corner, drop * scale, CGFloat(strength), CGFloat(kernel)])
        let picture = LoomBitmap.image(pixels, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
        let columns = [0, width / 2, width / 2 + 1, width], rows = [0, height / 2, height / 2 + 1, height]
        return Self.places.map { place in
            picture?.cropping(to: CGRect(x: columns[place.column], y: rows[place.row], width: columns[place.column + 1] - columns[place.column], height: rows[place.row + 1] - rows[place.row]))
        }
    }
}
#endif
