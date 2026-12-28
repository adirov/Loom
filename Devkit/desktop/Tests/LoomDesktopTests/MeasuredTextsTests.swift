import LoomCore
import XCTest
@testable import LoomRenderer

final class MeasuredTextsTests: XCTestCase {
    private static let questions: [[Value]] = [
        ["Hello, world", 13], ["Привет, мир", ["size": 15, "weight": "medium"]], ["שלום עולם", 14, 40], ["👩‍👧 family", ["style": "title"]],
        ["a longer text that wraps", 13, 60], ["a longer text that is cut", 13, 60, 1], ["  spaces  ", ["size": 12, "digits": true]],
        [[["text": "12", "size": 20], ["text": ".50", "size": 12]], ["weight": "semibold"]],
        [[["text": "bold ", "weight": "bold"], ["text": "and plain"]], ["style": "body", "rendered": true], 50],
    ]

    private func makeType() throws -> Typesetter {
        prepareDesktopText()
        return try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
    }

    private func answers(_ type: Typesetter) -> [Value?] {
        ["text.measure", "text.size", "text.drawingSize"].flatMap { name in
            Self.questions.map { LoomTextMeasure.hostMeasurement(name, $0, layout: type) }
        }
    }

    func testAnswersOutliveTheBlocksTheyCameFrom() throws {
        let type = try makeType(), first = answers(type)
        XCTAssertFalse(first.contains(nil))
        XCTAssertFalse(type.blocks.isEmpty)
        for _ in 0..<136 { type.sweep() }
        XCTAssertTrue(type.blocks.isEmpty)
        XCTAssertEqual(answers(type), first)
        XCTAssertTrue(type.blocks.isEmpty)
        XCTAssertEqual(answers(try makeType()), first)
    }

    func testTextsWithoutANewLetterKeepTheirShapesWhenAFontArrives() throws {
        let type = try makeType(), first = answers(type), blocks = Set(type.blocks.values.map(\.id))
        XCTAssertFalse(type.forgetShapes())
        XCTAssertEqual(Set(type.blocks.values.map(\.id)), blocks)
        XCTAssertEqual(answers(type), first)
    }

    func testTextIsMeasuredAgainWithTheFontsOfANewTheme() throws {
        let type = try makeType(), first = answers(type)
        var fonts = type.palette.fonts
        fonts["title"] = (40, "bold")
        fonts["body"] = (30, "bold")
        type.palette.adopt([:], fonts: fonts)
        let fresh = try makeType()
        fresh.palette.adopt([:], fonts: fonts)
        XCTAssertNotEqual(answers(type), first)
        XCTAssertEqual(answers(type), answers(fresh))
    }
}
