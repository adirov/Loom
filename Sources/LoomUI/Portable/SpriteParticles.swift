import Foundation
import LoomCore

struct SpriteParticles {
    let image: String
    let foreground: ColorRef?
    let options: Value
    private let fields: LoomRecord?

    init(_ options: Value, image: String, foreground: ColorRef?) {
        if case let .record(record) = options { fields = record } else { fields = nil }
        self.options = options
        self.image = image
        self.foreground = foreground
    }

    static func isFile(_ name: String) -> Bool { name.hasSuffix(".sks") }

    var isFile: Bool { Self.isFile(image) }
    var texture: String { fields?["image"]?.text ?? image }
    var textureSize: CGFloat { number("size", 8) }
    var isAdditive: Bool { LoomParticles.isAdditive(options) }
    var tint: ColorRef? { fields?["color"].flatMap { ColorRef($0) } ?? foreground }
    var ramp: [ColorRef?] { (fields?["colors"]?.asList ?? []).map { ColorRef($0) } }
    var shownColors: [ColorRef?] {
        guard !isFile else { return [] }
        let ramp = ramp
        return ramp.isEmpty ? [tint] : ramp
    }

    var place: SpritePlace { SpritePlace(x: number("x", 0.5), y: number("y", 0.5)) }
    var emission: LoomParticleCell { LoomParticleCell(options, image: image) }
    var spread: CGSize { CGSize(width: number("rangeX", 0), height: number("rangeY", 0)) }
    var count: Int { Int(max(0, min(number("count", 0), 1_000_000))) }
    var scales: SpriteTrack? { track("scales") }
    var alphas: SpriteTrack? { track("alphas") }

    func times(_ count: Int) -> [Double] { SpriteTrack.times(list("times"), count: count) }

    private func track(_ key: String) -> SpriteTrack? {
        let values = list(key)
        return values.isEmpty ? nil : SpriteTrack(values: values, times: times(values.count))
    }

    private func number(_ key: String, _ fallback: CGFloat) -> CGFloat { fields?[key]?.asCoordinate ?? fallback }

    private func list(_ key: String) -> [Double] {
        guard case let .list(items)? = fields?[key] else { return [] }
        return items.map { $0.asDouble ?? 0 }
    }
}

struct SpriteTrack: Equatable {
    let values: [Double]
    let times: [Double]

    static func times(_ given: [Double], count: Int) -> [Double] {
        given.count == count ? given : LoomParticles.evenTimes(count: count)
    }
}

struct SpritePlace: Equatable {
    var x: CGFloat = 0.5
    var y: CGFloat = 0.5

    func position(in size: CGSize) -> CGPoint { CGPoint(x: size.width * x, y: size.height * (1 - y)) }
}

struct SpriteLimit {
    static let restricted: Float = 1000

    let particles: Float

    func birthRate(_ rate: CGFloat, lifetime: CGFloat) -> CGFloat {
        rate * LoomParticles.rateScale(live: rate * max(lifetime, 0.01), limit: CGFloat(particles))
    }

    func count(_ count: Int) -> Int {
        guard particles < Self.restricted else { return count }
        let most = Int(particles) * 100
        return count == 0 || count > most ? most : count
    }
}

struct SpriteLook: Equatable {
    let options: Value
    let image: String
    let isDark: Bool
    let colors: [[CGFloat]]
}
