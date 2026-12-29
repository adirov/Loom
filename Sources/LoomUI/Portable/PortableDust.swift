#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public final class LoomDustLayer: SimpleLayer {
    @_spi(LoomDesktop) public struct Word: Equatable {
        public let rect: CGRect
        public let births: Double
        public let seed: Int
        public let from: Double
        public internal(set) var until = Double.infinity
    }

    @_spi(LoomDesktop) public static var drawsSpecks: ((LoomDustLayer, Double, (CGRect, Double) -> Void) -> Void)?
    private static let limit = 6000.0
    private static let pictures = 30.0
    @_spi(LoomDesktop) public private(set) var words: [Word] = []
    private var isFilled = false
    private var made = 0
    private var asksFreeze = false
    private var speed: Float = 1
    private var timeOffset = 0.0
    private var beginTime = 0.0
    private var still: (step: Int, words: [Word], size: CGSize, scale: CGFloat, image: LoomPixelImage?)?

    private var localTime: Double { (LoomHostMotion.now() - beginTime) * Double(speed) + timeOffset }

    @_spi(LoomDesktop) public var isFrozen: Bool { speed == 0 }

    @_spi(LoomDesktop) public func time() -> Double {
        if let step = SpoilerDustPlan.freezeStep(frozen: asksFreeze || LoomPortableInput.shared.reducesMotion, currentlyFrozen: isFrozen, currentLocalTime: localTime, currentOffset: timeOffset) {
            switch step {
            case let .pause(speed, timeOffset):
                (self.speed, self.timeOffset) = (speed, timeOffset)
            case let .resetBeforeResume(pausedOffset, speed, timeOffset, beginTime):
                (self.speed, self.timeOffset, self.beginTime) = (speed, timeOffset, beginTime)
                self.beginTime = SpoilerDustPlan.resumedBeginTime(localTimeAfterReset: localTime, pausedOffset: pausedOffset)
            }
        }
        return localTime
    }

    func freeze(_ frozen: Bool) {
        guard asksFreeze != frozen else { return }
        asksFreeze = frozen
        _ = time()
        changed()
    }

    func update(_ rects: [CGRect], birthRate: Double) {
        let now = time(), rects = rects.filter { $0.width > 0 && $0.height > 0 }
        let area = rects.reduce(0) { $0 + Double($1.width * $1.height) }
        let density = area > 0 ? max(0, min(birthRate, Self.limit)) / area : 0
        let shown = words.filter { $0.until == .infinity }, next = density > 0 ? rects : []
        func stays(_ word: Word, _ rect: CGRect) -> Bool {
            let births = Double(rect.width * rect.height) * density
            return word.rect == rect && abs(word.births - births) <= births * 1e-3
        }
        let head = zip(shown, next).prefix { stays($0, $1) }.count
        let tail = zip(shown.dropFirst(head).reversed(), next.dropFirst(head).reversed()).prefix { stays($0, $1) }.count
        guard head + tail < max(shown.count, next.count) else { return }
        let isWhole = isFrozen || !isFilled
        let fading = isWhole ? [] : words.filter { $0.until < .infinity && $0.until > now - 1 } + shown[head ..< shown.count - tail].compactMap { word in
            guard (now * word.births).rounded(.down) > (max(word.from, now - 1) * word.births).rounded(.down) else { return nil }
            var word = word
            word.until = now
            return word
        }
        let fresh = next[head ..< next.count - tail].map { rect in
            made += 1
            return Word(rect: rect, births: Double(rect.width * rect.height) * density, seed: made, from: isWhole ? -.infinity : now)
        }
        words = fading + shown.prefix(head) + fresh + shown.suffix(tail)
        isFilled = isFilled || !next.isEmpty
        changed()
    }

    public override var picture: LoomPixelImage? {
        guard !words.isEmpty, let draws = Self.drawsSpecks, let pixels = LoomRuntimeLimits.bitmap(width: bounds.width, height: bounds.height, scale: contentsScale) else { return nil }
        let now = time(), step = Int((now * Self.pictures).rounded(.down))
        if let still, still.step == step, still.words == words, still.size == bounds.size, still.scale == contentsScale { return still.image }
        var drawing = LoomPictureDrawing(size: CGSize(width: pixels.width, height: pixels.height))
        draws(self, now) { [contentsScale] speck, alpha in
            drawing.fill(CGRect(x: speck.minX * contentsScale, y: CGFloat(pixels.height) - speck.maxY * contentsScale, width: speck.width * contentsScale, height: speck.height * contentsScale),
                         LoomColor(red: 1, green: 1, blue: 1, alpha: CGFloat(alpha)))
        }
        let image = drawing.image()
        still = (step: step, words: words, size: bounds.size, scale: contentsScale, image: image)
        return image
    }
}

public enum SpoilerDust {
    public static func make() -> LoomDustLayer {
        let layer = LoomDustLayer()
        layer.anchorPoint = .zero
        layer.masksToBounds = true
        return layer
    }

    public static func update(_ layer: LoomDustLayer, rect: CGRect, color: LoomColor) {
        let planned = SpoilerDustPlan.wordUpdate(for: rect)
        update(layer, rect: rect, color: color, wordRects: [planned.wordRect], birthRate: planned.birthRate)
    }

    public static func update(_ layer: LoomDustLayer, rect: CGRect, color: LoomColor, wordRects: [CGRect], birthRate: Float) {
        if layer.frame != rect { layer.frame = rect }
        if layer.contentsTint != color { layer.contentsTint = color }
        layer.update(wordRects, birthRate: Double(birthRate))
    }

    public static func freeze(_ layer: SimpleLayer, _ frozen: Bool) { (layer as? LoomDustLayer)?.freeze(frozen) }
}
#endif
