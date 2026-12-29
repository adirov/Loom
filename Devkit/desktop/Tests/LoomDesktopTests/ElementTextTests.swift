import LoomCompiler
import LoomCore
import XCTest
@testable import LoomRenderer

final class ElementTextTests: TypesetterTestCase {
    private var runtime: LoomTestPage!
    private let size = CGSize(width: 80, height: 60)

    private func open(_ source: String) throws -> Element {
        runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        return try label()
    }

    private func label() throws -> Element {
        var found: Element?
        runtime.root.forEachDescendant { if $0.kind == .text { found = $0 } }
        return try XCTUnwrap(found)
    }

    private func set(_ name: String, _ value: Value) {
        runtime.set(name, value)
        runtime.flush()
    }

    private func words(_ e: Element) -> String { type.content(e).spans.map(\.text).joined() }

    func testCodeChangesSizeAndOnlyMonoChangesTheFamily() throws {
        let e = try open("""
        VStack {
            Text(spans: [
                ["text": "wide", "code": true],
                ["text": "fixed", "code": true, "size": 18],
                ["text": "mono", "mono": true],
                ["text": "both", "code": true, "mono": true]
            ]).font(size: 16).monospaced("digits")
        }
        """)
        let faces = type.content(e).spans.map(\.face)
        XCTAssertEqual(faces.map(\.family), [Palette.system, Palette.system, Palette.monospaced, Palette.monospaced])
        XCTAssertEqual(faces.map(\.size), [15, 18, 16, 15])
        XCTAssertEqual(faces.map(\.tabular), [true, true, false, false])
    }

    func testInlineCodeAndMarkdownStillUseTheMonospacedFace() throws {
        for source in [#"Text { Span("abc").code() }"#, #"Text("`abc`").markdown(.rich)"#] {
            let e = try open("VStack { \(source).font(size: 16) }")
            let face = try XCTUnwrap(type.content(e).spans.first?.face)
            XCTAssertEqual(face.family, Palette.monospaced)
            XCTAssertEqual(face.size, 15)
        }
    }

    func testTextIsBuiltOnceForMeasuringAndDrawing() throws {
        let e = try open("VStack { Text(\"A **bold** word\").markdown() }")
        _ = type.measureText(e, maxWidth: 200)
        let kept = type.text(e)
        XCTAssertGreaterThan(kept.content.spans.count, 1)
        _ = type.measureText(e, maxWidth: 40)
        XCTAssertTrue(type.text(e, drawing: true) === kept)
        XCTAssertTrue(type.block(e, width: 200) === type.block(e, width: 200))
        XCTAssertFalse(type.block(e, width: 200) === type.block(e, width: 40))
    }

    func testChangedTextFontAndColorAreBuiltAgain() throws {
        let e = try open("""
        state word = "one"
        state side = 14
        state red = false
        VStack { VStack { Text(word) } }.font(size: side).foreground(red ? "#ff0000" : "#0000ff")
        """)
        _ = type.measureText(e, maxWidth: 200)
        XCTAssertEqual(words(e), "one")
        set("word", .string("two"))
        XCTAssertEqual(words(e), "two")
        set("side", .double(28))
        XCTAssertEqual(type.content(e).spans.first?.face.size, 28)
        XCTAssertEqual(type.content(e).tint, Ink(0, 0, 1))
        set("red", .bool(true))
        XCTAssertEqual(type.content(e).tint, Ink(1, 0, 0))
    }

    func testANewPaletteBuildsTheTextAgain() throws {
        let e = try open("VStack { Text(\"word\") }")
        _ = type.measureText(e, maxWidth: 200)
        let kept = type.text(e)
        type.palette = try Palette(file: nil, name: "Night")
        XCTAssertFalse(type.text(e) === kept)
    }

    func testAnInkForTheMomentIsNotKept() throws {
        let e = try open("VStack { Text(\"word\") }")
        _ = type.measureText(e, maxWidth: 200)
        let own = type.content(e).tint
        XCTAssertEqual(type.content(e, drawing: true, ink: Ink(1, 0, 0)).tint, Ink(1, 0, 0))
        XCTAssertEqual(type.content(e, drawing: true).tint, own)
    }

    func testRepaintingKeepsTheMeasuredLines() throws {
        let e = try open("""
        state red = false
        VStack { Text("one two three").foreground(red ? "#ff0000" : "#0000ff") }
        """)
        _ = type.measureText(e, maxWidth: 30)
        let baseline = try XCTUnwrap(type.firstBaseline(e))
        XCTAssertEqual(type.textBrokeLines(e), true)
        set("red", .bool(true))
        _ = type.content(e, drawing: true)
        XCTAssertEqual(type.firstBaseline(e), baseline)
        XCTAssertEqual(type.textBrokeLines(e), true)
    }

    func testAPictureTakesItsSizeWhenItArrives() throws {
        let folder = try temporaryFolder()
        let media = folder.appendingPathComponent("media.json")
        try JSONEncoder().encode(["photo": "photo.png"]).write(to: media)
        let images = try Images(icons: nil, media: media)
        var state: UInt32 = 0, picture = CGSize(width: 40, height: 20)
        images.probe = { _ in (state, picture) }
        type = try Typesetter(palette: Palette(file: nil, name: "light"), images: images)
        let e = try open("VStack { Text { Span(\"x\").image(\"photo\") } }")
        let empty = type.measureText(e, maxWidth: 200)
        XCTAssertNil(type.content(e).marks.first?.height)
        state = 1
        XCTAssertEqual(type.content(e).marks.first?.height, 20)
        XCTAssertGreaterThan(type.measureText(e, maxWidth: 200).width, empty.width)
        XCTAssertTrue(type.text(e) === type.text(e))
        picture = CGSize(width: 60, height: 30)
        XCTAssertEqual(type.content(e).marks.first?.height, 30)
    }

    func testSpoilersAreBuiltForEveryFrame() throws {
        let e = try open("VStack { Text(\"||MMMM||\").markdown(.rich) }")
        _ = type.measureText(e, maxWidth: 200)
        XCTAssertEqual(type.content(e, drawing: true).marks.map(\.shown), [0])
        type.spoilers.reveal(e)
        type.spoilers.time = Spoilers.duration / 2
        XCTAssertEqual(type.content(e, drawing: true).marks.map(\.shown), [0.5])
        type.spoilers.time = Spoilers.duration
        XCTAssertEqual(type.content(e, drawing: true).marks.map(\.shown), [1])
    }

    func testPlainTextThatWasDrawnConcealsTheSpoilerAgain() throws {
        let e = try open("""
        state message = "||MMMM||"
        VStack { Text(message).markdown(.rich) }
        """)
        type.spoilers.reveal(e)
        type.spoilers.time = Spoilers.duration
        XCTAssertEqual(type.content(e, drawing: true).marks.map(\.shown), [1])
        set("message", .string("NNNN"))
        _ = type.measureText(e, maxWidth: 200)
        let kept = type.text(e)
        XCTAssertTrue(type.text(e, drawing: true) === kept)
        set("message", .string("||MMMM||"))
        XCTAssertEqual(type.content(e, drawing: true).marks.map(\.shown), [0])
    }

    func testASecretStaysOutOfTheElement() throws {
        let e = try open("VStack { Text(\"\").secretText(\"phrase\") }")
        _ = type.setSecret("abandon", for: "phrase")
        _ = type.measureText(e, maxWidth: 200)
        XCTAssertEqual(words(e), "abandon")
        XCTAssertFalse(e.textLayout is ElementText)
        XCTAssertNotNil(type.firstBaseline(e))
    }

    func testAFewWidthsAreKept() throws {
        let e = try open("VStack { Text(\"a a a a a a a a\") }")
        let whole = type.measureText(e, maxWidth: 1000).width
        let text = type.text(e)
        var made = 0
        func lay(_ parts: CGFloat) { _ = text.block(width: whole / parts) { made += 1; return type.block(e, content: text.content, width: whole / parts) } }
        for parts in [1, 2, 4, 1, 2, 4] { lay(CGFloat(parts)) }
        XCTAssertEqual(made, 2)
        lay(8)
        lay(1)
        XCTAssertEqual(made, 4)
    }

    private let labels = [
        ("one two three four five six seven", ""), ("one two three four five six seven", ".lineLimit(2)"), ("one two\\nthree four-five six", ".textAlign(.center)"),
        ("**one** two `three` four _five_ six", ".markdown().textAlign(.trailing)"), ("one two three four", ".lineLimit(3).truncation(.middle)"), ("שלום one two עולם three four", ".textAlign(.natural)"),
    ]

    private func lines(_ e: Element, _ block: TextBlock, width: CGFloat) -> [[Double]] {
        let places = (0..<block.lines).map { [block.lead($0, width: Double(width), align: e.style.textAlign), Double(block.start($0)), Double(block.end($0)), block.baselines[$0], block.widths[$0]] }
        return [[Double(block.size.width), Double(block.size.height), block.truncated ? 1 : 0]] + places
    }

    private var uncut: Int { type.layouts.values.filter { !$0.truncated }.count }

    func testANewWidthMakesNewLinesOnlyWhenTheyBreakElsewhere() throws {
        for (words, look) in labels {
            let e = try open("VStack { Text(\"\(words)\")\(look) }")
            let known = uncut, whole = type.measureText(e, maxWidth: 1000).width
            var breaks: [[Int]] = [], widths = 0
            for step in 0...210 {
                let block = type.block(e, width: whole * (1.1 - CGFloat(step) / 300)), ends = (0..<block.lines).map(block.end)
                if block.truncated { break }
                widths += 1
                if ends != breaks.last { breaks.append(ends) }
            }
            XCTAssertGreaterThan(widths, breaks.count * 5, words + look)
            XCTAssertEqual(uncut - known, breaks.count, words + look)
        }
    }

    func testAKeptLayoutIsEqualToANewOneAtEveryWidth() throws {
        let fresh = try Typesetter(palette: Palette(file: nil, name: "light"), images: Images(icons: nil, media: nil))
        for (words, look) in labels + [("one two three four five", ".lineLimit(1)"), ("one two three four five", ".firstLineIndent(20)"), ("one two three four five", ".truncation(.balance)"),
                                       ("one\\ttwo three four", ""), ("extraordinarily long", ""), ("one two three four five", ".lineLimit(2).truncation(.clip)")] {
            let e = try open("VStack { Text(\"\(words)\")\(look) }")
            let whole = type.measureText(e, maxWidth: 1000).width, text = type.text(e)
            for step in 0...240 {
                let width = whole * (1.1 - CGFloat(step) / 220)
                XCTAssertEqual(lines(e, type.block(e, text, width: width), width: width), lines(e, fresh.block(e, content: text.content, width: width), width: width), "\(words)\(look) \(width)")
            }
        }
    }

    func testARestyledTextKeepsItsLines() throws {
        let e = try open("""
        state words = "one two three"
        state red = false
        VStack { Text(words).foreground(red ? "#ff0000" : "#0000ff") }
        """)
        let width = type.measureText(e, maxWidth: 1000).width, block = type.block(e, width: width), text = type.text(e)
        set("red", .bool(true))
        XCTAssertFalse(type.text(e, drawing: true) === text)
        XCTAssertTrue(type.block(e, width: width) === block)
        set("words", .string("one two four"))
        XCTAssertFalse(type.block(e, width: width) === block)
    }
}
