import Foundation
import LoomCore

extension TextEditorTypesetterLayout {
    var containerSize: CGSize { CGSize(width: width > 0 ? min(used.width, width) : used.width, height: used.height) }

    func drawing(in area: CGRect, scale: CGFloat, size: CGSize? = nil) -> LoomHostTextLayout? {
        var lines: [LoomShapedLine] = [], origins: [CGPoint] = [], fills: [(rect: CGRect, color: LoomColor)] = []
        var height: CGFloat = 0
        drawn(in: area) { line, start, top in
            let baseline = line.frame.rect.minY + top + line.frame.baseline
            height = max(height, line.frame.used.height)
            for piece in line.pieces {
                lines.append(piece.line)
                origins.append(CGPoint(x: piece.x, y: baseline))
            }
            let visible = NSRange(location: start + line.visible.location, length: line.visible.length)
            for underline in underlines.runs {
                let part = NSIntersectionRange(underline.range, visible)
                guard part.length > 0 else { continue }
                text.enumerateAttributes(in: part, options: []) { fields, range, _ in
                    guard let extent = line.extent(of: NSRange(location: range.location - start, length: range.length)) else { return }
                    let font = LoomFont.attribute(fields[.font]) ?? .systemFont(ofSize: 12)
                    let band = underline.value.band(font, scale: scale)
                    fills.append((CGRect(x: extent.minX, y: baseline + band.offset, width: extent.maxX - extent.minX, height: band.height),
                                  LoomTypesetter.color(fields[.foregroundColor]) ?? .black))
                }
            }
        }
        guard !lines.isEmpty else { return nil }
        return LoomHostTextLayout(lines: lines, origins: origins, size: size ?? CGSize(width: used.maxX, height: used.maxY), lineHeight: height, string: text.string,
                                  paletteIdentity: 0, supported: true, fills: fills)?.withFixedColors()
    }
}

extension TextEditorUnderline {
    func band(_ font: LoomFont, scale: CGFloat) -> (offset: CGFloat, height: CGFloat) {
        let thickness = font.underlineThickness, isThick = self == .clause
        let top = -font.underlinePosition - thickness * (isThick ? 1.75 : 1.5)
        return ((top * scale + 1 / 3).rounded(.down) / scale, (thickness * (isThick ? 2 : 1) * scale).rounded(.up) / scale)
    }
}
