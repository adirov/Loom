#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedPointerTests: XCTestCase {
    func testTheRustPageTakesThePointerAndSwiftKeepsThePresses() throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let size = CGSize(width: 400, height: 300)
        let source = """
        state count = 0
        state other = 0
        VStack(spacing: 0) {
            Text("\\(count) \\(other)").frame(width: 400, height: 60)
            Text("Press").frame(width: 400, height: 60).background(.gray).pressColor(.red).onTap { count += 1 }
            Text("Off").frame(width: 400, height: 60).pressColor(.red).disabled(true)
            Text("Row").frame(width: 400, height: 60).cursor("pointingHand").onTap { other += 1 }
        }.frame(width: 400, height: 300, alignment: .top)
        """
        let points: [Double] = [30, 90, 150, 210, 270]
        func run(rust: Bool) throws -> [String] {
            RustHostedPage.isOn = rust
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            var cursors: [String] = []
            for y in points {
                _ = try pictureData(screen, steps: [.hover(200, y), .wait(1)])
                XCTAssertEqual(screen.drawsRustPage, rust)
                screen.move(CGPoint(x: 200, y: y), held: false)
                cursors.append(String(describing: screen.shownCursor))
            }
            if rust {
                let press: [Value] = [.int(0), .double(200), .double(90), .int(1)]
                let cancel: [Value] = [.int(7)]
                let down = try XCTUnwrap(screen.hostedPage?.send([press], at: CGPoint(x: 200, y: 90), modifiers: 0))
                XCTAssertEqual(Array(down[5 ..< 10]), [1, 0, 0, 0, 1])
                XCTAssertNotEqual(Array(down[10 ..< 14]), [255, 255, 255, 255])
                let lifted = try XCTUnwrap(screen.hostedPage?.send([cancel], at: .zero, modifiers: 0))
                XCTAssertEqual(Array(lifted[5 ..< 14]), [1, 0, 0, 0, 1, 255, 255, 255, 255])
                let off: [Value] = [.int(0), .double(200), .double(150), .int(1)]
                let refused = try XCTUnwrap(screen.hostedPage?.send([off], at: CGPoint(x: 200, y: 150), modifiers: 0))
                XCTAssertEqual(Array(refused[5 ..< 9]), [0, 0, 0, 0])
                _ = screen.hostedPage?.send([cancel], at: .zero, modifiers: 0)
            }
            _ = try pictureData(screen, steps: [.click(200, 90), .wait(1), .click(200, 210), .wait(1)])
            XCTAssertEqual(screen.runtime.value(of: "count"), .int(1))
            XCTAssertEqual(screen.runtime.value(of: "other"), .int(1))
            return cursors
        }
        XCTAssertEqual(try run(rust: true), try run(rust: false))
    }
}
#endif
