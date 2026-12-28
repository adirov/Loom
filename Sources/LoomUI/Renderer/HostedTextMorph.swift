import Foundation
import LoomCore

struct HostedMorph {
    let letters: LoomTextMorph
    let old: HostedLetters
    let new: HostedLetters
    let shift: CGPoint
}

struct HostedLetters: MorphedText {
    private struct Run {
        let units: Range<Int>
        let line: Int
        let placed: Typesetter.Placed

        func local(_ range: Range<Int>) -> Range<Int> {
            let shown = range.clamped(to: units), start = units.upperBound - placed.text.utf16.count
            return shown.lowerBound - start..<shown.upperBound - start
        }
    }

    let text: HostedText.Placed
    private let ink: Ink
    private let shaped: [(bytes: Range<Int>, origin: CGPoint, metrics: LoomLineMetrics, isMirrored: Bool, isMixed: Bool)]
    private let runs: [Run]
    private let isCut: Bool
    private let fills: (under: [(CGRect, Ink)], over: [(CGRect, Ink)])

    init(_ text: HostedText.Placed, ink: Ink, _ type: Typesetter) {
        var pieces: [HostedText.Piece] = [], under: [(CGRect, Ink)] = [], over: [(CGRect, Ink)] = []
        for step in text.hosted.steps {
            switch step {
            case let .fill(rect, ink):
                let fill = (rect.offsetBy(dx: text.origin.x, dy: text.origin.y), ink)
                if pieces.isEmpty { under.append(fill) } else { over.append(fill) }
            case let .letters(piece): pieces.append(piece)
            }
        }
        func run(_ piece: HostedText.Piece, _ units: Range<Int>) -> Run { Run(units: units, line: piece.line, placed: piece.placed(at: text.origin, type, current: ink)) }
        var runs = pieces.filter { !$0.isMark }.map { run($0, $0.units) }.sorted { $0.units.lowerBound < $1.units.lowerBound }
        let mark = pieces.first(where: \.isMark), end = runs.last?.units.upperBound ?? 0
        if let mark { runs.append(run(mark, end..<end + 1)) }
        self.text = text
        self.ink = ink
        self.runs = runs
        isCut = mark != nil
        fills = (under: under, over: over)
        shaped = text.hosted.shapedLines.map { line, origin in
            let range = line.characterRange
            let edges = Typesetter.bytes(of: text.text, from: range.location, to: NSMaxRange(range))
            return (Int(edges.lowerBound)..<Int(edges.upperBound), origin, line.metrics, !line.runsLeftToRight, line.mixesDirections)
        }
    }

    var string: String { text.text }
    var whole: CGRect { text.area }
    var lineCount: Int { shaped.count }
    var drawsLetters: Bool { text.hosted.splitsLetters }
    var drawsLines: Bool { drawsLetters }

    func sharesInk(with other: Self) -> Bool { ink == other.ink }
    func sharesLines(with other: Self) -> Bool { sharesInk(with: other) }
    func bytes(of line: Int) -> Range<Int> { shaped[line].bytes }
    func line(of byte: Int) -> Int { shaped.firstIndex { byte < $0.bytes.upperBound } ?? lineCount }
    func metrics(of line: Int) -> LoomLineMetrics { shaped[line].metrics }
    func start(of line: Int) -> CGPoint { CGPoint(x: text.origin.x + shaped[line].origin.x, y: text.origin.y + shaped[line].origin.y) }

    func start(of letter: LoomTextMorph.Letter, in line: Int) -> (at: CGPoint, width: Double)? {
        guard shaped.indices.contains(line), !shaped[line].isMixed, let frame = text.hosted.frames(NSRange(letter.units)).first else { return nil }
        return (CGPoint(x: text.origin.x + frame.minX, y: start(of: line).y), shaped[line].isMirrored ? Double(frame.width) : 0)
    }

    func letters(_ type: Typesetter, in part: (units: Range<Int>, bytes: Range<Int>)?, styles: inout [Span]) -> LoomTextMorph.Text? {
        let end = runs.count - (isCut ? 1 : 0), units = 0..<(runs[..<end].last?.units.upperBound ?? 0), bytes = Typesetter.bytes(of: string, from: 0, to: units.upperBound)
        guard drawsLetters, part == nil || !isCut && fills.under.isEmpty && fills.over.isEmpty,
              let letters = Typesetter.letters(of: string, in: part ?? (units, 0..<Int(bytes.upperBound))) else { return nil }
        let looks = runs.map { Typesetter.style(of: $0.placed.content.spans[0], in: &styles) }
        var text = LoomTextMorph.Text(string), at = 0
        func add(_ letter: LoomTextMorph.Letter, at index: Int) {
            let run = runs[index], units = run.local(letter.units)
            guard run.units.contains(letter.units.lowerBound), type.piece(units, of: run.placed).count > 0 else { return }
            let bytes = Typesetter.bytes(of: run.placed.text, from: units.lowerBound, to: units.upperBound)
            text.add(letter, line: run.line, frame: run.placed.frame(of: Int(bytes.lowerBound)..<Int(bytes.upperBound), in: 0), baseline: run.placed.start(of: 0).y, style: looks[index])
        }
        for letter in letters {
            while at + 1 < end, runs[at + 1].units.lowerBound <= letter.units.lowerBound { at += 1 }
            if at < end { add(letter, at: at) }
        }
        if isCut { add(LoomTextMorph.Letter(bytes: runs[end].units, units: runs[end].units), at: end) }
        return text
    }

    func draw(_ letter: LoomTextMorph.Letter, _ type: Typesetter, on c: Canvas) {
        for index in runs.indices where runs[index].units.overlaps(letter.units) {
            c.textPiece(type.piece(runs[index].local(letter.units), of: runs[index].placed), of: runs[index].placed)
        }
    }

    func drawLines(around letter: LoomTextMorph.Letter, _ type: Typesetter, on c: Canvas) {
        let first = line(of: letter.bytes.lowerBound), last = line(of: max(letter.bytes.lowerBound, letter.bytes.upperBound - 1))
        text.hosted.draw(on: c, at: text.origin, type: type, current: ink, lines: max(0, first - 1)..<last + 2)
    }

    func drawFills(under: Bool, on c: Canvas) {
        for (rect, ink) in under ? fills.under : fills.over { c.fill(rect, ink) }
    }
}
