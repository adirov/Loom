import Foundation
import LoomCoreAnimation

public struct LoomTextMorph {
    public struct Letter: Hashable {
        public let bytes: Range<Int>
        public let units: Range<Int>

        public init(bytes: Range<Int>, units: Range<Int>) {
            self.bytes = bytes
            self.units = units
        }
    }

    public struct Part {
        public let letter: Letter
        public let frame: CGRect
        public let from: CGPoint

        public init(_ letter: Letter, frame: CGRect = .zero, from: CGPoint = .zero) {
            self.letter = letter
            self.frame = frame
            self.from = from
        }
    }

    public struct Window {
        public let old: Range<Int>
        public let new: Range<Int>

        public init(from old: String, to new: String) {
            let window = TextMorphDiff.window(old as NSString, new as NSString, expandToSpace: true)
            self.old = window.a.location..<NSMaxRange(window.a)
            self.new = window.b.location..<NSMaxRange(window.b)
        }
    }

    public struct Text {
        public private(set) var letters: [Letter] = []
        fileprivate var glyphs: [TextMorphGlyph] = []
        fileprivate let string: String

        public init(_ string: String) { self.string = string }

        public mutating func add(_ letter: Letter, line: Int, frame: CGRect, baseline: CGFloat, style: Int) {
            letters.append(letter)
            glyphs.append(TextMorphGlyph(location: letter.units.lowerBound, line: line, ink: CGPoint(x: frame.minX, y: baseline), frame: frame, cell: .zero, style: style))
        }

        public mutating func add(_ part: Part) { add(part.letter, line: 0, frame: part.frame, baseline: part.frame.maxY, style: 0) }

        public func frame(of letter: Int) -> CGRect { glyphs[letter].frame }
        public func center(of letter: Int) -> CGPoint { CGPoint(x: glyphs[letter].frame.midX, y: glyphs[letter].frame.midY) }
    }

    public struct Pose: Equatable {
        public static let rest = Pose()

        public var x = 0.0
        public var y = 0.0
        public var scale = 1.0
        public var opacity = 1.0

        fileprivate func mixed(_ other: Pose, move: Double, fade: Double) -> Pose {
            Pose(x: x + (other.x - x) * move, y: y + (other.y - y) * move, scale: scale + (other.scale - scale) * move,
                 opacity: opacity + (other.opacity - opacity) * fade)
        }
    }

    public struct Step: Equatable {
        public let letter: Int
        public let isNew: Bool
        public let pose: Pose
    }

    private struct Track {
        let letter: Int
        let isNew: Bool
        let from: Pose
        let to: Pose
        let move: LoomAnimationTiming
        let fade: LoomAnimationTiming
    }

    public static var maxLetters: Int { 600 }
    public static var maxBands: Int { 160 }

    public let old: Text
    public let new: Text
    private let tracks: [Track]
    private let start: Double
    private let duration: Double

    public init?(from old: Text, to new: Text, sameInk: Bool, shift: CGPoint, curve: LoomCurve?, interrupting running: LoomTextMorph? = nil, at time: Double) {
        guard !old.glyphs.isEmpty, !new.glyphs.isEmpty else { return nil }
        let pairs = TextMorphDiff.pairs(old.string as NSString, new.string as NSString)
        self.init(from: old, to: new, keeping: [], pairs: pairs, lines: (0, max(old.lines, new.lines)), sameInk: sameInk, shift: shift, curve: curve, interrupting: running, at: time)
    }

    public init?(from old: Text, to new: Text, keeping parts: [Part], around window: Window, shift: CGPoint, curve: LoomCurve?, at time: Double) {
        var pairs: [Int: Int] = [:]
        TextMorphDiff.pairs(in: old.string as NSString, new.string as NSString, rangeA: NSRange(window.old), rangeB: NSRange(window.new), into: &pairs)
        self.init(from: old, to: new, keeping: parts, pairs: pairs, lines: TextMorphGlyphPlan.editedLines(old.glyphs, new.glyphs), sameInk: true, shift: shift, curve: curve, interrupting: nil, at: time)
    }

    private init?(from old: Text, to new: Text, keeping parts: [Part], pairs: [Int: Int], lines: (first: Int, count: Int), sameInk: Bool, shift: CGPoint, curve: LoomCurve?, interrupting running: LoomTextMorph?, at time: Double) {
        guard old.glyphs.count + new.glyphs.count <= Self.maxLetters else { return nil }
        let timing = TextMorphTiming(curve: curve)
        let plan = TextMorphGlyphPlan(from: old.glyphs, to: new.glyphs, pairs: pairs, sameInk: sameInk, shift: shift, timing: timing, lines: lines.count, firstLine: lines.first)
        var shown = [Pose](repeating: .rest, count: old.glyphs.count)
        if let running, running.isRunning(at: time), running.new.letters == old.letters {
            for step in running.steps(at: time) where step.isNew { shown[step.letter] = step.pose }
        }
        let move = curve ?? Self.ease(timing.duration)
        var (text, moved) = Self.keep(parts, in: new, move)
        var ghosts: [Track] = [], leaving: [Track] = [], entering: [Track] = []
        for step in plan.moves {
            let known = shown[step.old], target = new.center(of: step.new), left = old.center(of: step.old)
            let from = Pose(x: Double(step.from.x - target.x) + known.x, y: Double(step.from.y - target.y) + known.y, scale: known.scale, opacity: step.ghost == nil ? known.opacity : 0)
            moved.append(Track(letter: step.new, isNew: true, from: from, to: .rest, move: move, fade: Self.fade(timing.duration)))
            guard let ghost = step.ghost else { continue }
            ghosts.append(Track(letter: step.old, isNew: false,
                                from: Pose(x: Double(ghost.from.x - left.x) + known.x, y: Double(ghost.from.y - left.y) + known.y, scale: known.scale, opacity: known.opacity),
                                to: Pose(x: Double(ghost.to.x - left.x), y: Double(ghost.to.y - left.y), opacity: 0), move: move, fade: Self.fade(timing.duration)))
        }
        for step in plan.removed {
            var from = shown[step.glyph]
            from.x += Double(shift.x)
            from.y += Double(shift.y)
            leaving.append(Track(letter: step.glyph, isNew: false, from: from, to: Pose(x: from.x, y: from.y - 2, scale: 0.82, opacity: 0),
                                 move: Self.ease(timing.fadeOut, step.delay), fade: Self.fade(timing.fadeOut, step.delay)))
        }
        for step in plan.inserted {
            entering.append(Track(letter: step.glyph, isNew: true, from: Pose(y: 3, scale: 0.88, opacity: 0), to: .rest,
                                  move: Self.ease(timing.fadeIn, step.delay), fade: Self.fade(timing.fadeIn, step.delay)))
        }
        self.init(old, text, leaving + ghosts + moved + entering, start: time, duration: max(timing.settle, plan.insertionEnd, plan.removed.isEmpty ? 0 : plan.removalEnd))
    }

    public init(linesFrom old: Text, to new: Text, keeping parts: [Part], shift: CGPoint, curve: LoomCurve?, at time: Double) {
        let timing = TextMorphTiming(curve: curve), bands = TextMorphBandTiming(count: max(old.glyphs.count, new.glyphs.count))
        let (text, moved) = Self.keep(parts, in: new, curve ?? Self.ease(timing.duration))
        let leaving = old.glyphs.indices.map { band in
            Track(letter: band, isNew: false, from: Pose(x: Double(shift.x), y: Double(shift.y)), to: Pose(x: Double(shift.x), y: Double(shift.y) - 3, opacity: 0),
                  move: Self.ease(TextMorphBandTiming.fadeOut, Double(band) * bands.step), fade: Self.fade(TextMorphBandTiming.fadeOut, Double(band) * bands.step))
        }
        let entering = new.glyphs.indices.map { band in
            let delay = TextMorphBandTiming.lead + Double(band) * bands.step
            return Track(letter: band, isNew: true, from: Pose(y: 3, opacity: 0), to: .rest, move: Self.ease(TextMorphBandTiming.fadeIn, delay), fade: Self.fade(TextMorphBandTiming.fadeIn, delay))
        }
        self.init(old, text, leaving + moved + entering, start: time, duration: parts.isEmpty ? bands.end : max(timing.settle, bands.end))
    }

    private init(_ old: Text, _ new: Text, _ tracks: [Track], start: Double, duration: Double) {
        self.old = old
        self.new = new
        self.tracks = tracks
        self.start = start
        self.duration = duration
    }

    private static func ease(_ seconds: Double, _ delay: Double = 0) -> LoomAnimationTiming { LoomAnimationTiming(kind: .bezier(0.22, 1, 0.36, 1), duration: seconds, delay: delay) }
    private static func fade(_ seconds: Double, _ delay: Double = 0) -> LoomAnimationTiming { LoomAnimationTiming(kind: .timing("easeOut"), duration: seconds, delay: delay) }

    private static func keep(_ parts: [Part], in new: Text, _ move: LoomAnimationTiming) -> (text: Text, tracks: [Track]) {
        var text = new
        let tracks = parts.map { part in
            text.add(part)
            return Track(letter: text.letters.count - 1, isNew: true, from: Pose(x: Double(part.from.x), y: Double(part.from.y)), to: .rest, move: move, fade: move)
        }
        return (text, tracks)
    }

    public static func letters(of string: String) -> [Letter] { letters(of: string, in: 0..<string.utf16.count, from: 0) }

    public static func letters(of string: String, in units: Range<Int>, from byte: Int) -> [Letter] {
        var bytes = byte
        let source = TextMorphDiff.Letters(string as NSString, in: NSRange(units))
        return source.graphemes.compactMap { grapheme in
            let start = bytes
            bytes += source.utf8Count(grapheme)
            return grapheme.kind == .space ? nil : Letter(bytes: start..<bytes, units: grapheme.location..<grapheme.location + grapheme.length)
        }
    }

    public func isRunning(at time: Double) -> Bool { time < start + duration }

    public func steps(at time: Double) -> [Step] {
        let elapsed = time - start
        var steps: [Step] = []
        steps.reserveCapacity(tracks.count)
        var move = 0.0, fade = 0.0
        for i in tracks.indices {
            let track = tracks[i]
            if i == 0 || track.move != tracks[i - 1].move { move = track.move.progress(at: elapsed) }
            if i == 0 || track.fade != tracks[i - 1].fade { fade = track.fade.progress(at: elapsed) }
            let pose = track.from.mixed(track.to, move: move, fade: fade)
            if pose.opacity > 0 { steps.append(Step(letter: track.letter, isNew: track.isNew, pose: pose)) }
        }
        return steps
    }
}

private extension LoomTextMorph.Text {
    var lines: Int { (glyphs.last?.line ?? 0) + 1 }
}
