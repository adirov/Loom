#if LOOM_CAPTURE
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

final class HostPicturesTests: XCTestCase {
    private var pictures: LoomHostPictures!
    private var drew = false

    override func setUp() {
        super.setUp()
        drew = Desktop.drawsFrames
    }

    override func tearDown() {
        pictures = nil
        Desktop.drawsFrames = drew
        super.tearDown()
    }

    private func show(_ source: String, size: CGSize = CGSize(width: 40, height: 20)) throws -> LoomView {
        pictures = try LoomHostPictures(size: size, title: "Pictures")
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: pictures.window.root.bounds, trust: .app)
        view.autoresizingMask = [.width, .height]
        pictures.window.root.addSubview(view)
        return view
    }

    func testAViewHasAPictureWithoutAWindow() throws {
        _ = try show("Rect().fill(\"#0000ff\").fillWidth().fillHeight()")
        let image = try XCTUnwrap(pictures.picture(scale: 2))
        XCTAssertEqual([image.width, image.height], [80, 40])
        XCTAssertEqual(pixel(image, 40, 20), [255, 0, 0, 255])
    }

    func testAPressChangesTheNextPicture() throws {
        _ = try show("state on = false\nRect().fill(on ? \"#00ff00\" : \"#ff0000\").fillWidth().fillHeight().onTap { on = !on }")
        XCTAssertEqual(pixel(try XCTUnwrap(pictures.picture(scale: 1)), 20, 10), [0, 0, 255, 255])
        for kind in [LoomHostPictures.Pointer.move, .down, .up] { pictures.pointer(kind, at: CGPoint(x: 20, y: 10)) }
        XCTAssertEqual(pixel(try XCTUnwrap(pictures.picture(scale: 1)), 20, 10), [0, 255, 0, 255])
    }

    func testAResizedWindowGivesAPictureOfTheNewSize() throws {
        _ = try show("Rect().fill(\"#ff0000\").fillWidth().fillHeight()")
        XCTAssertEqual(try XCTUnwrap(pictures.picture(scale: 1)).width, 40)
        pictures.resize(to: CGSize(width: 60, height: 30))
        let image = try XCTUnwrap(pictures.picture(scale: 1))
        XCTAssertEqual([image.width, image.height], [60, 30])
        XCTAssertEqual(pixel(image, 59, 29), [0, 0, 255, 255])
    }

    func testATextHasInk() throws {
        _ = try show("Text(\"Hello\").fontSize(16).foreground(\"#000000\")", size: CGSize(width: 80, height: 30))
        let image = try XCTUnwrap(pictures.picture(scale: 1))
        let dark = stride(from: 0, to: image.pixels.count, by: 4).filter { image.pixels[$0] < 128 && image.pixels[$0 + 3] > 0 }.count
        XCTAssertGreaterThan(dark, 20)
    }

    private func red(_ image: LoomPixelImage, _ x: Int, _ y: Int) -> Bool { pixel(image, x, y) == [0, 0, 255, 255] }
    private func green(_ image: LoomPixelImage, _ x: Int, _ y: Int) -> Bool { pixel(image, x, y) == [0, 255, 0, 255] }

    func testTheWheelScrollsTheView() throws {
        _ = try show("ScrollView { VStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 40, height: 100) Rect().fill(\"#00ff00\").frame(width: 40, height: 100) } }.fillWidth().fillHeight()",
                     size: CGSize(width: 40, height: 50))
        XCTAssertTrue(red(try XCTUnwrap(pictures.picture(scale: 1)), 20, 25))
        pictures.wheel(at: CGPoint(x: 20, y: 25), dx: 0, dy: -100, precise: true)
        _ = pictures.picture(scale: 1)
        XCTAssertTrue(green(try XCTUnwrap(pictures.picture(scale: 1)), 20, 25))
    }

    func testThePointerEntersAndLeaves() throws {
        _ = try show("state hot = false\nRect().fill(hot ? \"#00ff00\" : \"#ff0000\").fillWidth().fillHeight().onHover { hot = hovering }")
        XCTAssertTrue(red(try XCTUnwrap(pictures.picture(scale: 1)), 20, 10))
        pictures.pointer(.move, at: CGPoint(x: 20, y: 10))
        XCTAssertTrue(green(try XCTUnwrap(pictures.picture(scale: 1)), 20, 10))
        pictures.pointer(.leave, at: CGPoint(x: 20, y: 10))
        XCTAssertTrue(red(try XCTUnwrap(pictures.picture(scale: 1)), 20, 10))
    }

    func testTextIsTypedIntoTheFieldThatHasTheKeyboard() throws {
        let view = try show("state name = \"\"\nVStack(alignment: .leading, spacing: 0) { TextField(\"Name\", text: $name).id(\"field\").frame(width: 120, height: 24) Text(name).id(\"shown\") }",
                            size: CGSize(width: 120, height: 60))
        _ = pictures.picture(scale: 1)
        let field = view.rect(of: try XCTUnwrap(view.element(id: "field")))
        let inside = CGPoint(x: field.midX, y: field.midY)
        for kind in [LoomHostPictures.Pointer.move, .down, .up] { pictures.pointer(kind, at: inside) }
        _ = pictures.picture(scale: 1)
        let screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertEqual((screen.drawsRustPage ? screen.rustFieldElement : screen.painter.field?.element)?.style.id, "field", "the press gave the keyboard to the field")
        XCTAssertNotEqual(pictures.keyboardSession, 0, "the field was published")
        XCTAssertEqual(screen.editorSession, pictures.keyboardSession)
        pictures.type("h\u{00E9}y")
        _ = pictures.picture(scale: 1)
        XCTAssertEqual(view.element(id: "shown")?.style.text, "h\u{00E9}y")
    }

    func testAKeyIsHeldAndReleased() throws {
        _ = try show("Rect()")
        XCTAssertTrue(pictures.key("left", modifiers: [.shift]))
        pictures.keyUp("left")
    }

    func testAnimationsFollowTheTimeOfThePicture() throws {
        _ = try show("state on = false\nRect().fill(\"#ff0000\").frame(width: 10, height: 10).offset(x: on ? 100 : 0).animation(duration: 1, curve: \"linear\").onTap { on = !on }",
                     size: CGSize(width: 120, height: 20))
        let start = 1_000.0
        XCTAssertTrue(red(try XCTUnwrap(pictures.picture(scale: 1, at: start)), 5, 5))
        for kind in [LoomHostPictures.Pointer.move, .down, .up] { pictures.pointer(kind, at: CGPoint(x: 5, y: 5)) }
        XCTAssertTrue(red(try XCTUnwrap(pictures.picture(scale: 1, at: start + 0.01)), 5, 5))
        let end = try XCTUnwrap(pictures.picture(scale: 1, at: start + 2))
        XCTAssertFalse(red(end, 5, 5))
        XCTAssertTrue(red(end, 105, 5))
    }

    func testTheScaleMayChangeBetweenPictures() throws {
        _ = try show("Rect().fill(\"#0000ff\").fillWidth().fillHeight()")
        XCTAssertEqual(try XCTUnwrap(pictures.picture(scale: 1)).width, 40)
        XCTAssertEqual(try XCTUnwrap(pictures.picture(scale: 2)).width, 80)
        XCTAssertEqual(try XCTUnwrap(pictures.picture(scale: 1)).width, 40)
    }

    func testAWindowWithoutAViewHasNoPicture() throws {
        pictures = try LoomHostPictures(size: CGSize(width: 40, height: 20), title: "Pictures")
        XCTAssertNil(pictures.picture(scale: 1))
    }

    func testOneIsAliveAtATimeAndTheNextOneStartsClean() throws {
        let (drew, window) = (Desktop.drawsFrames, RenderWindows.current)
        pictures = try LoomHostPictures(size: CGSize(width: 40, height: 20), title: "First")
        XCTAssertThrowsError(try LoomHostPictures(size: CGSize(width: 40, height: 20), title: "Second"))
        XCTAssertNotNil(LoomView.makeSurface)
        XCTAssertTrue(Desktop.drawsFrames)
        XCTAssertFalse(RenderWindows.current === window)
        pictures = nil
        XCTAssertEqual(Desktop.drawsFrames, drew)
        XCTAssertTrue(RenderWindows.current === window)
        _ = try show("Rect().fill(\"#0000ff\").fillWidth().fillHeight()")
        XCTAssertEqual(pixel(try XCTUnwrap(pictures.picture(scale: 1)), 20, 10), [255, 0, 0, 255])
    }

    func testAnUnknownKeyIsRefused() throws {
        _ = try show("Rect()")
        XCTAssertFalse(pictures.key("nonsense"))
        XCTAssertTrue(pictures.key("escape"))
    }
}
#endif
