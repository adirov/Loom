#if LOOM_CAPTURE
@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import XCTest

final class FramePictureTests: XCTestCase {
    private static var handed: [UInt8]?

    func testTheFrameAskedBeforeAChangeKeepsTheGlass() throws {
        try XCTSkipUnless(loom_glass_supported())
        let size = CGSize(width: 160, height: 120)
        func screen(_ source: String) throws -> Screen { try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:]) }
        var shown = try screen("ZStack(alignment: .topLeading) { Rect().fill(\"#2060d0\").frame(width: 160, height: 120) Rect().fill(\"#00000000\").frame(width: 80, height: 50).glass(radius: 10).offset(x: 40, y: 30) }.frame(width: 160, height: 120)")
        let blank = try screen("Rect().fill(\"#ffffff\").frame(width: 160, height: 120)")
        loom_host_on_frame_picture { _, width, height, pixels in FramePictureTests.handed = pixels.map { Array(UnsafeBufferPointer(start: $0, count: Int(width * height) * 4)) } }
        _ = try captureData(size, frame: { shown.frame(size, scale: $0, time: 0) }, step: { step in
            guard step == 0 else { return false }
            XCTAssertTrue(loom_host_ask_frame_picture())
            shown = blank
            return true
        })
        let frame = try XCTUnwrap(FramePictureTests.handed), outside = (60 * 160 + 130) * 4, inside = (60 * 160 + 80) * 4
        XCTAssertEqual(Array(frame[outside..<outside + 3]), [0xd0, 0x60, 0x20])
        XCTAssertNotEqual(Array(frame[inside..<inside + 3]), Array(frame[outside..<outside + 3]))
    }
}
#endif
