import CLoomBridge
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
    public static let moveEpsilon: CGFloat = 0.01

    @inline(__always)
    public static func isSameOffset(_ a: CGPoint, _ b: CGPoint) -> Bool {
        abs(a.x - b.x) < moveEpsilon && abs(a.y - b.y) < moveEpsilon
    }

    @inline(__always)
    public static func lineCut(baseline: CGFloat, descent: CGFloat, nextBaseline: CGFloat, nextAscent: CGFloat) -> CGFloat {
        (baseline + descent + nextBaseline - nextAscent) / 2
    }

    public static func bandGroups(in range: Range<Int>) -> [Range<Int>] {
        guard !range.isEmpty else { return [] }
        let group = max(1, (range.count + maxBands - 1) / maxBands)
        return stride(from: range.lowerBound, to: range.upperBound, by: group).map { $0..<min(range.upperBound, $0 + group) }
    }

    public static func changedLines(old: [Range<Int>], new: [Range<Int>], window: (old: Range<Int>, new: Range<Int>)) -> (old: Range<Int>, new: Range<Int>) {
        let delta = window.new.upperBound - window.old.upperBound
        var head = 0
        while head < old.count, head < new.count, old[head] == new[head], old[head].upperBound <= window.old.lowerBound { head += 1 }
        var tail = 0
        while tail < old.count - head, tail < new.count - head {
            let a = old[old.count - 1 - tail], b = new[new.count - 1 - tail]
            guard a.lowerBound >= window.old.upperBound, b.lowerBound == a.lowerBound + delta, b.upperBound == a.upperBound + delta else { break }
            tail += 1
        }
        return (head..<(old.count - tail), head..<(new.count - tail))
    }

    public static func coalescedRuns(in range: Range<Int>, move: (Int) -> CGPoint) -> [(lines: Range<Int>, move: CGPoint)] {
        var runs: [(Range<Int>, CGPoint)] = [], first = range.lowerBound
        while first < range.upperBound {
            let offset = move(first)
            var end = first + 1
            while end < range.upperBound, isSameOffset(move(end), offset) { end += 1 }
            runs.append((first..<end, offset))
            first = end
        }
        return runs
    }

    public static func trimSpaces(in string: String, bytes range: Range<Int>) -> Range<Int> {
        let utf8 = string.utf8, scalars = string.unicodeScalars
        guard range.lowerBound < range.upperBound, range.lowerBound >= 0, range.upperBound <= utf8.count else { return range.lowerBound..<range.lowerBound }
        var low = utf8.index(utf8.startIndex, offsetBy: range.lowerBound), high = utf8.index(utf8.startIndex, offsetBy: range.upperBound)
        while low < high, let i = low.samePosition(in: scalars), TextMorphDiff.kind(scalars[i]) == .space { low = scalars.index(after: i).samePosition(in: utf8) ?? high }
        while low < high, let end = high.samePosition(in: scalars), end > scalars.startIndex, case let prev = scalars.index(before: end), TextMorphDiff.kind(scalars[prev]) == .space {
            high = prev.samePosition(in: utf8) ?? low
        }
        return utf8.distance(from: utf8.startIndex, to: low)..<utf8.distance(from: utf8.startIndex, to: high)
    }

    public let old: Text
    public let new: Text
    private let tracks: [Track]
    private let fills: (leaving: LoomAnimationTiming, entering: LoomAnimationTiming)?
    private let start: Double
    private let duration: Double

    public init?(from old: Text, to new: Text, sameInk: Bool, shift: CGPoint, curve: LoomCurve?, interrupting running: LoomTextMorph? = nil, at time: Double) {
        guard old.glyphs.count + new.glyphs.count <= Self.maxLetters else { return nil }
        self.init(old, new, shift, curve, time, mode: 0, recolors: !sameInk, running: running)
        if tracks.isEmpty { return nil }
    }

    public init?(from old: Text, to new: Text, keeping parts: [Part], around window: Window, shift: CGPoint, curve: LoomCurve?, at time: Double) {
        guard old.glyphs.count + new.glyphs.count <= Self.maxLetters else { return nil }
        self.init(old, new, shift, curve, time, mode: 1, parts: parts, window: window)
    }

    public init(linesFrom old: Text, to new: Text, keeping parts: [Part], shift: CGPoint, curve: LoomCurve?, at time: Double) {
        self.init(old, new, shift, curve, time, mode: 2, parts: parts)
    }

    private init(_ old: Text, _ new: Text, _ shift: CGPoint, _ curve: LoomCurve?, _ time: Double, mode: UInt32, parts: [Part] = [],
                 window: Window? = nil, recolors: Bool = false, running: LoomTextMorph? = nil) {
        var text = new
        for part in parts { text.add(part) }
        self.old = old
        self.new = text
        start = time

        var saved: [Double]
        if let running, running.isRunning(at: time), running.new.letters == old.letters {
            saved = [Double](repeating: 0, count: old.letters.count * 4)
            for i in old.letters.indices {
                saved[i * 4 + 2] = 1
                saved[i * 4 + 3] = 1
            }
            for step in running.steps(at: time) where step.isNew {
                let i = step.letter * 4
                saved[i] = step.pose.x
                saved[i + 1] = step.pose.y
                saved[i + 2] = step.pose.scale
                saved[i + 3] = step.pose.opacity
            }
        } else {
            saved = parts.flatMap { [Double($0.from.x), Double($0.from.y)] }
        }
        let units: [UInt16] = mode == 2 ? [] : Array(old.string.utf16) + new.string.utf16
        let letters: [LoomTextMorphLetter] = mode == 2 ? [] : (old.glyphs + new.glyphs).map {
            LoomTextMorphLetter(unit: $0.location, line: $0.line, x: $0.ink.x, y: $0.ink.y, width: $0.frame.width, height: $0.frame.height, style: Int64($0.style))
        }
        var springs = false
        if case .spring = curve?.kind { springs = true }
        let edit = window.map { LoomTextWindow(old_start: $0.old.lowerBound, old_end: $0.old.upperBound, new_start: $0.new.lowerBound, new_end: $0.new.upperBound) }
        let change = LoomTextMorphChange(old_units: mode == 2 ? 0 : old.string.utf16.count, new_units: mode == 2 ? 0 : new.string.utf16.count,
                                         old_letters: old.letters.count, new_letters: new.letters.count, window: edit ?? LoomTextWindow(), mode: mode,
                                         x: shift.x, y: shift.y, duration: curve?.duration ?? 0, delay: curve?.delay ?? 0, recolors: recolors, curved: curve != nil, springs: springs)
        var records = [LoomTextMorphTrack](repeating: LoomTextMorphTrack(), count: old.letters.count * 2 + text.letters.count)
        let timing = loom_text_morph_tracks(units, units.count, letters, letters.count, saved, saved.count, change, &records, records.count)
        duration = timing.total
        fills = mode == 2 ? nil : (Self.fade(timing.fade_out), Self.fade(timing.fade_in, timing.lead))
        func pose(_ v: LoomTextMorphPose) -> Pose { Pose(x: v.x, y: v.y, scale: v.scale, opacity: v.opacity) }
        tracks = records.prefix(timing.count).map { record in
            let travel = record.eases ? nil : curve
            return Track(letter: record.index + (record.kept ? new.letters.count : 0), isNew: record.role >= 2, from: pose(record.from), to: pose(record.to),
                         move: travel ?? Self.ease(record.travel, record.travel_delay), fade: Self.fade(record.fade, record.fade_delay))
        }
    }

    private static func ease(_ seconds: Double, _ delay: Double = 0) -> LoomAnimationTiming { LoomAnimationTiming(kind: .bezier(0.22, 1, 0.36, 1), duration: seconds, delay: delay) }
    private static func fade(_ seconds: Double, _ delay: Double = 0) -> LoomAnimationTiming { LoomAnimationTiming(kind: .timing("easeOut"), duration: seconds, delay: delay) }

    public static func letters(of string: String) -> [Letter] { letters(of: string, in: 0..<string.utf16.count, from: 0) }

    public static func letters(of string: String, in units: Range<Int>, from byte: Int) -> [Letter] {
        var bytes = byte
        var letters: [Letter] = []
        letters.reserveCapacity(units.count)
        TextMorphDiff.clusters(string as NSString, in: NSRange(units)) { text, range in
            let start = bytes
            bytes += text.utf8.count
            if TextMorphDiff.kind(text) != .space {
                letters.append(Letter(bytes: start..<bytes, units: range.location..<NSMaxRange(range)))
            }
        }
        return letters
    }

    public func isRunning(at time: Double) -> Bool { time < start + duration }

    public func fillOpacities(at time: Double) -> (leaving: Double, entering: Double)? {
        fills.map { (1 - $0.leaving.progress(at: time - start), $0.entering.progress(at: time - start)) }
    }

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
