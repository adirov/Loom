#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedPageTests: XCTestCase {
    func testTheRustPageDrawsAsSwiftAfterPressesThatChangeItsState() throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let size = CGSize(width: 400, height: 240)
        let source = """
        state count = 0
        VStack(spacing: 16) {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: 400, height: 100).onTap { count += 1 }
        }
        """
        let press: [Options.Step] = [.click(200, 150), .wait(1), .click(200, 150), .wait(1)]
        func picture(rust: Bool) throws -> Data {
            RustHostedPage.isOn = rust
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            let data = try pictureData(screen, steps: press)
            XCTAssertEqual(screen.drawsRustPage, rust)
            XCTAssertEqual(screen.runtime.value(of: "count"), .int(2))
            return data
        }
        XCTAssertEqual(try picture(rust: true), try picture(rust: false))
    }

    func testARustPageInAPartOfAnotherPageDrawsAsSwiftAndTakesPresses() throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let size = CGSize(width: 400, height: 240)
        let child = """
        state count = 0
        VStack {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: 200, height: 60).onTap { count += 1 }
        }
        """
        func picture(rust: Bool) throws -> Data {
            RustHostedPage.isOn = rust
            let part = try Screen(document: LoomCompiler.compile(child), title: "", size: CGSize(width: 240, height: 160), state: [:])
            let whole = try Screen(document: LoomCompiler.compile("VStack { Text(\"Above\"); Media(\"screen:child\").frame(width: 240, height: 160) }"), title: "", size: size, state: [:])
            whole.embedded = { _ in part }
            let data = try pictureData(whole, steps: [.click(200, 160), .wait(1)])
            XCTAssertEqual(part.drawsRustPage, rust)
            XCTAssertEqual(part.runtime.value(of: "count"), .int(1))
            return data
        }
        XCTAssertEqual(try picture(rust: true), try picture(rust: false))
    }

    func testTwoRustPagesInOnePageEachKeepTheirPlaceUnderSwiftGlass() throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let size = CGSize(width: 400, height: 240)
        let child = """
        state count = 0
        VStack {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: 180, height: 60).onTap { count += 1 }
        }
        """
        let source = """
        ZStack {
            HStack(spacing: 0) {
                Media("screen:a").frame(width: 200, height: 160)
                Media("screen:b").frame(width: 200, height: 160)
            }
            VStack { Text("Glass").frame(width: 160, height: 30).glass(); Spacer() }.padding(44)
        }
        """
        func picture(rust: Bool) throws -> Data {
            RustHostedPage.isOn = rust
            func part() throws -> Screen {
                try Screen(document: LoomCompiler.compile(child), title: "", size: CGSize(width: 200, height: 160), state: [:])
            }
            let parts = ["screen:a": try part(), "screen:b": try part()]
            let whole = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            whole.embedded = { parts[$0] }
            let data = try pictureData(whole, steps: [.click(100, 130), .wait(1), .click(300, 130), .wait(1)])
            for part in parts.values {
                XCTAssertEqual(part.drawsRustPage, rust)
                XCTAssertEqual(part.runtime.value(of: "count"), .int(1))
            }
            return data
        }
        XCTAssertEqual(try picture(rust: true), try picture(rust: false))
    }
}
#endif
