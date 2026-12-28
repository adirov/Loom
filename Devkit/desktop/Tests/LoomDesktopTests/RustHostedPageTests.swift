#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RustHostedPageTests: XCTestCase {
    private let size = CGSize(width: 400, height: 240)

    private func open(_ source: String, _ size: CGSize, _ parts: [String: Screen] = [:], libraries: LoomLibraries = .standard) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source, libraries: libraries), title: "", size: size, state: [:], libraries: libraries)
        screen.embedded = { parts[$0] }
        return screen
    }

    private func compare(_ message: String = "", _ picture: (Bool) throws -> (Data, pages: [Screen], count: Int)) throws {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        let shown = try [true, false].map { rust in
            RustHostedPage.isOn = rust
            let (data, pages, count) = try picture(rust)
            for page in pages {
                XCTAssertEqual(page.drawsRustPage, rust, message)
                XCTAssertEqual(page.runtime.value(of: "count"), .int(count), message)
            }
            return data
        }
        XCTAssertEqual(shown[0], shown[1], message)
    }

    private func counter(_ width: Int) -> String {
        """
        state count = 0
        VStack {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: \(width), height: 60).onTap { count += 1 }
            if count == 0 { Text("Leaves").transition("fade/3/linear|fade/3/linear") }
        }
        """
    }

    func testTheRustPageDrawsAsSwiftAfterPressesThatChangeItsState() throws {
        let source = """
        state count = 0
        VStack(spacing: 16) {
            Text("Pressed \\(count) times")
            Button("Press me").frame(width: 400, height: 100).onTap { count += 1 }
        }
        """
        try compare { _ in
            let screen = try open(source, size)
            return (try pictureData(screen, steps: [.click(200, 150), .wait(1), .click(200, 150), .wait(1)]), [screen], 2)
        }
    }

    func testARustPageInAPartOfAnotherPageDrawsAsSwiftAndTakesPresses() throws {
        try compare { _ in
            let part = try open(counter(200), CGSize(width: 240, height: 160))
            let whole = try open("VStack { Text(\"Above\"); Media(\"screen:child\").frame(width: 240, height: 160) }", size, ["screen:child": part])
            return (try pictureData(whole, steps: [.click(200, 160), .wait(1)]), [part], 1)
        }
    }

    func testARustPageThatIsTurnedScaledFadedBlendedOrRoundedDrawsAsSwiftAndTakesPresses() throws {
        let looks = [(".rotation(90)", 180, 190), (".scale(1.4)", 280, 145), (".scale(x: 1.3, y: 0.7)", 285, 135), (".opacity(0.6)", 200, 140), (".blend(\"multiply\")", 200, 140), (".cornerRadius(topLeading: 40, bottomTrailing: 20).scale(1.2).opacity(0.7)", 200, 140),
                     (".offset(x: 13.3, y: 7.7).scale(0.83).rotation(20).opacity(0.7).blend(\"multiply\")", 200, 140), (".cornerRadius(20).frame(width: 210, height: 126).background(.white).cornerRadius(60).clip().offset(x: on ? 0 : 30).animation(duration: 4, curve: \"linear\").onAppear { on = true }", 200, 140), (".opacity(on ? 1 : 0.2).scale(on ? 1 : 0.6).animation(duration: 4, curve: \"linear\").onAppear { on = true }", 200, 135)]
        for (look, x, y) in looks {
            try compare(look) { _ in
                let part = try open(counter(180), CGSize(width: 200, height: 120))
                let whole = try open("state on = false\nZStack { Rect().fill(\"#80C0A0\").frame(width: 120, height: 240); Media(\"screen:child\").frame(width: 200, height: 120)\(look) }", size, ["screen:child": part])
                return (try pictureData(whole, steps: [.click(Double(x), Double(y)), .wait(1)]), [part], 1)
            }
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
        try compare { _ in
            let parts = try ["screen:a", "screen:b"].map { ($0, try open(counter(180), CGSize(width: 200, height: 160))) }
            let whole = try open(source, size, Dictionary(uniqueKeysWithValues: parts))
            return (try pictureData(whole, steps: [.click(100, 130), .wait(1), .click(300, 130), .wait(1)]), parts.map(\.1), 1)
        }
    }

    func testAChangeWithATimeMovesOnTheRustPageAsInSwift() throws {
        var room = 0
        let libraries = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("room", [], access: .app, summary: "")])]).merged(with: .standard)
        libraries.implement("app.room") { _ in .int(room) }
        let source = """
        import app
        state count = 0
        state on = false
        state far = 0
        on timed() { withAnimation(0.4) { on = !on } }
        on plain() { on = !on }
        on slide() { withAnimation(0.4) { far = far == 0 ? 60 : 0 } }
        on two() { withAnimation(0.2) { on = !on }; withAnimation(0.6) { far = 60 } }
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 60, height: 40).offset(x: on ? 200 : 20, y: 20).opacity(on ? 1 : 0.3)
            Rect().fill("#0000ff").frame(width: 60, height: 40).offset(x: 20 + far + app.room(), y: 90)
            if on { Rect().fill("#00ff00").frame(width: 60, height: 40).offset(x: 20, y: 160).transition("|fade") }
        }.frame(width: 400, height: 240)
        """
        for steps in [[1: "timed"], [1: "plain"], [1: "spring"], [1: "two"], [1: "slide", 4: "slide"], [1: "plain", 4: "timed"], [1: "refresh"], [1: "timed refresh"]] {
            for last in 0 ..< 13 {
                try compare("\(steps) \(last)") { _ in
                    room = 0
                    let screen = try open(source, size, libraries: libraries)
                    var frame = 0
                    return (try captureData(size, frame: { scale in
                        let runtime = screen.runtime, step = steps[frame] ?? ""
                        if step == "spring" { runtime.animateNextFlush(0.5, curve: .spring(response: 0.5, bounce: 0.3)) }
                        _ = runtime.handle(step == "spring" ? "plain" : step == "timed refresh" ? "timed" : step)
                        if step.hasSuffix("refresh") { room = 60; runtime.animateNextFlush(0.4); runtime.refreshEnvironment() }
                        screen.frame(self.size, scale: scale, time: 1 + Double(frame) * 0.06)
                    }, step: { _ in frame += 1; return frame <= last }), [screen], 0)
                }
            }
        }
    }
}
#endif
