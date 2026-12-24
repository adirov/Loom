#if LOOM_PORTABLE
import Foundation
import LoomCore

public struct LoomPlacedText {
    public let layout: LoomHostTextLayout
    public let origin: CGPoint
}

public protocol LoomTextPictureBackend: LoomPictureBackend {
    func image(of texts: [LoomPlacedText], width: Int, height: Int, scale: CGFloat) -> LoomPixelImage?
}

final class LoomTextCanvas {
    private static let key = "LoomTextCanvas"
    private(set) var texts: [LoomPlacedText]? = []
    private let height: CGFloat?

    init(height: CGFloat?) { self.height = height }

    static var current: LoomTextCanvas? { Thread.current.threadDictionary[key] as? LoomTextCanvas }

    func record(_ draw: () -> Void) {
        let outer = Self.current
        Thread.current.threadDictionary[Self.key] = self
        defer { Thread.current.threadDictionary[Self.key] = outer }
        draw()
    }

    func add(_ layout: LoomHostTextLayout?, size: CGSize, at point: CGPoint) {
        guard let layout else { return texts = nil }
        texts?.append(LoomPlacedText(layout: layout, origin: CGPoint(x: point.x, y: height.map { $0 - point.y - size.height } ?? point.y)))
    }
}

extension LoomCoreTextBackend.Label {
    private static let unpainted: [NSAttributedString.Key] = [LoomTypesetter.spacerKey, .baselineOffset, .backgroundColor]

    private var paints: Bool {
        var paints = true
        storage.enumerateAttributes(in: NSRange(location: 0, length: length)) { fields, _, _ in
            if Self.unpainted.contains(where: { fields[$0] != nil }) || [.underlineStyle, .strikethroughStyle].contains(where: { fields[$0] as? Int ?? 0 > 1 }) { paints = false }
        }
        return paints
    }

    public func draw(at point: CGPoint) {
        guard length > 0, let canvas = LoomTextCanvas.current else { return }
        canvas.add(paints ? layout(width: .greatestFiniteMagnitude) : nil, size: size, at: point)
    }
}

public extension LoomRaster {
    static func text(size: CGSize, scale: CGFloat, space: LoomColorSpace? = nil, flipped: Bool = true, draw: () -> Void) -> LoomPixelImage? {
        let rect = CGRect(origin: .zero, size: size)
        guard let plan = LoomRasterPlan(rect, scale: scale, flipped: flipped) else { return nil }
        let canvas = LoomTextCanvas(height: flipped ? nil : CGFloat(plan.height) / scale)
        canvas.record(draw)
        guard let texts = canvas.texts else { return nil }
        guard !texts.isEmpty else { return image(in: rect, scale: scale, flipped: flipped) { _ in } }
        return (LoomPictureBackends.current as? LoomTextPictureBackend)?.image(of: texts, width: plan.width, height: plan.height, scale: scale)
    }
}
#endif
