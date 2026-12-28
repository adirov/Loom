#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedPointerTests: XCTestCase {
    func testRustOwnsImmediateAndRetiredPresses() throws {
        let was = RustHostedPage.isOn
        RustHostedPage.isOn = true
        defer { RustHostedPage.isOn = was }
        for behavior in ["", ".tapOnPress()"] {
            let source = """
            state live = true
            on retire() { live = false }
            if live { Rect().fill(.gray).frame(width: 100, height: 60)\(behavior).onTap { emit("chosen") } }
            else { Rect().fill(.red).frame(width: 100, height: 60).onTap { emit("other") } }
            """
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 100, height: 60), state: [:])
            let p = CGPoint(x: 50, y: 30)
            var calls: [String] = []
            screen.emitted = { name, _ in calls.append(name); return true }
            _ = try pictureData(screen, steps: [.wait(1)])
            XCTAssertTrue(screen.drawsRustPage)
            screen.down(p, button: 0, clicks: 1, modifiers: 0)
            screen.up(p, button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(calls, ["chosen"])
            screen.down(p, button: 0, clicks: 1, modifiers: 0)
            XCTAssertTrue(screen.send("retire"))
            _ = try pictureData(screen, steps: [.wait(1)])
            screen.up(p, button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(calls, behavior.isEmpty ? ["chosen"] : ["chosen", "chosen"])
            XCTAssertTrue(screen.drawsRustPage)
        }
    }

    func testTheRustPageTakesThePointerAndSwiftKeepsThePresses() throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let size = CGSize(width: 400, height: 300)
        let source = """
        state count = 0
        state other = 0
        on ping() { emit("check") }
        VStack(spacing: 0) {
            Text("\\(count) \\(other)").frame(width: 400, height: 60)
            Text("Press").frame(width: 400, height: 60).background(.gray).pressColor(.red).onTap { count += 1 }
            Text("Off").frame(width: 400, height: 60).pressColor(.red).disabled(true)
            Text("Row").frame(width: 400, height: 60).cursor("pointingHand").onTap { other += 1; emit("check") }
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
            if rust {
                var direct: [Bool] = []
                screen.emitted = { [weak screen] _, _ in direct.append(screen?.runtime.isHandlingDirectInput == true); return true }
                screen.hostedPointer([[.int(0), .int(200), .int(210), .int(1)]], at: .zero, modifiers: 0)
                screen.hostedPointer([[.int(1), .int(200), .int(210), .null, .bool(false)]], at: .zero, modifiers: 0)
                XCTAssertTrue(screen.send("ping"))
                XCTAssertEqual(direct, [true, false])
                XCTAssertFalse(screen.runtime.isHandlingDirectInput)
            }
            return cursors
        }
        XCTAssertEqual(try run(rust: true), try run(rust: false))
    }
}
#endif
