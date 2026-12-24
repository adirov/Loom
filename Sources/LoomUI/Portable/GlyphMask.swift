import Foundation
import LoomGeometry
import LoomCore

public struct LoomGlyphMask: Equatable {
    public let text: String
    public let scale: CGFloat
    public let width: Int
    public let height: Int
    public let bytes: [UInt8]
    public let rect: CGRect

    struct Key: Hashable {
        let text: String
        let font: LoomFont
        let scale: CGFloat
    }

    private static let lock = NSLock()
    private static var cache: [Key: LoomGlyphMask] = [:]
    private static let cacheLimit = 64

    public static func make(_ text: String, font: Value, scale: CGFloat) -> LoomGlyphMask? {
        make(text, font: LoomTextMeasure.font(font), scale: scale)
    }

    public static func make(_ text: String, font: LoomFont, scale: CGFloat) -> LoomGlyphMask? {
        guard !text.isEmpty, scale > 0, scale.isFinite else { return nil }
        let key = Key(text: text, font: font, scale: scale)
        lock.lock()
        let cached = cache[key]
        lock.unlock()
        if let cached { return cached }
        guard let made = render(text, font: font, scale: scale) else { return nil }
        lock.lock()
        if cache.count >= cacheLimit { cache.removeAll(keepingCapacity: true) }
        cache[key] = made
        lock.unlock()
        return made
    }
}
