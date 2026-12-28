import Foundation

struct Affine {
    let a = 1.0, isStraight = true
    func bounds(_ frame: CGRect) -> CGRect { frame }
}

struct FieldSpot { let offset: Int, line: Int? }
struct Edit { let text: String, anchor = 0, caret = 0 }
struct Field { let edit: Edit, spot: FieldSpot? = nil }

struct LoomFieldTextRuns {
    struct Position { let run: Int, character: Int }
    struct Run {
        let line: Int, isBackwards: Bool
        var bytes: Range<Int>, characters: [UInt8] = []
    }

    var runs: [Run] = []

    init(_ text: String, lineStarts: [Int], isBackwards: ((Int, Range<Int>) -> Bool)?) {
        var line = 0, byte = 0, opens = true, backwards = false
        for scalar in text.unicodeScalars {
            while line + 1 < lineStarts.count, lineStarts[line + 1] <= byte { (line, opens) = (line + 1, true) }
            let end = byte + UTF8.width(scalar)
            if scalar != "\n" { backwards = isBackwards?(line, byte..<end) ?? false }
            if opens || runs.last?.isBackwards != backwards { runs.append(Run(line: line, isBackwards: backwards, bytes: byte..<byte)) }
            runs[runs.count - 1].characters.append(UInt8(end - byte))
            runs[runs.count - 1].bytes = runs[runs.count - 1].bytes.lowerBound..<end
            (byte, opens) = (end, scalar == "\n")
        }
        while line + 1 < lineStarts.count, lineStarts[line + 1] <= byte { (line, opens) = (line + 1, true) }
        if opens { runs.append(Run(line: line, isBackwards: false, bytes: byte..<byte)) }
    }

    func position(of _: Int, line _: Int?) -> Position { Position(run: 0, character: 0) }
}

struct FieldSpeech {
    struct Box {
        let frame: CGRect
        let characters: [(x: Double, width: Double)]
    }

    let runs: LoomFieldTextRuns
    var boxes: [Box?] = []
    var selection: (anchor: LoomFieldTextRuns.Position, caret: LoomFieldTextRuns.Position)?
}

struct Letter { let bytes: Range<Int>, left: Double, right: Double, backwards: Bool }

final class Block {
    struct Line {
        let bytes: Range<Int>, lead: Double, letters: [Letter]
        var end: Double { letters.map(\.right).max() ?? 0 }
    }

    let rows: [Line], baselines: [Double], ascent = 6.0, descent = 2.0
    var speech: (text: String, turned: Bool, runs: LoomFieldTextRuns)?
    var lines: Int { rows.count }
    var mirrored: [Bool] { rows.map { $0.letters.contains(where: \.backwards) } }

    init(_ rows: [Line], _ baselines: [Double]) { (self.rows, self.baselines) = (rows, baselines) }

    func start(_ line: Int) -> Int { rows[line].bytes.lowerBound }
    func end(_ line: Int) -> Int { rows[line].bytes.upperBound }
    func letter(_ line: Int, _ byte: Int) -> Letter? { rows[line].letters.first { $0.bytes.contains(byte) } }
    func glyph(_ line: Int, _ byte: Int) -> (backwards: Bool, Void) { (letter(line, byte)?.backwards ?? false, ()) }
    func x(_ line: Int, _ byte: Int) -> Double { letter(line, byte).map { $0.backwards ? $0.right : $0.left } ?? rows[line].end }
    func extents(_ line: Int, _ bytes: Range<Int>) -> [ClosedRange<Double>] {
        rows[line].letters.filter { $0.bytes.overlaps(bytes) }.map { $0.left...$0.right }
    }
}

struct FieldLayout {
    let edit: Edit, prefix: Int, block: Block, area: CGRect, left: Double, top: Double
    var showsHint: Bool { edit.text.isEmpty && prefix == 0 }
    func lead(_ line: Int) -> Double { left + block.rows[line].lead }
    func caret(_: Int) -> CGRect { CGRect(x: lead(0) + block.x(0, prefix), y: 0, width: 1, height: 8) }
}

var state: UInt64 = 4622
func next(_ limit: Int) -> Int {
    state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
    return Int((state >> 33) % UInt64(limit))
}
func written(_ frame: CGRect) -> String { "\(Double(frame.minX)) \(Double(frame.minY)) \(Double(frame.width)) \(Double(frame.height))" }

for _ in 0..<160 {
    let prefix = next(3) == 0 ? "p: " : "", letters = Array("abcdefg    אבגדהו\n\n".unicodeScalars)
    var text = ""
    for _ in 0..<[0, 1, 4, 12, 24][next(5)] { text.unicodeScalars.append(letters[next(letters.count)]) }
    let shown = prefix + text, hint = shown.isEmpty ? "hint" : shown, longest = 3 + next(9)
    var rows: [Block.Line] = [], scalars = Array(hint.unicodeScalars)[...], byte = 0
    repeat {
        let start = byte
        var line: [(bytes: Range<Int>, backwards: Bool)] = [], breaks = false
        while let scalar = scalars.first, line.count < longest, !breaks {
            scalars.removeFirst()
            let end = byte + UTF8.width(scalar)
            if scalar == "\n" { breaks = true } else { line.append((byte..<end, end - byte == 2)) }
            byte = end
        }
        var order: [Int] = [], at = 0
        while at < line.count {
            let end = line[at...].firstIndex { $0.backwards != line[at].backwards } ?? line.count
            order += line[at].backwards ? (at..<end).reversed() : Array(at..<end)
            at = end
        }
        var x = 0.0, placed: [Letter] = []
        for index in order {
            let width = [3.5, 5, 7.25][next(3)]
            placed.append(Letter(bytes: line[index].bytes, left: x, right: x + width, backwards: line[index].backwards))
            x += width
        }
        rows.append(Block.Line(bytes: start..<(line.last?.bytes.upperBound ?? start), lead: [0, 0, 12.5][next(3)], letters: placed))
        if breaks, scalars.isEmpty { rows.append(Block.Line(bytes: byte..<byte, lead: 0, letters: [])) }
    } while !scalars.isEmpty
    let baselines = rows.indices.map { 6 + Double($0) * 8 }
    let area = CGRect(x: 10, y: 4, width: [20.0, 60, 200][next(3)], height: [8.0, 20, 90][next(3)])
    let layout = FieldLayout(edit: Edit(text: text), prefix: prefix.utf8.count, block: Block(rows, baselines), area: area, left: 10 - Double(next(3)) * 9, top: 4 - Double(next(4)) * 7.5)
    let speech = layout.speech(for: Field(edit: layout.edit), placed: Affine())!
    print("field|\(text.replacingOccurrences(of: "\n", with: "/"))|\(layout.prefix)|\(written(area))|\(layout.left)|\(layout.top)")
    for (row, baseline) in zip(rows, baselines) {
        let letters = row.letters.map { "\($0.bytes.lowerBound) \($0.bytes.upperBound) \($0.left) \($0.right) \($0.backwards ? 1 : 0)" }.joined(separator: ",")
        print("line|\(row.bytes.lowerBound)|\(row.bytes.upperBound)|\(row.lead)|\(baseline)|\(letters)")
    }
    for (run, box) in zip(speech.runs.runs, speech.boxes) {
        let characters = box?.characters.map { "\($0.x) \($0.width)" }.joined(separator: ",") ?? ""
        print("run|\(run.line)|\(run.bytes.lowerBound)|\(run.bytes.upperBound)|\(run.isBackwards ? 1 : 0)|\(box.map { written($0.frame) } ?? "-")|\(characters)")
    }
    print("end")
}
