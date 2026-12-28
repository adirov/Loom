@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class PictureSheetTests: XCTestCase {
    override func setUp() {
        let file = temporaryFile(".png")
        XCTAssertTrue(loom_host_capture(file.path, 1, 1, 1, { _, _, _, _ in }, { _, _, _, _, _, _ in }, { _, _, _, _, _ in }, { _, _, _ in }, { _ in false }), "The drawing list still holds what earlier tests painted")
    }

    func testPictureBytesAreBlueGreenRedAlphaOfEveryTexel() {
        for count: Int in [0, 1, 2, 3, 5, 31, 640, 4_097] {
            var texels: [SIMD4<UInt8>] = []
            var expected: [UInt8] = []
            for index: Int in 0 ..< count {
                let red: UInt8 = UInt8(index % 251)
                let green: UInt8 = UInt8(index % 241)
                let blue: UInt8 = UInt8(index % 239)
                let alpha: UInt8 = UInt8(index % 256)
                texels.append(SIMD4<UInt8>(red, green, blue, alpha))
                expected.append(blue)
                expected.append(green)
                expected.append(red)
                expected.append(alpha)
            }
            let bytes: [UInt8] = PictureSheet.bgra(texels)
            XCTAssertEqual(bytes, expected, "\(count) texels")
        }
    }

    private func alpha(_ body: String, _ size: CGSize, state: [String: Value] = [:], prepare: (Screen) -> Void = { _ in }) throws -> [[UInt8]] {
        let screen = try Screen(document: LoomCompiler.compile(body), title: "", size: size, state: state)
        prepare(screen)
        screen.frame(size, scale: 1, time: 0)
        let root = try XCTUnwrap(screen.runtime.root)
        guard case let .drawn(width, height, texels) = PictureSheet().draw(size, scale: 1, with: screen.painter, { canvas in
            _ = screen.painter.paint(root, size: size, background: Ink(0, 0, 0, 0), on: canvas)
        }) else { return [] }
        return (0 ..< height).map { row in (0 ..< width).map { texels[row * width + $0].w } }
    }

    private func bubble(_ tail: (String) -> String) -> String {
        """
        state shown = true
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 32, height: 32).background("#000000").cornerRadius(16)
            \(tail("""
            Path("M0 0Q0 8.5 13.5 8.5Q27 8.5 27 0Z").fill("#000000").frame(width: 27, height: 8.5).offset(x: 23, y: 23.5).pixelSnap(false)
            Circle().fill("#000000").frame(width: 23, height: 21).offset(x: 32, y: 13).blend("destinationOut")
            """))
        }.frame(width: 38, height: 32)
        """
    }

    func testAShapeCutsWhatIsUnderItAlsoInsideACondition() throws {
        XCTAssertEqual(PictureSheet.bgra([SIMD4(1, 2, 3, 4), SIMD4(5, 6, 7, 0)]), [3, 2, 1, 4, 7, 6, 5, 0])
        let size = CGSize(width: 38, height: 32)
        func view(_ body: String) -> String { "ZStack(alignment: .topLeading) { \(body) }.frame(width: 38, height: 32)" }
        let plain = try alpha(bubble(view), size)
        XCTAssertEqual(plain[27][37], 0)
        XCTAssertGreaterThan(plain[30][34], 200)
        XCTAssertGreaterThan(plain[16][16], 200)
        let nested = [
            bubble { "if shown { \(view($0)) }" },
            bubble { view("if shown { \($0) }") },
            bubble { view("if !shown { Rect() } else { if shown { \($0) } }") },
            bubble { view("for i in [0] key i { \($0) }") },
        ]
        for (index, body) in nested.enumerated() { XCTAssertEqual(try alpha(body, size), plain, "\(index)") }
        let hidden = try alpha(bubble { view("if shown { \($0) }") }, size, state: ["shown": .bool(false)])
        XCTAssertEqual(hidden[30][34], 0)
        XCTAssertGreaterThan(hidden[16][16], 200)
    }

    func testAMissingPictureIsEmptyInsideAnApp() throws {
        let size = CGSize(width: 30, height: 30)
        for body in ["Media(\"title:topic:\")", "Image(\"title:topic:\")", "Media(\"avatar:Ann Lee\")"] {
            let source = body + ".frame(width: 30, height: 30)"
            XCTAssertGreaterThan(try alpha(source, size)[15][15], 0, body)
            XCTAssertEqual(try alpha(source, size) { $0.images.host = { _, _ in nil } }[15][15], 0, body)
        }
    }
}
