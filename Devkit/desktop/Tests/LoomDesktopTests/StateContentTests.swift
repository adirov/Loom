@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class StateContentTests: XCTestCase {
    private let over = ["--hover", "80,25"], away = ["--hover", "2,2"]

    private func shot(_ text: String, _ button: String = "", _ steps: [String] = []) throws -> Data {
        let source = "VStack { Button { \(text) }.fillWidth().fillHeight().background(.card)\(button).onTap {} }.padding(8).fillWidth().fillHeight()"
        return try pictureData(source, CGSize(width: 160, height: 50), steps)
    }

    func testTextTakesTheHoverTintOfItsButton() throws {
        let plain = try shot("Text(\"Title\")"), red = try shot("Text(\"Title\").color(\"#FF0000\")")
        XCTAssertNotEqual(plain, red)
        let text = "Text(\"Title\").hoverTint(\"#FF0000\")"
        XCTAssertEqual(try shot(text), plain)
        XCTAssertEqual(try shot(text, "", over), red)
        XCTAssertEqual(try shot(text, "", over + away), plain)
    }

    func testASpanWithAColorAndALinkKeepTheirs() throws {
        for own in ["\"color\": \"#00AA00\"", "\"link\": \"https://example.com\""] {
            let spans = "Text(spans: [[\"text\": \"One \"], [\"text\": \"two\", \(own)]])"
            let hovered = try shot(spans + ".hoverTint(\"#FF0000\")", "", over)
            XCTAssertEqual(hovered, try shot(spans + ".color(\"#FF0000\")", "", over), own)
            XCTAssertNotEqual(hovered, try shot(spans, "", over), own)
            XCTAssertNotEqual(hovered, try shot("Text(\"One two\").color(\"#FF0000\")", "", over), own)
        }
    }

    func testACounterKeepsItsColor() throws {
        let text = "Text(\"12\").counter()"
        XCTAssertEqual(try shot(text + ".hoverTint(\"#FF0000\")", "", over), try shot(text))
    }

    func testADisabledButtonKeepsItsContent() throws {
        let text = "Text(\"Title\").hoverTint(\"#FF0000\")"
        XCTAssertEqual(try shot(text, ".disabled()", over), try shot(text, ".disabled()"))
    }

    func testAPressTintsTextAndAStateImageKeepsItsOwnTint() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        Button { Image("rest").tint("#00FF00").hoverImage("over").hoverTint("#FF0000").pressTint("#0000FF"); Text("Title").pressTint("#0000FF") }.onTap {}
        """))
        let images = try Images(icons: nil, media: nil), palette = try Palette(file: nil, name: "Day")
        let painter = Painter(type: Typesetter(palette: palette, images: images), images: images, document: runtime.document)
        var image: Element?, text: Element?, button: Element? = runtime.root
        runtime.root.forEachDescendant {
            if $0.kind == .image { image = $0 }
            if $0.kind == .text { text = $0 }
            if $0.kind == .button { button = $0 }
        }
        let e = try XCTUnwrap(image), green = Ink(0, 1, 0), blue = Ink(0, 0, 1)
        XCTAssertEqual(painter.face(e, "rest"), .init(name: "rest", tint: green))
        painter.hoverContent = button
        XCTAssertEqual(painter.face(e, "rest"), .init(name: "over", tint: green))
        painter.pressed = button
        XCTAssertEqual(painter.face(e, "rest"), .init(name: "rest", tint: blue))
        XCTAssertEqual(painter.state(of: try XCTUnwrap(text))?.tint, blue)
    }
}
