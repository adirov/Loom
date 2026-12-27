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
        let rolls = Screen.rustWheelRolls
        defer { Screen.rustWheelRolls = rolls }
        var time = 0.0
        screen.clock.uptime = { time }
        screen.frame(size, scale: 1, time: time)
        for (line, row) in events.split(separator: "\n").enumerated() {
            let parts = row.components(separatedBy: " : ")
            let fields = parts[0].split(separator: " ").map { Double($0)! }
            time = fields[0]
            let consumed = screen.scroll(CGPoint(x: fields[1], y: fields[2]), dx: fields[3], dy: fields[4], precise: fields[5] == 1)
            screen.frame(size, scale: 1, time: time)
            var visible: [String] = []
            rows(screen.runtime.root, in: CGRect(origin: .zero, size: size), into: &visible)
            XCTAssertEqual("\(consumed ? 1 : 0) \(visible.sorted().joined(separator: " "))", parts[1], "event \(line): \(parts[0])")
        }
    }
}
#endif
