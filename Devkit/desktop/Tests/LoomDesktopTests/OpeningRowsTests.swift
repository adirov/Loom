@testable import LoomDesktop
import CLoomHost
import LoomBenchScenes
import LoomCompiler
import LoomCore
import XCTest

final class OpeningRowsTests: XCTestCase {
    private typealias Step = (Screen) -> Void
    private static let size = CGSize(width: 960, height: 1360)
    private static var film: (later: Bool, steps: [Step], screens: [Screen])?

    private static func play(later: Bool, _ steps: [Step], scale: Double = 1) throws -> Screen {
        let scenario = try LoomBenchScenes.Scenario.named("chat-open-cold")
        var data = SeededData(seed: scenario.seed)
        let screen = try Screen(document: scenario.document(), title: "", size: size, state: scenario.state(&data))
        screen.session.hostRules.buildsRowsAheadLater = later
        screen.frame(size, scale: scale, time: 0)
        for (index, step) in steps.enumerated() {
            step(screen)
            screen.frame(size, scale: scale, time: Double(index + 1) / 60)
        }
        return screen
    }

    private func picture(later: Bool, _ steps: [Step]) throws -> (png: Data, screen: Screen) {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        Self.film = (later, steps, [])
        defer {
            Self.film = nil
            try? FileManager.default.removeItem(at: file)
        }
        XCTAssertTrue(loom_host_capture(file.path, Float(Self.size.width), Float(Self.size.height), 1, { _, _, scale, _ in
            guard let film = OpeningRowsTests.film, let screen = try? OpeningRowsTests.play(later: film.later, film.steps, scale: Double(scale)) else { return }
            OpeningRowsTests.film?.screens.append(screen)
        }, { _, _, _, _, _, _ in }, { _, _, _, _, _ in }, { _, _, _ in }, { _ in false }))
        return (try Data(contentsOf: file), try XCTUnwrap(Self.film?.screens.last))
    }

    private let open: Step = { screen in screen.change(0) { $0.set("open", .bool(true)) } }
    private let wait: Step = { _ in }
    private let scroll: Step = { _ = $0.scroll(CGPoint(x: 480, y: 600), dx: 0, dy: 160, precise: true) }

    private func thread(_ screen: Screen) throws -> Element { try XCTUnwrap(screen.runtime.lazyForEaches.first) }

    func testAChatOpensWithTheSamePictureInEveryFrame() throws {
        for steps in [[open], [open, wait], [open, wait, wait], [open, scroll], [open, scroll, scroll, scroll]] {
            let now = try picture(later: false, steps), later = try picture(later: true, steps)
            XCTAssertEqual(now.png, later.png, "\(steps.count)")
            let all = try thread(now.screen).children.count, built = try thread(later.screen).children.count
            if steps.count == 1 { XCTAssertLessThan(built, all) }
        }
        XCTAssertNotEqual(try picture(later: true, [open]).png, try picture(later: true, [open, scroll]).png)
    }

    func testTheRestOfTheRowsFollowsInTwoFrames() throws {
        let screen = try Self.play(later: true, [open], scale: 1), reference = try Self.play(later: false, [open], scale: 1)
        XCTAssertTrue(screen.session.awaitsRows)
        XCTAssertEqual(screen.painter.wake, 0)
        for time in [0.1, 0.2] { screen.frame(Self.size, scale: 1, time: time) }
        XCTAssertFalse(screen.session.awaitsRows)
        XCTAssertLessThanOrEqual(try thread(screen).children.count, try thread(reference).children.count)
    }

    private func chat(later: Bool, opening: String, open: Bool = false, row: String = "Rect().frame(height: 30 + (i * 37) % 90).fillWidth()") throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
            import scroll
            state items = []
            state open = \(open)
            on show { \(opening) }
            ZStack {
                if open {
                    ScrollView(anchor: .bottom) { List(spacing: 0) { for i in items key i { \(row).id("m-\\(i)") } } }.fillWidth().fillHeight().id("thread").transition("slideRight").animation(.smooth)
                }
            }.fillWidth().fillHeight()
            """), title: "", size: CGSize(width: 400, height: 400), state: ["items": .list((0..<400).map { .int($0) })])
        screen.session.hostRules.buildsRowsAheadLater = later
        return screen
    }

    private func shown(_ screen: Screen) -> [String] {
        guard let rows = screen.runtime.lazyForEaches.first else { return [] }
        return rows.children.compactMap { (row: Element) -> String? in
            guard let content = row.kind.isTransparent ? row.layoutChildren.first : row else { return nil }
            let frame = LoomFocusTraversal.absoluteFrame(content)
            guard frame.intersects(CGRect(x: 0, y: 0, width: 400, height: 400)) else { return nil }
            let pose = screen.painter.transitions.pose(content)
            let numbers: [Double] = [Double(frame.minY), Double(frame.height), pose?.opacity ?? 1, pose?.scale ?? 1]
            let texts: [String] = numbers.map { "\(($0 * 100).rounded() / 100)" }
            return texts.joined(separator: " ") + " \(row.locals.last?.asInt ?? -1)"
        }
    }

    private func compare(_ now: Screen, _ later: Screen, frames: Int, _ name: String, between: (Int, Screen) -> Void = { _, _ in }) {
        for frame in 0..<frames {
            for screen in [now, later] {
                between(frame, screen)
                screen.frame(CGSize(width: 400, height: 400), scale: 1, time: Double(frame) / 60)
            }
            XCTAssertEqual(shown(now), shown(later), "\(name) \(frame)")
        }
        XCTAssertFalse(shown(now).isEmpty, name)
    }

    func testAChatOpensAtAMessageAsBefore() throws {
        for target in [0, 5, 200, 380, 392, 399] {
            for animates in [false, true] {
                let action = "open = true; scroll.to(\"m-\(target)\", \"center\", \(animates))"
                let now = try chat(later: false, opening: action), later = try chat(later: true, opening: action)
                compare(now, later, frames: 40, action) { frame, screen in
                    if frame == 1 { XCTAssertTrue(screen.runtime.handle("show", [])) }
                }
                XCTAssertTrue(shown(later).contains { $0.hasSuffix(" \(target)") }, action)
            }
        }
    }

    func testAJumpToAMessageInTheNextFrameLandsAsBefore() throws {
        for target in [5, 380] {
            let now = try chat(later: false, opening: "open = true"), later = try chat(later: true, opening: "open = true")
            compare(now, later, frames: 40, "\(target)") { frame, screen in
                if frame == 1 { XCTAssertTrue(screen.runtime.handle("show", [])) }
                if frame == 2 { screen.key(target == 5 ? "home" : "pageup", modifiers: 0) }
            }
        }
    }

    func testRowsEnterAsBefore() throws {
        let row = "Rect().frame(height: 40).fillWidth().transition(\"grow@0.9\")"
        for open in [false, true] {
            let now = try chat(later: false, opening: "withAnimation(0.4) { open = true }", open: open, row: row), later = try chat(later: true, opening: "withAnimation(0.4) { open = true }", open: open, row: row)
            compare(now, later, frames: 30, "\(open)") { frame, screen in
                if frame == 1, !open { XCTAssertTrue(screen.runtime.handle("show", [])) }
                if frame >= (open ? 1 : 2) { _ = screen.scroll(CGPoint(x: 200, y: 200), dx: 0, dy: 60, precise: true) }
            }
        }
    }

    func testAPressFinishesTheOpeningAndAPictureDoesNot() throws {
        let screen = try chat(later: true, opening: "", open: true), size = CGSize(width: 400, height: 400)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.session.awaitsRows)
        screen.down(CGPoint(x: 200, y: 200), button: 0, clicks: 1, modifiers: 0)
        XCTAssertFalse(screen.session.awaitsRows)
        screen.up(CGPoint(x: 200, y: 200), button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 1)
        let hovered = try chat(later: true, opening: "open = true")
        hovered.frame(size, scale: 1, time: 0)
        hovered.move(CGPoint(x: 200, y: 200), held: false)
        XCTAssertTrue(hovered.runtime.handle("show", []))
        hovered.frame(size, scale: 1, time: 0.1)
        XCTAssertTrue(hovered.session.awaitsRows)
    }
}
