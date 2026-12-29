@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class ScenePictureTests: XCTestCase {
    private var folder = URL(fileURLWithPath: "")

    override func setUpWithError() throws {
        folder = try temporaryFolder()
        try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAAD0lEQVR4nGNgYGD4//8/AAYBAv4CsjmuAAAAAElFTkSuQmCC")).write(to: folder.appendingPathComponent("two.png"))
        try Data(#"{"two": "two.png", "lost": "lost.png"}"#.utf8).write(to: folder.appendingPathComponent("media.json"))
    }

    private func shot(_ view: String) throws -> Data {
        let page = folder.appendingPathComponent("page.loom"), picture = folder.appendingPathComponent("out.png")
        try Data((view + ".frame(width: 64, height: 32)").utf8).write(to: page)
        let options = try Options([page.path, "--media", folder.appendingPathComponent("media.json").path, "--size", "64x32", "--scale", "1", "--shot", picture.path])
        XCTAssertTrue(try Desktop.run(Screen(options), options))
        return try Data(contentsOf: picture)
    }

    private func scene(_ maps: String) -> String {
        let nodes = "Light(.ambient, intensity: 1); Mesh(.plane).size([4, 1, 2]).rotation([90, 0, 0]).material(.gloss(\(maps)))"
        return "Scene3D(camera: .ortho(size: 2, position: [0, 0, 10], target: [0, 0, 0]), background: \"#336699\", linear: true) { \(nodes) }"
    }

    func testAPictureOfTheMediaLiesOnAGlossySurface() throws {
        let halves = try shot("HStack(spacing: 0) { Rect().fill(\"#000000\").frame(width: 32, height: 32); Rect().fill(\"#ffffff\").frame(width: 32, height: 32) }")
        let picture = "[\"asset\": \"two\", \"filter\": \"nearest\"]"
        XCTAssertEqual(try shot(scene("\"#ffffff\", texture: \(picture)")), halves)
        XCTAssertEqual(try shot(scene("\"#000000\", emissive: \(picture)")), halves)
        XCTAssertEqual(try shot(scene("\"#ffffff\", texture: \"lost\"")), try shot("Rect().fill(\"#336699\")"))
    }

    func testAPictureOfTheThemeLiesOnAGlossySurface() throws {
        prepareDesktopText()
        let size = CGSize(width: 64, height: 32)
        func pixels(_ name: String) throws -> [UInt8] {
            let source = scene("\"#ffffff\", texture: [\"asset\": \"\(name)\", \"filter\": \"nearest\"]") + ".frame(width: 64, height: 32)"
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            screen.images.wear(icons: nil, pictures: { $0 == "resource:two.png" ? ([0, 0, 0, 255, 255, 255, 255, 255], 2, 1) : nil })
            let picture = try XCTUnwrap(TestPNG.decode(pictureData(screen, ["--scale", "1"])))
            return picture.rgba
        }
        let known = try pixels("resource:two.png"), lost = try pixels("resource:lost.png")
        XCTAssertEqual(Array(known.prefix(4)), [0, 0, 0, 255])
        XCTAssertEqual(Array(known.suffix(4)), [255, 255, 255, 255])
        XCTAssertEqual(lost, (0 ..< 64 * 32).flatMap { _ in lost.prefix(4) })
        XCTAssertNotEqual(lost, known)
    }
}
