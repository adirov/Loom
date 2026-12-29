@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class HostedFileDragTests: DesktopStageTextTestCase {
    private let system = (add: FileDrag.add, show: FileDrag.show, draws: Desktop.drawsFrames), files = [FileManager.default.temporaryDirectory.path]
    private let part = CGRect(x: 50, y: 10, width: 30, height: 20), red: [UInt8] = [0, 0, 255, 255], blue: [UInt8] = [255, 0, 0, 255]
    private var asked: [UInt32] = [], shown: [(frame: CGRect, width: Int)] = [], isHeld = true

    override func setUp() {
        super.setUp()
        Desktop.drawsFrames = true
        FileDrag.add = { [unowned self] _ in
            asked.append(Desktop.window.id)
            return isHeld
        }
        FileDrag.show = { [unowned self] picture, frame in shown.append((frame, Int(loom_image_width(picture.id)))) }
    }

    override func tearDown() {
        (FileDrag.add, FileDrag.show, Desktop.drawsFrames) = system
        super.tearDown()
    }

    private func chat(in window: HostWindow = Desktop.main) throws -> LoomView {
        let source = """
        state taps = 0
        state secret = false
        HStack(spacing: 0) {
            Rect().fill("#ff0000").frame(width: 60, height: 40).onTap { taps += 1 }.id("photo")
            Rect().fill("#0000ff").frame(width: 40, height: 40).preventsCapture(secret)
        }
        """
        let root = LoomViewWindow(size: CGSize(width: 200, height: 120))
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 30, y: 20, width: 100, height: 40), trust: .app)
        root.root.addSubview(view)
        try window.perform {
            try DesktopStage(root, title: "Chat").show()
            stageFrames(CGSize(width: 200, height: 120), 2, step: 0)
        }
        return view
    }

    private func press() {
        mouse(0, 40, 30, 0, 0, 0)
        mouse(1, 40, 30, 0, 1, 0)
    }

    func testAFileGoesUnderThePictureThatItsViewGives() throws {
        let view = try chat(), image = try XCTUnwrap(LoomModalMorph.controlImage(view, rect: part))
        XCTAssertEqual([image.width, image.height], [30, 20])
        XCTAssertEqual([pixel(image, 2, 2), pixel(image, 27, 17)], [red, blue])
        press()
        XCTAssertTrue(view.dragFiles(files, picture: (image, part)))
        XCTAssertEqual(shown.map(\.frame), [CGRect(x: 80, y: 30, width: 30, height: 20)])
        XCTAssertEqual(shown.map(\.width), [30])
    }

    func testWithoutAPictureThePressedViewIsShown() throws {
        let view = try chat()
        press()
        XCTAssertTrue(view.dragFiles(files))
        XCTAssertEqual(shown.map(\.frame), [CGRect(x: 30, y: 20, width: 60, height: 40)])
        XCTAssertEqual(shown.map(\.width), [60])
    }

    func testAProtectedPartIsLeftOutOfThePictureAndTheRestIsNot() throws {
        let view = try chat()
        view.backgroundToken = "clear"
        for (isSecret, side) in [(true, [0, 0, 0, 0]), (false, blue)] {
            view.runtime.set("secret", .bool(isSecret))
            stageFrames(CGSize(width: 200, height: 120), step: 0)
            let image = try XCTUnwrap(LoomModalMorph.controlImage(view, rect: part))
            XCTAssertEqual([pixel(image, 2, 2), pixel(image, 27, 17)], [red, side])
        }
    }

    private func page(_ body: String) throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(body), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 32, height: 16), trust: .app)
    }

    func testAProtectedPartThatFadesOutIsLeftOut() throws {
        for (isSecret, side) in [(true, [0, 0, 0, 0]), (false, blue)] {
            let view = try page("state shows = true\nZStack { if shows { Rect().fill(\"#0000ff\").frame(width: 32, height: 16).preventsCapture(\(isSecret)).transition(\"|fade/9/linear\") } }.fillWidth().fillHeight()")
            let screen = try XCTUnwrap(view.surface as? Screen)
            view.backgroundToken = "clear"
            for shows in [true, false] {
                view.runtime.set("shows", .bool(shows))
                presentFrame(screen, view.bounds.size)
            }
            XCTAssertEqual(pixel(try XCTUnwrap(screen.picture(in: CGRect(x: 0, y: 0, width: 32, height: 16), scale: 1)), 16, 8), side)
        }
    }

    func testAProtectedPartOfAnEmbeddedDocumentIsLeftOut() throws {
        let host = try page("Media(\"child\").fillWidth().fillHeight()")
        let child = try page("HStack(spacing: 0) { Rect().fill(\"#ff0000\").frame(width: 16, height: 16) Rect().fill(\"#0000ff\").frame(width: 16, height: 16).preventsCapture() }")
        let parent = try XCTUnwrap(host.surface as? Screen), nested = try XCTUnwrap(child.surface as? Screen)
        (host.backgroundToken, child.backgroundToken) = ("clear", "clear")
        parent.embedded = { $0 == "child" ? nested : nil }
        presentFrame(parent, host.bounds.size)
        let image = try XCTUnwrap(parent.picture(in: CGRect(x: 0, y: 0, width: 32, height: 16), scale: 1))
        XCTAssertEqual(pixel(image, 4, 8), red)
        XCTAssertNotEqual(pixel(image, 24, 8), blue)
        XCTAssertNil(host.snapshotImage(scale: 1))
    }

    func testNothingIsShownWhenTheButtonIsUp() throws {
        let view = try chat(), image = try XCTUnwrap(LoomModalMorph.controlImage(view, rect: part))
        isHeld = false
        XCTAssertFalse(view.dragFiles(files, picture: (image, part)))
        XCTAssertEqual(asked, [0])
        XCTAssertTrue(shown.isEmpty)
    }

    func testALateFileIsDraggedFromTheWindowOfItsView() throws {
        let other = HostWindow(id: 7)
        Desktop.windows[7] = other
        defer {
            other.ended()
            Desktop.windows[7] = nil
        }
        let near = try chat(), far = try chat(in: other)
        for view in [near, far] { XCTAssertTrue(view.dragFiles(files, picture: (try XCTUnwrap(LoomModalMorph.controlImage(view, rect: part)), part))) }
        XCTAssertEqual(asked, [0, 7])
        XCTAssertEqual(shown.count, 2)
    }
}
