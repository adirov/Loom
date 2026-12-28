#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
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

    private func pictures(rust: Bool, _ steps: [Options.Step], scale: Int, in folder: URL, icons: URL? = nil) throws -> Data {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        RustHostedPage.isOn = rust
        let page = folder.appendingPathComponent("page.loom")
        let screen = try Screen(Options([page.path, "--icons", (icons ?? folder).path, "--size", "400,300"]))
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

    func testIconsOfFilesAndOfASetHaveTheirOwnSizeAndColorsAsInSwift() throws {
        let folder = try temporaryFolder(), set = folder.appendingPathComponent("icons.lvt")
        let drawings = [
            ("wide", ##"<svg width="30" height="20" viewBox="0 0 30 20"><rect width="15" height="20" fill="#00aa44"/><rect x="15" width="15" height="20" fill="currentColor"/></svg>"##),
            ("small", ##"<svg width="12" height="16" viewBox="0 0 12 16"><path d="M0 0H12V8H0Z" fill="currentColor"/></svg>"##),
        ]
        for (name, svg) in drawings { try Data(svg.utf8).write(to: folder.appendingPathComponent("\(name).svg")) }
        try Data(LoomVectorTable.encode(drawings.map { ($0.0, try LoomSVG.compile($0.1).vector) })).write(to: set)
        let source = """
        VStack(spacing: 0) {
            HStack { Image("wide"); Text("a"); Image("small").color("#ff0000") }
            ZStack { Text("Row") }.frame(width: 300, height: 72).background("surface").reveal(trailing: [["id": "a", "title": "Archive", "icon": "wide"], ["id": "b", "title": "Mute", "icon": "small", "iconColor": "#ffcc00"]]) { }
        }.frame(width: 300, height: 120, alignment: .bottom)
        """
        let size = CGSize(width: 300, height: 120), p = CGPoint(x: 150, y: 80)
        hold(RustHostedPage.isOn, false) { RustHostedPage.isOn = $0 }
        for icons in [folder, set] {
            let images = try Images(icons: icons, media: nil), screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], images: images)
            for (name, width, height) in [("wide", 30.0, 20.0), ("small", 12, 16)] {
                let picture = images.pageImage(name, mode: "", size: .zero, scale: 1, current: Ink(rgba: 0xffffffff), painter: screen.painter)
                XCTAssertEqual([picture.width, picture.height], [width, height], "\(name), \(icons.lastPathComponent)")
                XCTAssertNotEqual(picture.id, 0)
            }
            func picture(rust: Bool, scale: Double, wheels: Int) throws -> Data {
                RustHostedPage.isOn = rust
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], images: Images(icons: icons, media: nil))
                return try film(screen, size, scale, steps: 90) { step in
                    XCTAssertEqual(screen.drawsRustPage, rust)
                    guard step > 0, step <= wheels else { return }
                    if rust {
                        let wheel: [Value] = [.int(3), .double(150), .double(80), .double(step < 6 ? -24 : 0), .double(0), .int(step < 6 ? 0 : 8), .int(0), .bool(true), .int(0), .bool(true)]
                        screen.hostedPointer([wheel], at: p, modifiers: 0)
                    } else if step < 6 { screen.scroll(p, dx: -24, dy: 0, precise: true) } else { _ = screen.lift() }
                }
            }
            for scale in [1.0, 2] {
                var shown: Set<Data> = []
                for wheels in [0, 3, 6] {
                    let swift = try picture(rust: false, scale: scale, wheels: wheels), rust = try picture(rust: true, scale: scale, wheels: wheels)
                    if swift != rust { XCTFail("\(wheels) wheels, \(icons.lastPathComponent), scale \(scale)") }
                    shown.insert(swift)
                }
                XCTAssertEqual(shown.count, 3)
            }
        }
    }
}
#endif
