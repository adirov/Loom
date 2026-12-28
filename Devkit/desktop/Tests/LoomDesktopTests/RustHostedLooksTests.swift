#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class RustHostedLooksTests: XCTestCase {
    private let source = """
    state count = 0
    VStack(spacing: 0) {
        Text("\\(count)").frame(width: 400, height: 40)
        Text("Color").frame(width: 400, height: 40).background("#20406080").hoverColor("#ff800080").pressColor("#00a040").cornerRadius(12).onTap { count += 1 }
        Text("Slow").frame(width: 400, height: 40).background("#204060").hoverColor("#ff8000").animation(0.4).onTap { count += 1 }
        Button { HStack { Image("rest").symbol(size: 24).tint("#808080").hoverTint("#ff0000").pressTint("#0000ff"); Text("Tint").color("#808080").hoverTint("#ff0000").pressTint("#0000ff") } }.frame(width: 400, height: 40).onTap { count += 1 }
        Button { Image("rest").symbol(size: 24).hoverImage("over").pressImage("down") }.frame(width: 400, height: 40).onTap { count += 1 }
        Text("Off").frame(width: 400, height: 40).hoverColor("#ff0000").pressColor("#00ff00").disabled(true).onTap { count += 1 }
    }.frame(width: 400, height: 300, alignment: .top)
    """

    private func pictures(rust: Bool, _ steps: [Options.Step], scale: Int, in folder: URL) throws -> Data {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        RustHostedPage.isOn = rust
        let page = folder.appendingPathComponent("page.loom")
        let screen = try Screen(Options([page.path, "--icons", folder.path, "--size", "400,300"]))
        let data = try pictureData(screen, ["--scale", String(scale)], steps: steps)
        XCTAssertEqual(screen.drawsRustPage, rust)
        return data
    }

    func testARustPageShowsWhatThePointerIsOverAndHoldsAsSwift() throws {
        let folder = try temporaryFolder()
        for (name, path) in [("rest", "M0 0H24V24H0Z"), ("over", "M0 0H24V12H0Z"), ("down", "M0 0H12V24H0Z")] {
            let svg = "<svg width=\"24\" height=\"24\" viewBox=\"0 0 24 24\"><path d=\"\(path)\" fill=\"#00aa44\"/></svg>"
            try Data(svg.utf8).write(to: folder.appendingPathComponent("\(name).svg"))
        }
        try Data(source.utf8).write(to: folder.appendingPathComponent("page.loom"))
        for scale in [1, 2] {
            let bare = try pictures(rust: false, [.wait(1)], scale: scale, in: folder)
            for (row, y) in [90.0, 130, 170, 210, 250].enumerated() {
                let over: [Options.Step] = [.hover(200, y), .wait(1)], held = over + [.mouse(1, 200, y), .wait(1)]
                let cases: [(String, [Options.Step])] = [
                    ("rest", [.wait(1)]), ("over", over), ("after a rest", [.wait(3), .hover(200, y), .wait(0.1)]), ("left halfway", [.hover(200, y), .wait(0.15), .hover(200, 290), .wait(0.1)]), ("held a moment", over + [.mouse(1, 200, y), .wait(0.05)]), ("just over", [.hover(200, y), .wait(0.1)]), ("held", held),
                    ("held outside", held + [.mouse(0, 200, 290), .wait(1)]), ("let go", held + [.mouse(2, 200, y), .wait(1)]),
                    ("next", over + [.hover(200, y == 250 ? 90 : y + 40), .wait(1)]), ("gone", over + [.hover(200, 290), .wait(1)]),
                ]
                for (name, steps) in cases {
                    let swift = try pictures(rust: false, steps, scale: scale, in: folder), rust = try pictures(rust: true, steps, scale: scale, in: folder)
                    if swift != rust { XCTFail("row \(row), \(name), scale \(scale)") }
                    if name == "over", row < 4 { XCTAssertNotEqual(swift, bare, "row \(row) shows nothing") }
                }
            }
        }
    }
}
#endif
