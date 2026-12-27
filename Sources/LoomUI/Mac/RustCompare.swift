import AppKit
import ImageIO

enum LoomRustCompare {
    static let folder = ProcessInfo.processInfo.environment["TG_RUST_UI_COMPARE"]
    private static var kept: [String: Int] = [:]

    struct Piece {
        let layer: CALayer
        var origin = CGPoint.zero
        var opacity: Float = 1
    }

    struct Picture {
        let context: CGContext
        let width: Int
        let height: Int

        init?(_ pieces: [Piece], scale: CGFloat) {
            let size = pieces.first?.layer.bounds.size ?? .zero
            width = Int((size.width * scale).rounded())
            height = Int((size.height * scale).rounded())
            guard width > 0, height > 0, let space = CGColorSpace(name: CGColorSpace.sRGB),
                  let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
            context.translateBy(x: 0, y: CGFloat(height))
            context.scaleBy(x: scale, y: -scale)
            self.context = context
            for piece in pieces {
                let layer = piece.layer, opacity = layer.opacity
                layer.opacity = piece.opacity
                context.saveGState()
                context.translateBy(x: piece.origin.x, y: piece.origin.y)
                let kept = Picture.sort(layer)
                layer.render(in: context)
                for (parent, parts) in kept { parent.sublayers = parts }
                context.restoreGState()
                layer.opacity = opacity
            }
        }

        private static func sort(_ layer: CALayer) -> [(CALayer, [CALayer])] {
            guard let parts = layer.sublayers else { return [] }
            let inside = parts.flatMap(sort)
            guard zip(parts, parts.dropFirst()).contains(where: { $0.zPosition > $1.zPosition }) else { return inside }
            layer.sublayers = parts.enumerated().sorted { ($0.element.zPosition, $0.offset) < ($1.element.zPosition, $1.offset) }.map(\.element)
            return inside + [(layer, parts)]
        }

        var bytes: Data? { context.makeImage()?.dataProvider?.data as Data? }

        func write(_ path: String) {
            guard let image = context.makeImage(), let file = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL, "public.png" as CFString, 1, nil) else { return }
            CGImageDestinationAddImage(file, image, nil)
            CGImageDestinationFinalize(file)
        }
    }

    static func difference(_ swift: [Piece], _ rust: [Piece], scale: CGFloat, page: String, between: () -> Void) -> String? {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        let picture = folder == nil ? nil : Picture(swift, scale: scale)
        between()
        guard let folder, let first = picture, let second = Picture(rust, scale: scale) else { return nil }
        guard first.width == second.width, first.height == second.height else { return "sizes \(first.width)x\(first.height) and \(second.width)x\(second.height)" }
        guard let left = first.bytes, let right = second.bytes, left.count == right.count else { return nil }
        if left == right { return "" }
        var count = 0, largest = 0, last = -1, lastY = -1, minX = first.width, minY = first.height, maxX = 0, maxY = 0
        for y in 0 ..< first.height {
            let row = y * first.width * 4 ..< (y + 1) * first.width * 4
            let old = [UInt8](left[row]), new = [UInt8](right[row])
            guard old != new else { continue }
            minY = min(minY, y)
            maxY = y
            var at = 0
            while at < old.count {
                if old[at] != new[at] {
                    let distance = Int(max(old[at], new[at]) - min(old[at], new[at])), x = at / 4
                    if x != last || y != lastY { count += 1 }
                    (last, lastY) = (x, y)
                    if distance > largest { largest = distance }
                    if x < minX { minX = x }
                    if x > maxX { maxX = x }
                }
                at += 1
            }
        }
        guard count > 0 else { return "" }
        let number = kept[page, default: 0]
        kept[page] = number + 1
        let name = String(page.map { $0.isLetter || $0.isNumber || $0 == "." ? $0 : "-" }.prefix(80)) + ".\(number % 3)"
        first.write(folder + "/" + name + ".swift.png")
        second.write(folder + "/" + name + ".rust.png")
        return "\(count) of \(first.width * first.height) pixels, up to \(largest), box \(minX) \(minY) \(maxX - minX + 1) \(maxY - minY + 1), picture \(name)"
    }
}
