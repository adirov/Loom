@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore
import LoomCompiler
import XCTest

final class HoverTargetTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 40) }

    private func open(_ source: String) throws -> Screen {
        let screen = try make(source)
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func highlighted(_ screen: Screen, _ x: Double) -> String? {
        screen.move(CGPoint(x: x, y: 20), held: false)
        return highlight(screen)
    }

    private func highlight(_ screen: Screen) -> String? {
        guard var result = screen.hostedPage?.observe([.string("highlighted")]) else { XCTFail("No Rust highlight state"); return nil }
        return result.isAtEnd ? nil : result.text()
    }

    private func row(_ button: String = "", _ above: String = "") -> String {
        """
        ZStack(alignment: .topLeading) {
            HStack(spacing: 0) {
                Rect().frame(width: 150, height: 40)
                HStack { Rect().frame(width: 50, height: 40) }.id("button").hoverColor(.accent).onTap {}\(button)
            }.id("row").hoverColor(.highlight).onTap {}
            \(above)
        }
        """
    }

    func testOnlyTheFrontmostViewWithAHoverColorIsHighlighted() throws {
        let screen = try open(row())
        XCTAssertEqual(highlighted(screen, 20), "row")
        XCTAssertEqual(highlighted(screen, 180), "button")
        XCTAssertEqual(highlighted(screen, 20), "row")
        screen.exit()
        XCTAssertNil(highlight(screen))
    }

    func testAViewAboveWithoutAHoverColorKeepsTheHighlight() throws {
        let screen = try open(row("", "Rect().frame(width: 200, height: 40)"))
        XCTAssertEqual(highlighted(screen, 20), "row")
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertEqual(highlighted(screen, 180), "button")
        screen.frame(size, scale: 1, time: 0.2)
        XCTAssertEqual(highlighted(screen, 20), "row")
    }

    func testADisabledViewIsSkipped() throws {
        XCTAssertEqual(highlighted(try open(row(".disabled()")), 180), "row")
    }

    func testStateContentFollowsItsOwnButton() throws {
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            HStack(spacing: 0) {
                Image("outer").hoverImage("outer over").frame(width: 100, height: 40)
                HStack { Image("inner").hoverImage("inner over").frame(width: 50, height: 40) }.onTap {}
                HStack {
                    Rect().frame(width: 50, height: 40)
                    Image("hidden").hoverImage("never").hidden(true)
                }.onTap {}
            }.onTap {}
            Rect().frame(width: 200, height: 40)
        }
        """)
        func images(_ x: Double) -> [String] {
            screen.move(CGPoint(x: x, y: 20), held: false)
            screen.frame(size, scale: 1, time: 0)
            return screen.hostedPage?.presentedArt()?.map(\.name) ?? []
        }
        XCTAssertEqual(images(20), ["outer over", "inner"])
        XCTAssertEqual(images(120), ["outer", "inner over"])
        XCTAssertEqual(images(180), ["outer over", "inner"])
    }

    func testADocumentWithoutTheModifiersIsNotSearched() throws {
        func uses(_ modifiers: String) throws -> [Bool] {
            let document = try LoomCompiler.compile("VStack { if true { Button { Image(\"face\")\(modifiers) }.onTap {} } }")
            let images = try Images(icons: nil, media: nil)
            let painter = Painter(type: Typesetter(palette: try Palette(file: nil, name: "Day"), images: images), images: images, document: document)
            return [painter.hoverColors, painter.stateContent]
        }
        XCTAssertEqual(try uses(""), [false, false])
        XCTAssertEqual(try uses(".hoverColor(.highlight)"), [true, false])
        for modifier in [".hoverImage(\"over\")", ".pressImage(\"down\")", ".hoverTint(.accent)", ".pressTint(.accent)"] {
            XCTAssertEqual(try uses(modifier), [false, true], modifier)
        }
    }
}
