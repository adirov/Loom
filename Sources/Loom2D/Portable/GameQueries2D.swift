import LoomGame

extension P2World {
    public func castBox(halfSize: V2, radius: Float = 0, from: V2, translation d: V2, ignore: Int32, category: UInt32, mask: UInt32, oneWay: Bool) -> LoomCastHit? {
        castBox(halfSize: halfSize, radius: radius, from: from, translation: d, ignore: ignore, category: category, mask: mask, oneWay: oneWay, ignoringSeparatingInitialHits: false)
    }

    func castBox(halfSize: V2, radius: Float = 0, from: V2, translation d: V2, ignore: Int32, category: UInt32, mask: UInt32, oneWay: Bool, ignoringSeparatingInitialHits: Bool) -> LoomCastHit? {
        let answer = ask(.boxCast, 8) {
            $0.add(flags: oneWay, ignoringSeparatingInitialHits)
            $0.add(halfSize); $0.add(radius); $0.add(from); $0.add(d)
            $0.add(ignore); $0.append(category); $0.append(mask)
        }
        let at = Self.start
        guard answer[at] != 0 else { return nil }
        return LoomCastHit(fraction: answer.number(at + 3), normal: answer.vector(at + 4), body: answer.id(at + 1),
                           velocity: answer.vector(at + 6), oneWay: answer[at + 2] != 0)
    }
}
