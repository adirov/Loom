import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private struct ReferenceCaption {
    struct Line { let text: String; let ink: CGRect }
    let width: CGFloat
    let height: CGFloat
    let origins: [CGPoint]
    let texts: [String]
    static let font = NSFont.systemFont(ofSize: 15, weight: .medium)

    static func make(_ text: String, width: CGFloat, height: CGFloat) -> ReferenceCaption? {
        let w = min(560, floor(width)) - 28, h = min(72, floor(height)) - 18
        guard !text.isEmpty, w > 0, h > 0 else { return nil }
        let wrapped = text.split(separator: "\n").prefix(2).map { wrap(String($0), width: w) }
        return layout(wrapped, limit: 2, available: h) ?? layout(wrapped, limit: 1, available: h)
    }

    private static func wrap(_ text: String, width: CGFloat) -> [Line] {
        let typesetter = CTTypesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: NSColor.white]))
        let characters = text as NSString
        var lines: [Line] = []
        var offset = 0
        while offset < characters.length {
            let length = CTTypesetterSuggestLineBreak(typesetter, offset, Double(width))
            guard length > 0 else { break }
            let ink = CTLineGetImageBounds(CTTypesetterCreateLine(typesetter, CFRange(location: offset, length: length)), nil)
            if !ink.isEmpty { lines.append(Line(text: characters.substring(with: NSRange(location: offset, length: length)).trimmingCharacters(in: .whitespaces), ink: ink)) }
            offset += length
        }
        return lines
    }

    private static func layout(_ wrapped: [[Line]], limit: Int, available: CGFloat) -> ReferenceCaption? {
        var lines: [Line] = []
        for speaker in wrapped {
            lines.append(contentsOf: speaker.suffix(limit - lines.count))
            if lines.count == limit { break }
        }
        guard !lines.isEmpty else { return nil }
        let advance = lines.count == 2 ? max(20, lines[1].ink.maxY - lines[0].ink.minY + 2) : 20
        let ink = lines.enumerated().reduce(CGRect.null) { $0.union($1.element.ink.offsetBy(dx: 0, dy: -CGFloat($1.offset) * advance)) }
        let inkHeight = max(ink.height, lines.count == 2 ? 36 : 16)
        guard inkHeight <= available else { return nil }
        let width = ceil(lines.map(\.ink.width).max() ?? 0) + 28, height = ceil(inkHeight) + 18
        let baseline = (height + ink.height) / 2 + ink.minY
        return ReferenceCaption(width: width, height: height, origins: lines.enumerated().map { CGPoint(x: (width - $1.ink.width) / 2 - $1.ink.minX, y: baseline + CGFloat($0) * advance) }, texts: lines.map(\.text))
    }
}

final class TextLinesTests: XCTestCase {
    private let source = """
    import text
    state caption = ""
    state boxWidth = 0
    state boxHeight = 0
    state out = nil
    func face() = ["size": 15, "weight": "medium"]
    func wrapped(t, w) = filter(text.lines(t, face(), w), l => l.ink != nil)
    func tail(list, n) = slice(list, max(0, count(list) - n), count(list))
    func joined(a, b) = map(range(count(a) + count(b)), i => i < count(a) ? a[i] : b[i - count(a)])
    func placed(lines, available) {
        let n = count(lines)
        let a = n > 0 ? lines[0].ink : [0, 0, 0, 0]
        let b = n > 0 ? lines[n - 1].ink : [0, 0, 0, 0]
        let step = n == 2 ? max(20, a[1] + a[3] - b[1] + 2) : 20
        let shift = (n - 1) * step
        let top = min(a[1], b[1] + shift)
        let bottom = max(a[1] + a[3], b[1] + b[3] + shift)
        let tall = max(bottom - top, n == 2 ? 36 : 16)
        let w = ceil(max(a[2], b[2])) + 28
        let h = ceil(tall) + 18
        let base = (h + bottom - top) / 2 - bottom
        return n == 0 || tall > available ? nil : ["width": w, "height": h, "lines": map(range(n), i => ["text": trim(lines[i].text), "top": base + i * step - lines[i].baseline, "x": (w - lines[i].ink[2]) / 2 - lines[i].ink[0], "y": base + i * step])]
    }
    func captionLayout(t, width, height) {
        let w = min(560, floor(width)) - 28
        let h = min(72, floor(height)) - 18
        let speakers = w > 0 && h > 0 ? slice(filter(split(t, "\\n"), s => s != ""), 0, 2) : []
        let first = count(speakers) > 0 ? wrapped(speakers[0], w) : []
        let second = count(speakers) > 1 ? wrapped(speakers[1], w) : []
        let one = tail(first, 2)
        return placed(count(one) == 2 ? one : joined(one, tail(second, 2 - count(one))), h) ?? placed(count(first) > 0 ? tail(first, 1) : tail(second, 1), h)
    }
    on run(t, w, h) { out = captionLayout(t, w, h) }
    ZStack(alignment: .topLeading) {
        let shown = captionLayout(caption, boxWidth, boxHeight)
        if shown != nil {
            for l in shown.lines key l.y { Text(l.text).font(size: 15, weight: .medium).lineLimit(1).pixelSnap(false).offset(x: l.x, y: l.top).id("line-" + l.text) }
        }
    }.frame(width: 600, height: 100)
    """

    private func field(_ value: Value?, _ name: String) -> Value? {
        guard case let .record(r)? = value else { return nil }
        return r[name]
    }

    private static let captions = [
        "You: hello\nDora: good morning\nThird line", "You: one two three four five six seven", "gypsy jig, quay", "Ada: ÅÉÎ ğ ệ\nBob: .",
        "أنت: مرحبا كيف حالك اليوم يا صديقي\nسارة: صباح الخير", "王小明：早上好，今天的会议改到下午三点\n李：好的", "Дора: доброе утро, щука", "😀 party 🎉🎉\nBob: 👨‍👩‍👧‍👦", "\n\nlate", " ", "",
    ]

    func testADocumentPlacesCaptionsLikeCallCaptionPresentation() throws {
        let runtime = LoomRule(document: try LoomCompiler.compile(source), libraries: .standard, trust: .untrusted)
        var compared = 0
        for text in Self.captions {
            for (width, height) in [(560, 72), (120, 72), (80, 36), (560, 42), (300.7, 54.5), (28, 72), (560, 33)] as [(CGFloat, CGFloat)] {
                _ = runtime.handle("run", [.string(text), .double(Double(width)), .double(Double(height))])
                XCTAssertNil(try XCTUnwrap(runtime.pageSession).actionError)
                let value = runtime.value(of: "out")
                let label = "\(text.debugDescription) \(width)x\(height)"
                guard let expected = ReferenceCaption.make(text, width: width, height: height) else {
                    XCTAssertEqual(value, .null, label)
                    continue
                }
                XCTAssertEqual(field(value, "width")?.asDouble ?? 0, Double(expected.width), accuracy: 0.01, label)
                XCTAssertEqual(field(value, "height")?.asDouble ?? 0, Double(expected.height), accuracy: 0.01, label)
                let lines = field(value, "lines")?.asList ?? []
                XCTAssertEqual(lines.compactMap { field($0, "text")?.asString }, expected.texts, label)
                guard lines.count == expected.origins.count else { continue }
                for (line, origin) in zip(lines, expected.origins) {
                    XCTAssertEqual(field(line, "x")?.asDouble ?? 0, Double(origin.x), accuracy: 0.01, label)
                    XCTAssertEqual(field(line, "y")?.asDouble ?? 0, Double(origin.y), accuracy: 0.01, label)
                    compared += 1
                }
            }
        }
        XCTAssertGreaterThan(compared, 50)
    }

    func testTextsPlacedWithTheBaselineFieldDrawTheirGlyphsAtThoseOrigins() throws {
        for text in ["You: hello\nDora: good morning", "أنت: مرحبا\nسارة: صباح الخير", "王小明：早上好\n李：好的"] {
            let view = try rendered(source, width: 600, height: 100, state: ["caption": .string(text), "boxWidth": 560, "boxHeight": 72], trust: .app)
            let expected = try XCTUnwrap(ReferenceCaption.make(text, width: 560, height: 72))
            for (line, origin) in zip(expected.texts, expected.origins) {
                let element = try XCTUnwrap(view.element(id: "line-" + line))
                let box = try XCTUnwrap(view.textBox(element)), start = try XCTUnwrap(box.origins.first)
                let frame = try XCTUnwrap(view.rustPage?.rect(of: element.style.id, skipHidden: true))
                XCTAssertEqual(frame.minX + start.x, origin.x, accuracy: 0.01, line)
                XCTAssertEqual(frame.minY + start.y, origin.y, accuracy: 0.01, line)
            }
        }
    }

    func testLineRecords() throws {
        let doc = try LoomCompiler.compile("import text\nstate out = nil\non run(a, b, c) { out = text.lines(a, b, c) }\nText(\"\")")
        let runtime = LoomRule(document: doc, libraries: .standard, trust: .untrusted)
        func lines(_ a: Value, _ b: Value = 15, _ c: Value = .null) -> Value? {
            _ = runtime.handle("run", [a, b, c])
            return runtime.value(of: "out")
        }
        let wrapped = try XCTUnwrap(lines("one two three four", 15, 60)?.asList)
        XCTAssertGreaterThan(wrapped.count, 1)
        XCTAssertEqual(wrapped.compactMap { field($0, "text")?.asString }.joined(), "one two three four")
        var next = 0
        for line in wrapped {
            XCTAssertEqual(field(line, "index"), .int(next))
            next += field(line, "length")?.asInt ?? 0
            XCTAssertLessThanOrEqual(field(line, "width")?.asDouble ?? 100, 60)
        }
        let blank = try XCTUnwrap(lines("a\n\nb")?.asList)
        XCTAssertEqual(blank.map { field($0, "ink") == .null }, [false, true, false])
        XCTAssertEqual(lines(""), .list([]))
        XCTAssertEqual(lines(.string(String(repeating: "a", count: 17_000))), .null)
        let mixed = try XCTUnwrap(lines([["text": "12", "size": 30], ["text": ".5", "size": 12]])?.asList?.first)
        XCTAssertGreaterThan(field(mixed, "ink")?.asList?[3].asDouble ?? 0, 18)
    }
}
