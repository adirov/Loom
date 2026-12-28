import Foundation

struct LoomBidiLine {
    let range: NSRange
    let full: NSRange
    let rightToLeftBase: Bool
    let rightToLeftRuns: [NSRange]
    let caret: (Int) -> (primary: CGFloat, secondary: CGFloat)

    func holdsCaret(at index: Int) -> Bool {
        index >= range.location && index <= NSMaxRange(range)
    }

    func index(at x: CGFloat, from minX: CGFloat, to maxX: CGFloat, text: NSString, frame: (NSRange) -> CGRect?) -> Int? {
        if x >= maxX { return rightToLeftBase ? range.location : NSMaxRange(range) }
        if x < minX { return rightToLeftBase ? NSMaxRange(range) : range.location }
        var nearest: (distance: CGFloat, index: Int)?
        var location = range.location
        while location < NSMaxRange(range) {
            let composed = text.rangeOfComposedCharacterSequence(at: location)
            location = NSMaxRange(composed)
            guard let rect = frame(composed) else { continue }
            let rightToLeft = rightToLeftRuns.contains { NSLocationInRange(composed.location, $0) }
            let leftEdge = rightToLeft ? NSMaxRange(composed) : composed.location
            let rightEdge = rightToLeft ? composed.location : NSMaxRange(composed)
            if x >= rect.minX, x < rect.maxX { return x < rect.midX ? leftEdge : rightEdge }
            for (edge, index) in [(rect.minX, leftEdge), (rect.maxX, rightEdge)] where nearest.map({ abs(x - edge) < $0.distance }) ?? true {
                nearest = (abs(x - edge), index)
            }
        }
        return nearest?.index
    }

    func target(from head: Int, upstream: Bool, right: Bool, text: NSString) -> (index: Int, upstream: Bool) {
        let carets = caret(head)
        if let next = step(from: upstream ? carets.secondary : carets.primary, right: right, text: text) { return next }
        if right != rightToLeftBase {
            let end = NSMaxRange(full)
            return end < text.length || end > NSMaxRange(range) ? (end, false) : (head, upstream)
        }
        guard full.location > 0 else { return (head, upstream) }
        if text.character(at: full.location - 1) == 10 { return (full.location - 1, false) }
        return (full.location, true)
    }

    func step(from current: CGFloat, right: Bool, text: NSString) -> (index: Int, upstream: Bool)? {
        let boundaries = Array(sequence(first: range.location) { $0 < NSMaxRange(range) ? NSMaxRange(text.rangeOfComposedCharacterSequence(at: $0)) : nil })
        let wraps = NSMaxRange(range) == NSMaxRange(full) && NSMaxRange(full) < text.length
        let leading = boundaries.map { (index: $0, upstream: wraps && $0 == NSMaxRange(range), x: caret($0).primary) }
        let trailing = boundaries.map { (index: $0, upstream: true, x: caret($0).secondary) }
        var best: (index: Int, upstream: Bool, x: CGFloat)?
        for place in leading + trailing where right ? place.x > current + 0.5 : place.x < current - 0.5 {
            if best.map({ right ? place.x < $0.x - 0.5 : place.x > $0.x + 0.5 }) ?? true { best = place }
        }
        return best.map { ($0.index, $0.upstream) }
    }
}
