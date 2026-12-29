#if DEBUG
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class WindowWheelTests: XCTestCase {
    private let size = CGSize(width: 300, height: 400)
    private let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../Tests/Fixtures/window-wheel").standardizedFileURL

    private func rows(_ e: Element, in clip: CGRect, into rows: inout [String]) {
        var clip = clip
        if e.kind.isScroll { clip = clip.intersection(e.layoutFrameInRoot) }
        for child in e.children {
            let f = child.layoutFrameInRoot
            let seen = f.intersection(clip)
            if child.kind == .rect, !seen.isNull, seen.width > 0, seen.height > 0 {
                rows.append(String(format: "%.0fx%.0f@%.1f,%.1f", f.width, f.height, f.minX, f.minY))
            }
            self.rows(child, in: clip, into: &rows)
        }
    }

    func testTheWheelOfTheWindowMovesTheRowsAsTheRustEngineDoes() throws {
        let source = try String(contentsOf: folder.appendingPathComponent("page.loom"), encoding: .utf8)
        let events = try String(contentsOf: folder.appendingPathComponent("events.txt"), encoding: .utf8)
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        let rolls = Screen.rollsWheel
        defer { Screen.rollsWheel = rolls }
        var time = 0.0; screen.clock.uptime = { time }
        screen.frame(size, scale: 1, time: time)
        for (line, row) in events.split(separator: "\n").enumerated() {
            let parts = row.components(separatedBy: " : ")
            let fields = parts[0].split(separator: " ").map { Double($0)! }
            time = fields[0]
            let consumed = screen.scroll(CGPoint(x: fields[1], y: fields[2]), dx: fields[3], dy: fields[4], precise: fields[5] == 1)
            screen.frame(size, scale: 1, time: time)
            screen.wakeHostedPage()
            var visible: [String] = []
            rows(screen.runtime.root, in: CGRect(origin: .zero, size: size), into: &visible)
            XCTAssertEqual("\(consumed ? 1 : 0) \(visible.sorted().joined(separator: " "))", parts[1], "event \(line): \(parts[0])")
        }
    }

    func testTheWheelTellsARustPageTheTimeOfItsPictures() throws {
        let screen = try Screen(document: LoomCompiler.compile("Rect()"), title: "", size: size, state: [:])
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        var times: [Double] = []
        _ = try film(screen, size, 1, steps: 3) { _ in
            XCTAssertTrue(screen.drawsRustPage)
            times.append(screen.rustPageNow * 60)
        }
        XCTAssertEqual(times.map { $0.rounded() }, [1, 2, 3])
    }

    func testACancelledOrLiftedWheelCanTakeAnotherDirectionOnARustPageAsInSwift() throws {
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Screen.rustWheel, true) { Screen.rustWheel = $0 }
        let source = """
        ScrollView { VStack(spacing: 0) {
            ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 0) { for j in range(12) key j { Rect().fill(j % 2 == 0 ? "#3a86ff" : "#ff006e").frame(width: 60, height: 60) } } }.frame(width: 300, height: 60)
            for i in range(20) key i { Rect().fill(i % 2 == 0 ? "#8338ec" : "#ffbe0b").frame(width: 300, height: 40) }
        } }.frame(width: 300, height: 400)
        """
        let p = CGPoint(x: 150, y: 30), ends: [(Screen) -> Void] = [{ _ in }, { _ = $0.lift() }, { $0.cancelScroll() }]
        func picture(_ end: @escaping (Screen) -> Void) throws -> Data {
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            return try film(screen, size, 1, steps: 5) { step in
                XCTAssertTrue(screen.drawsRustPage)
                if step == 1 { screen.scroll(p, dx: -47, dy: 0, precise: true) }
                if step == 2 { end(screen) }
                if step == 3 { screen.scroll(p, dx: 0, dy: -33, precise: true) }
            }
        }
        #if os(macOS)
        let released = "swift-released-mac.png"
        #else
        let released = "swift-released.png"
        #endif
        let swift = try ["swift-held.png", released, released].map { try Data(contentsOf: folder.appendingPathComponent($0)) }
        let rust = try ends.map { try picture($0) }
        XCTAssertTrue(rust == swift)
        XCTAssertNotEqual(rust[0], rust[1])
        XCTAssertEqual(rust[1], rust[2])
    }
}
#endif
