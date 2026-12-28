#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedPageTests: XCTestCase {
    private let size = CGSize(width: 400, height: 240)

    private func assertDrawsAsSwift<Picture: Equatable>(_ picture: (Bool) throws -> Picture) throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let pictures = try [true, false].map { rust in
            RustHostedPage.isOn = rust
            return try picture(rust)
        }
        XCTAssertTrue(pictures[0] == pictures[1])
    }

    private func page(_ source: String, _ size: CGSize) throws -> Screen { try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:]) }

    private func counter(width: Double, height: Double) -> String {
        """
        state count = 0
        VStack(spacing: 16) {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: \(width), height: \(height)).onTap { count += 1 }
        }
        """
    }

    func testTheRustPageDrawsAsSwiftAfterPressesThatChangeItsState() throws {
        try assertDrawsAsSwift { rust in
            let screen = try page(counter(width: 400, height: 100), size)
            let data = try pictureData(screen, steps: [.click(200, 150), .wait(1), .click(200, 150), .wait(1)])
            XCTAssertEqual(screen.drawsRustPage, rust)
            XCTAssertEqual(screen.runtime.value(of: "count"), .int(2))
            return data
        }
    }

    func testARustPageInAPartOfAnotherPageDrawsAsSwiftAndTakesPresses() throws {
        try assertDrawsAsSwift { rust in
            let part = try page(counter(width: 200, height: 60), CGSize(width: 240, height: 160))
            let whole = try page("VStack { Text(\"Above\"); Media(\"screen:child\").frame(width: 240, height: 160) }", size)
            whole.embedded = { _ in part }
            let data = try pictureData(whole, steps: [.click(200, 160), .wait(1)])
            XCTAssertEqual(part.drawsRustPage, rust)
            XCTAssertEqual(part.runtime.value(of: "count"), .int(1))
            return data
        }
    }

    func testTwoRustPagesInOnePageEachKeepTheirPlaceUnderSwiftGlass() throws {
        let source = """
        ZStack {
            HStack(spacing: 0) {
                Media("screen:a").frame(width: 200, height: 160)
                Media("screen:b").frame(width: 200, height: 160)
            }
            VStack { Text("Glass").frame(width: 160, height: 30).glass(); Spacer() }.padding(44)
        }
        """
        try assertDrawsAsSwift { rust in
            let child = counter(width: 180, height: 60), half = CGSize(width: 200, height: 160)
            let parts = ["screen:a": try page(child, half), "screen:b": try page(child, half)]
            let whole = try page(source, size)
            whole.embedded = { parts[$0] }
            let data = try pictureData(whole, steps: [.click(100, 130), .wait(1), .click(300, 130), .wait(1)])
            for part in parts.values {
                XCTAssertEqual(part.drawsRustPage, rust)
                XCTAssertEqual(part.runtime.value(of: "count"), .int(1))
            }
            return data
        }
    }

    func testAChangeWithATimeMovesOnTheRustPageAsInSwift() throws {
        let source = """
        state on = false
        state far = 0
        on timed() { withAnimation(0.4) { on = !on } }
        on plain() { on = !on }
        on slide() { withAnimation(0.4) { far = far == 0 ? 60 : 0 } }
        on two() { withAnimation(0.2) { on = !on }; withAnimation(0.6) { far = 60 } }
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 60, height: 40).offset(x: on ? 200 : 20, y: 20).opacity(on ? 1 : 0.3)
            Rect().fill("#0000ff").frame(width: 60, height: 40).offset(x: 20 + far, y: 90)
            if on { Rect().fill("#00ff00").frame(width: 60, height: 40).offset(x: 20, y: 160).transition("|fade") }
        }.frame(width: 400, height: 240)
        """
        func handle(_ name: String) -> (LoomRuntime) -> Void { { _ = $0.handle(name) } }
        let spring: (LoomRuntime) -> Void = { $0.animateNextFlush(0.5, curve: .spring(response: 0.5, bounce: 0.3)); _ = $0.handle("plain") }
        for steps in [[1: handle("timed")], [1: handle("plain")], [1: spring], [1: handle("two")], [1: handle("slide"), 4: handle("slide")], [1: handle("plain"), 4: handle("timed")]] {
            try assertDrawsAsSwift { rust in
                try (0 ..< 13).map { (last: Int) -> Data in
                    let screen = try page(source, size)
                    var frame = 0
                    let picture = try captureData(size, frame: { scale in
                        steps[frame]?(screen.runtime)
                        screen.frame(self.size, scale: scale, time: 1 + Double(frame) * 0.06)
                    }, step: { _ in frame += 1; return frame <= last })
                    XCTAssertEqual(screen.drawsRustPage, rust)
                    return picture
                }
            }
        }
    }
}
#endif
