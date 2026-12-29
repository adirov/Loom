import XCTest
import LoomCore
@testable import LoomCompiler

final class DocsLineEndingTests: XCTestCase {
    private func narrow(_ text: String) -> String { text.replacingOccurrences(of: "\r\n", with: "\n") }
    private func wide(_ text: String) -> String { narrow(text).replacingOccurrences(of: "\n", with: "\r\n") }

    private struct Inspection {
        struct Posting {
            let section: Int32, weight: Float
        }
        let heads: [[String]]
        var postings = [String: [Posting]]()
        var inverse = [String: Double]()
        let vocabulary: [String]
        let surface: [(String, String)]

        init(_ index: LoomDocIndex) throws {
            var data = index.inspection()
            heads = try XCTUnwrap(data.items { $0.items { $0.text() } })
            for _ in 0 ..< (try XCTUnwrap(data.count())) {
                let word = try XCTUnwrap(data.text())
                inverse[word] = try XCTUnwrap(data.double())
                postings[word] = try XCTUnwrap(data.items(minimum: 8) { input -> Posting? in
                    guard let section = input.count(), let bits = input.count() else { return nil }
                    return Posting(section: Int32(section), weight: Float(bitPattern: UInt32(bits)))
                })
            }
            vocabulary = try XCTUnwrap(data.items { $0.text() })
            surface = try XCTUnwrap(data.items { input -> (String, String)? in
                guard let raw = input.text(), let stem = input.text() else { return nil }
                return (raw, stem)
            })
            XCTAssertTrue(data.isAtEnd)
        }
    }

    func testTheSearchIndexHasTheWeightOfEveryWordInEverySection() throws {
        var state: UInt64 = 1747
        func next(_ limit: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(limit))
        }
        let pieces = ["animate", "animated", "Animating", "list", "lists", "TextField", "text", "on-tap", "é", "e\u{301}", "crème", "cre\u{300}me", "Жизнь", "x", "a1", "status", "cities", "\u{1F642}", "chat.open", "`Row`", "boxes", "running", "\n", "|"]
        func text(_ count: Int) -> String { (0..<next(count)).map { _ in pieces[next(pieces.count)] }.joined(separator: [" ", "", "-", ", "][next(4)]) }
        let random = (0..<300).map { _ in LoomDocSection(id: "page\(next(280))/\(text(3))", title: text(5), kind: "test", names: text(4), keywords: text(4), text: text(60)) }
        for input in [LoomDocs.engineSections(libraries: .standard), random, []] {
            let index = LoomDocIndex(input)
            var seen: Set<String> = [], unique: [LoomDocSection] = []
            for section in input where seen.insert(section.id).inserted { unique.append(section) }
            XCTAssertEqual(index.sections, unique)
            let snapshot = try Inspection(index)
            let bodies: [[String]] = unique.map { LoomDocText.words($0.text) }
            let average = bodies.map { Double(max(8, $0.count)) }.reduce(0, +) / Double(max(1, bodies.count))
            var weights: [String: [Int32: Float]] = [:], forms: Set<String> = []
            for (position, section) in unique.enumerated() {
                let names = LoomDocText.words(section.names + " " + section.id), title = LoomDocText.words(section.title), keywords = LoomDocText.words(section.keywords)
                XCTAssertEqual(snapshot.heads[position], names + [""] + title)
                let norm = 1.2 * (0.25 + 0.75 * Double(max(8, bodies[position].count)) / max(1, average))
                let counts = [String: Int](bodies[position].map { ($0, 1) }, uniquingKeysWith: +)
                for word in Set(bodies[position] + names + title + keywords) {
                    let count = Double(counts[word] ?? 0)
                    var weight = count * 2.2 / (count + norm)
                    if names.contains(word) { weight += 2.4 }
                    if title.contains(word) { weight += 1.6 }
                    if keywords.contains(word) { weight += 1.3 }
                    weights[word, default: [:]][Int32(position)] = Float(weight)
                }
                for token in LoomDocText.tokens(section.text) where token.raw.utf8.count >= 5 && token.raw != token.stem { forms.insert(token.raw + " " + token.stem) }
            }
            let postings = snapshot.postings.mapValues { list in [Int32: Float](uniqueKeysWithValues: list.map { ($0.section, $0.weight) }) }
            XCTAssertEqual(postings, weights)
            XCTAssertTrue(snapshot.postings.values.allSatisfy { list in zip(list, list.dropFirst()).allSatisfy { $0.section < $1.section } })
            for (word, list) in weights {
                let count = Double(list.count)
                XCTAssertEqual(snapshot.inverse[word], log(1 + (Double(unique.count) - count + 0.5) / (count + 0.5)))
            }
            XCTAssertEqual(Set(snapshot.vocabulary), Set(weights.keys))
            XCTAssertEqual(Set(snapshot.surface.map { $0.0 + " " + $0.1 }), forms)
        }
    }

    func testNamesLoseTheMarksAroundThem() {
        XCTAssertEqual(LoomDocText.symbols("`Text`, (.font(size:)) \"éa\" ``"), ["text", "font", "éa"])
        XCTAssertEqual(LoomDocs.headingNames("`.padding`, `Row` (x), two words"), ["padding"])
        XCTAssertEqual(LoomDocs.headingNames(" .padding`, Row (x), `é`"), ["padding", "Row", "é"])
    }

    func testLinesAreTrimmedAsByFoundation() {
        let pieces = [" ", "\t", "\n", "\r", "\r\n", "\u{B}", "\u{C}", "\u{1C}", "\0", "a", "é", "e\u{301}", "\u{301}", "\u{85}", "\u{A0}", "\u{2003}", "\u{2028}", "\u{200B}", "\u{FEFF}", "🙂"]
        for first in pieces + [""] {
            for second in pieces + [""] {
                for third in ["", "word", "x y"] {
                    for text in [first + second + third, third + first + second, first + third + second, first + second + third + second + first] {
                        XCTAssertEqual(Array(LoomDocText.trimmed(text).utf8), Array(text.trimmingCharacters(in: .whitespaces).utf8), text.debugDescription)
                        XCTAssertEqual(Array(LoomDocText.trimmed(text, newlines: true).utf8), Array(text.trimmingCharacters(in: .whitespacesAndNewlines).utf8), text.debugDescription)
                    }
                }
            }
        }
    }

    func testEveryModifierIsDescribedWithCRLF() {
        let pages = LoomDocs.symbolPages.map { ($0, LoomDocs.page($0) ?? "") }
        let expected = LoomDocCatalog.parsePages(pages.map { ($0.0, narrow($0.1)) })
        let docs = LoomDocCatalog.parsePages(pages.map { ($0.0, wide($0.1)) })
        XCTAssertEqual(docs.views, expected.views)
        XCTAssertEqual(docs.modifiers, expected.modifiers)
        XCTAssertEqual(LoomDocCatalog.languageModifierDocs, expected.modifiers)
    }

    func testComponentsKeepTheirDescriptionAndAShortSnippetWithCRLF() throws {
        let table = "| Component | Call | Text |\n|---|---|---|\n| `Foo` | `Foo` | First |\n| `Bar` | `Bar` | Second |\n"
        XCTAssertEqual(LoomDocCatalog.parsePreludeTable(wide(table)), LoomDocCatalog.parsePreludeTable(table))
        XCTAssertEqual(LoomDocCatalog.parsePreludeTable(table).count, 2)

        let rows = (0..<20).map { "        Text(\"\($0)\")\n" }.joined()
        let component = "component Long() {\n    VStack {\n\(rows)    }\n}\n"
        func snippet(_ source: String) throws -> String {
            let entry = try XCTUnwrap(LoomDocCatalog.preludeEntries(from: source).first)
            guard case let .prelude(_, _, snippet) = entry.sourceLocation else { XCTFail(); return "" }
            return snippet
        }
        XCTAssertEqual(try snippet(wide(component)), try snippet(component))
        XCTAssertTrue(try snippet(component).hasSuffix("…"))
    }

    func testAFunctionLookupReturnsItsOwnLinesWithCRLF() throws {
        let page = try XCTUnwrap(LoomDocs.page("stdlib"))
        let expected = DocsStdlib.lines("split", in: narrow(page))
        XCTAssertFalse(expected.isEmpty)
        XCTAssertEqual(DocsStdlib.lines("split", in: wide(page)), expected)
        XCTAssertEqual(DocsStdlib.lines("split"), expected)
    }

    func testSearchExcerptsAndChunksAreTheSameWithCRLF() throws {
        let page = try XCTUnwrap(LoomDocs.page("text"))
        let excerpt = LoomDocText.excerpt(narrow(page), matching: ["kerning"])
        XCTAssertFalse(excerpt.isEmpty)
        XCTAssertEqual(LoomDocText.excerpt(wide(page), matching: ["kerning"]), excerpt)
        let chunks = LoomDocs.chunked(narrow(page), maxBytes: 2000)
        XCTAssertGreaterThan(chunks.count, 1)
        XCTAssertEqual(LoomDocs.chunked(wide(page), maxBytes: 2000), chunks)
    }
}
