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

    func testASamplePictureOfARustPageShowsViewsAtRestAndNotTheirFirstFrame() throws {
        let folder = try temporaryFolder()
        let source = """
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40).background("#204060").keyframes(opacity: [0, 1], duration: 1)
            Rect().frame(width: 200, height: 40).background("#ff8000").keyframes(opacity: [0, 1], duration: 1, repeat: true)
        }.frame(width: 400, height: 300, alignment: .top)
        """
        let page = folder.appendingPathComponent("page.loom")
        try Data(source.utf8).write(to: page)
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        func picture(rust: Bool, fixture: Bool) throws -> Data {
            RustHostedPage.isOn = rust
            let screen = try Screen(Options([page.path, "--size", "400,300"] + (fixture ? ["--fixture"] : [])))
            let data = try pictureData(screen, ["--scale", "1"], steps: [])
            XCTAssertEqual(screen.drawsRustPage, rust)
            return data
        }
        let atRest = try picture(rust: true, fixture: true)
        XCTAssertEqual(atRest, try picture(rust: false, fixture: true))
        XCTAssertNotEqual(atRest, try picture(rust: true, fixture: false))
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

    func testARowOfAHostedPageIsDraggedOnceAsInSwift() throws {
        let source = """
        state rows = ["#d94a4a", "#4a90d9", "#3fa35b"]
        state log = ""
        func moved(l, from, to) {
            let rest = slice(l, 0, from) + slice(l, from + 1, count(l))
            return slice(rest, 0, to) + [l[from]] + slice(rest, to, count(rest))
        }
        VStack(spacing: 0) {
            for c in rows key c { ZStack { }.frame(width: 200, height: 30).background(c) }.onMove { rows = moved(rows, from, to); log = log + "\\(from)>\\(to) " }
            Text(log).frame(height: 20)
        }.frame(width: 200, height: 110)
        """
        let size = CGSize(width: 200, height: 110), document = try LoomCompiler.compile(source)
        hold(RustHostedPage.isOn, false) { RustHostedPage.isOn = $0 }
        func pictures(rust: Bool, moves: String, end: @escaping (Screen) -> Void) throws -> [Data] {
            RustHostedPage.isOn = rust
            return try ([2, 8, 20, 22, 26] + Array(30...50) + [60]).map { steps in
                let screen = try Screen(document: document, title: "", size: size, state: [:])
                let picture = try film(screen, size, 1, steps: steps) { step in
                    if step > 0 { XCTAssertEqual(screen.drawsRustPage, rust, "\(step)") }
                    switch step {
                    case 1: screen.down(CGPoint(x: 50, y: 15), button: 0, clicks: 1, modifiers: 0)
                    case 2...16: screen.move(CGPoint(x: 50, y: 15 + Double(step - 1) * 3.5), held: true)
                    case 20: end(screen)
                    default: break
                    }
                    if step == 16 { XCTAssertTrue(screen.isReordering) }
                }
                if steps == 60 {
                    XCTAssertEqual(screen.runtime.value(of: "log"), .string(moves))
                    XCTAssertNil(screen.reorder)
                }
                return picture
            }
        }
        func pressAgain(_ screen: Screen) {
            for y in [15.0, 45] { screen.down(CGPoint(x: 50, y: y), button: 0, clicks: 1, modifiers: 0) }
            screen.move(CGPoint(x: 50, y: 15), held: true)
            screen.up(CGPoint(x: 50, y: 15), button: 0, clicks: 1, modifiers: 0)
        }
        let ends: [(String, (Screen) -> Void)] = [("1>0 ", pressAgain), ("0>2 ", { $0.up(CGPoint(x: 50, y: 67.5), button: 0, clicks: 1, modifiers: 0) }), ("", { $0.key("escape", modifiers: 0) }), ("", { $0.cancelReorder() })]
        for (moves, end) in ends {
            let swift = try pictures(rust: false, moves: moves, end: end)
            XCTAssertGreaterThan(Set(swift).count, moves.isEmpty ? 2 : 4)
            XCTAssertEqual(swift, try pictures(rust: true, moves: moves, end: end))
        }
    }

    func testIconsWithAPlateOrTurnedLookAsInSwift() throws {
        let folder = try temporaryFolder()
        let svg = ##"<svg width="18" height="12" viewBox="0 0 18 12"><path d="M0 0H18V4H6V12H0Z" fill="currentColor"/><rect x="12" y="8" width="6" height="4" fill="#00aa44"/></svg>"##
        try Data(svg.utf8).write(to: folder.appendingPathComponent("mark.svg"))
        let looks = [
            "square": ##""plate": "square:#3478f6:3:24""##, "round": ##""plate": "round:accent:2:24", "tint": "#ffffff""##, "circle": ##""plate": "circle:#ff9500:1:24", "tint": "#00000080""##,
            "both": ##""plate": "square:#ffffff:3:24", "tint": "#ff0000", "mirror": true, "flip": true"##, "flipped": ##""flip": true"##, "mirrored": ##""mirror": true, "tint": "#ff0000""##,
        ]
        try Data("{\(looks.map { ##""\##($0)": {"file": "mark.svg", \##($1)}"## }.joined(separator: ", "))}".utf8).write(to: folder.appendingPathComponent("icons.json"))
        hold(RustHostedPage.isOn, false) { RustHostedPage.isOn = $0 }
        func picture(_ body: String, rust: Bool, scale: Double) throws -> Data {
            RustHostedPage.isOn = rust
            let screen = try Screen(document: LoomCompiler.compile("ZStack { \(body) }.frame(width: 80, height: 60)"), title: "", size: CGSize(width: 80, height: 60), state: [:], images: Images(icons: folder, media: nil))
            return try film(screen, CGSize(width: 80, height: 60), scale, steps: 1) { _ in XCTAssertEqual(screen.drawsRustPage, rust) }
        }
        func pixels(_ picture: Data, _ scale: Double) throws -> [UInt8] {
            try capturedPixels(picture, byteCount: Int(80 * scale) * Int(60 * scale) * 4) { read in _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() } }
        }
        for scale in [1.0, 2] {
            let empty = try picture("Rect().frame(width: 0, height: 0)", rust: false, scale: scale)
            for name in looks.keys.sorted() {
                for side in ["flipped", "mirrored"].contains(name) ? [0, 36] : [0, 36, 48] {
                    let body = "Image(\"\(name)\")" + (side == 0 ? "" : ".frame(width: \(side), height: \(side))")
                    let swift = try picture(body, rust: false, scale: scale), rust = try picture(body, rust: true, scale: scale)
                    XCTAssertNotEqual(rust, empty, "\(body) is empty")
                    if ["round", "circle"].contains(name) {
                        let (a, b) = try (pixels(swift, scale), pixels(rust, scale))
                        XCTAssertLessThanOrEqual(zip(a, b).map { abs(Int($0) - Int($1)) }.max() ?? 255, 32, "\(body), scale \(scale)")
                    } else {
                        XCTAssertEqual(rust, swift, "\(body), scale \(scale)")
                    }
                }
            }
        }
    }
}
#endif
