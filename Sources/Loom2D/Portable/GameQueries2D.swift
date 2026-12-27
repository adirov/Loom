import LoomGame

extension P2World {
    public func castBox(halfSize: V2, radius: Float = 0, from: V2, translation d: V2, ignore: Int32, category: UInt32, mask: UInt32, oneWay: Bool) -> LoomCastHit? {
        castBox(halfSize: halfSize, radius: radius, from: from, translation: d, ignore: ignore, category: category, mask: mask, oneWay: oneWay, ignoringSeparatingInitialHits: false)
    }

    func castBox(halfSize: V2, radius: Float = 0, from: V2, translation d: V2, ignore: Int32, category: UInt32, mask: UInt32, oneWay: Bool, ignoringSeparatingInitialHits: Bool) -> LoomCastHit? {
        commands.add(.boxCast)
        commands.add(flags: oneWay, ignoringSeparatingInitialHits)
        commands.add(halfSize)
        commands.add(radius)
        commands.add(from)
        commands.add(d)
        commands.add(ignore)
        commands.append(category)
        commands.append(mask)
        ask(8)
        let at = Self.start
        guard answer[at] != 0 else { return nil }
        return LoomCastHit(fraction: answer.number(at + 3), normal: answer.vector(at + 4), body: answer.id(at + 1),
                           velocity: answer.vector(at + 6), oneWay: answer[at + 2] != 0)
    }
}

struct P2PlatformerWorld: LoomPlatformerWorld {
    unowned let world: P2World
    let body: Int32
    let category: UInt32
    let mask: UInt32

    func cast(halfSize: SIMD2<Float>, from: SIMD2<Float>, by: SIMD2<Float>, oneWay: Bool) -> LoomCastHit? {
        world.castBox(halfSize: halfSize, from: from, translation: by, ignore: body, category: category, mask: mask, oneWay: oneWay, ignoringSeparatingInitialHits: true)
    }
}
