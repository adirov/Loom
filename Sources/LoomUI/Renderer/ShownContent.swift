import Foundation
import LoomCore

final class ShownContent {
    struct Face: Equatable {
        var name: String
        var tint: Ink?
    }

    private final class Text {
        var placed: Typesetter.Placed
        let count: String?
        var frame: CGRect
        var look: LaidLook

        init(_ placed: Typesetter.Placed, _ count: String?, _ frame: CGRect, _ look: LaidLook) { (self.placed, self.count, self.frame, self.look) = (placed, count, frame, look) }
    }

    private var link: ElementLink
    private var turn = 0
    private var text: Text?
    private(set) var face: Face?
    private(set) var swap: LoomContentSwap<(placed: Typesetter.Placed, look: LaidLook)>?
    private(set) var morph: (letters: LoomTextMorph, old: Typesetter.Placed)?
    private var hosted: (placed: HostedText.Placed, ink: Ink, frame: CGRect)?
    private(set) var hostedMorph: HostedMorph?
    private(set) var stream: StreamedText?
    private(set) var fade: LoomContentSwap<Face?>?
    private(set) var roll: LoomCounterRoll? {
        didSet { if roll == nil { secretGlyphs = [:] } }
    }
    private var secretGlyphs: [Typesetter.Key: (block: TextBlock, turn: Int)] = [:]
    private var carried = CGPoint.zero

    init(_ e: Element) { link = e.link }

    var frame: CGRect { (text?.frame ?? .zero).offsetBy(dx: -carried.x, dy: -carried.y) }

    var look: LaidLook? { text?.look }

    var isEmptied: Bool { text?.placed.string.isEmpty == true }

    func keep(turn: Int) { self.turn = turn }

    func hosted(turn: Int) -> HostedText? { turn == self.turn ? hosted?.placed.hosted : nil }

    func forgetUndrawnText(turn: Int) -> Bool {
        if self.turn < turn { (text, swap, morph, stream, roll) = (nil, nil, nil, nil, nil) }
        return swap != nil || morph != nil || stream != nil || roll != nil
    }

    private func follows(_ e: Element, _ turn: Int) -> Bool {
        defer { (link, self.turn) = (e.link, turn) }
        return turn == self.turn + 1 && link === e.link
    }

    private static func start(from old: CGRect, to new: CGRect, _ s: ElementStyle) -> (shift: CGPoint, curve: LoomCurve?) {
        let origin = LoomContentTransition.origin(leaving: old, for: new)
        return (CGPoint(x: origin.x - new.minX, y: origin.y - new.minY), s.animation > 0 ? s.animationCurve ?? LoomCurve(kind: .timing("default"), duration: s.animation, delay: 0) : nil)
    }

    func show(_ next: HostedText.Placed, ink: Ink, _ e: Element, _ type: Typesetter, turn: Int, reducesMotion: Bool, moves: @autoclosure () -> Bool, splits: Bool, at time: Double) -> Bool {
        guard turn != self.turn || link !== e.link || hosted?.placed.isLaid(like: next) != true else { return false }
        let s = e.style, old = follows(e, turn) ? hosted : nil, running = old == nil ? nil : hostedMorph, frame = e.frame.offsetBy(dx: s.offsetX, dy: s.offsetY)
        (text, swap, morph, stream, roll, carried) = (nil, nil, nil, nil, nil, .zero)
        (hosted, hostedMorph) = ((next, ink, frame), nil)
        guard let old else { return false }
        guard !old.placed.isLaid(like: next) else {
            if running?.letters.isRunning(at: time) == true { hostedMorph = running }
            return false
        }
        guard s.contentTransition == "textMorph", !reducesMotion, splits, next.text != old.placed.text else { return false }
        let start = Self.start(from: moves() ? frame : old.frame, to: frame, s), from = HostedLetters(old.placed, ink: old.ink, type), to = HostedLetters(next, ink: ink, type)
        guard let letters = type.morph(from: from, to: to, shift: start.shift, curve: start.curve, interrupting: running?.letters, at: time) else { return false }
        hostedMorph = HostedMorph(letters: letters, old: from, new: to, shift: start.shift)
        return true
    }

    func show(_ next: Typesetter.Placed, _ look: LaidLook, _ e: Element, _ type: Typesetter, turn: Int, reducesMotion: Bool, moves: @autoclosure () -> Bool, splits: Bool, at time: Double) -> Bool {
        guard turn != self.turn || link !== e.link || text?.placed.isLaid(like: next) != true else { return false }
        let s = e.style, follows = follows(e, turn), before = text, frame = e.frame.offsetBy(dx: s.offsetX, dy: s.offsetY)
        (hosted, hostedMorph) = (nil, nil)
        if let text, text.placed.isLaid(like: next), swap == nil, morph == nil, roll == nil, stream == nil {
            (text.placed, text.frame, text.look) = (next, frame, look)
            return false
        }
        let count = before?.placed.isLaid(like: next) == true ? before?.count : s.counterCount
        let shown = Text(next, count, frame, look), moves = moves()
        let old = moves ? before.map { Text($0.placed, $0.count, CGRect(origin: shown.frame.origin, size: $0.frame.size), $0.look) } : before
        text = shown
        if !follows || swap?.isRunning(at: time) == false { swap = nil }
        if !follows || morph?.letters.isRunning(at: time) == false { morph = nil }
        if !follows || roll?.isRunning(at: time) == false { roll = nil }
        if !secretGlyphs.isEmpty { secretGlyphs = secretGlyphs.filter { $0.value.turn == turn - 1 } }
        if !follows || s.contentTransition != "stream" || reducesMotion || stream?.isRunning(at: time) == false { stream = nil }
        if roll == nil, stream == nil {
            carried = .zero
        } else if moves, let before {
            carried.x += shown.frame.minX - before.frame.minX
            carried.y += shown.frame.minY - before.frame.minY
        }
        guard follows, let old, !old.placed.isLaid(like: next) else { return false }
        let running = morph?.letters
        morph = nil
        if s.counter.isEmpty {
            if s.contentTransition == "textMorph", !reducesMotion, splits, next.string != old.placed.string {
                let start = Self.start(from: old.frame, to: shown.frame, s)
                if let letters = type.morph(from: old.placed, to: next, shift: start.shift, curve: start.curve, interrupting: running, at: time) {
                    (swap, morph) = (nil, (letters, old.placed))
                    return true
                }
            }
            if s.contentTransition == "stream", !reducesMotion, next.string != old.placed.string,
               stream != nil || !LoomStreamedText.isNumericUpdate(old.placed.string, next.string) {
                let origin = LoomContentTransition.origin(leaving: old.frame, for: shown.frame), running = stream
                (swap, carried) = (nil, .zero)
                stream = splits && s.mask == .null
                    ? StreamedText(from: (old.placed, old.frame, origin), to: next, size: shown.frame.size, interrupting: running, type, at: time) : nil
                return true
            }
            guard let transition = LoomContentTransition.text(s.contentTransition, from: old.placed.string, to: next.string, reducesMotion: reducesMotion) else { return true }
            swap = LoomContentSwap(from: (old.placed, old.look), transition, at: time)
        } else if !next.matches(old.placed) || reducesMotion {
            roll = nil
        } else if next.string != old.placed.string {
            guard let from = line(old, type), let to = line(shown, type) else {
                roll = nil
                return true
            }
            var roll = roll ?? LoomCounterRoll(from)
            roll.change(to: to, reversed: s.counterReversed, at: time)
            self.roll = roll
        }
        return true
    }

    func glyph(_ key: Typesetter.Key, _ type: Typesetter) -> TextBlock {
        guard key.secret else { return type.block(key) }
        if let known = secretGlyphs[key]?.block {
            type.keep(known)
            secretGlyphs[key]?.turn = turn
            return known
        }
        let made = type.block(key)
        secretGlyphs[key] = (made, turn)
        return made
    }

    private func line(_ text: Text, _ type: Typesetter) -> LoomCounterRoll.Line? {
        let placed = text.placed, string = placed.string, segments = LoomCounterText.segments(string, count: text.count ?? string)
        let ends = segments.reduce(into: [0]) { $0.append($0[$0.count - 1] + $1.text.utf8.count) }
        guard let edges = type.edges(placed.block, ends), let width = edges.last else { return nil }
        let origin = Double(text.frame.minX - carried.x + placed.origin.x) + placed.block.lead(0, width: placed.width, align: placed.align)
        return LoomCounterRoll.Line(segments: segments, edges: edges, width: width, origin: origin)
    }

    func show(_ next: Face, _ e: Element, _ images: Images, size: CGSize, turn: Int, at time: Double) -> Bool {
        guard turn != self.turn || link !== e.link else { return false }
        let follows = follows(e, turn)
        if !follows || fade?.isRunning(at: time) == false { fade = nil }
        guard next != face else { return false }
        if follows, let face, size.width > 0, size.height > 0, let sameContent = images.sameContent(face.name, next.name) {
            let mode = Images.hostMode(e.style.contentMode)
            let change = LoomSourceImageChange(crossfade: e.style.crossfadesHosted ? e.style.crossfade : nil, hasPicture: images.hosted(face.name, size, mode: mode) != nil,
                                               sameContent: sameContent, sameName: face.name == next.name)
            if !change.clearsWhilePending, images.hostLoads(next.name, size, mode) { return false }
            guard let transition = change.transition, images.hosted(next.name, size, mode: mode) != nil else {
                (self.face, fade) = (next, sameContent ? fade : nil)
                return false
            }
            (self.face, fade) = (next, LoomContentSwap<Face?>(from: face, transition, at: time))
            return true
        }
        let wasEmpty = face.map { $0.name.isEmpty || images.awaits($0.name) } ?? true
        guard follows, let face, let transition = LoomContentTransition.image(e.style.crossfade, from: wasEmpty ? .none : images.kind(face.name), to: images.kind(next.name), hosted: e.style.crossfadesHosted) else {
            (self.face, fade) = (next, nil)
            return false
        }
        if !next.name.isEmpty, images.loading(next.name) { return false }
        (self.face, fade) = (next, LoomContentSwap(from: wasEmpty ? nil : face, transition, at: time))
        return true
    }
}

extension HostedText.Placed {
    func isLaid(like other: Self) -> Bool { hosted.generation == other.hosted.generation && hosted.spoilers.count == other.hosted.spoilers.count && view == other.view }
}

extension Typesetter.Placed {
    var string: String { text == "\u{200b}" ? "" : text }

    func isLaid(like other: Self) -> Bool { block === other.block && width == other.width }

    func matches(_ other: Self) -> Bool {
        guard content.spans.count == 1, other.content.spans.count == 1, content.marks.isEmpty, other.content.marks.isEmpty, content.quotes.isEmpty, other.content.quotes.isEmpty, content.tint == other.content.tint,
              content.backgrounds.map(\.color) == other.content.backgrounds.map(\.color) else { return false }
        var span = content.spans[0]
        span.text = other.content.spans[0].text
        return span == other.content.spans[0]
    }
}
