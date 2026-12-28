@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class OpeningRowsTests: XCTestCase {
    private typealias Step = (Screen) -> Void
    private static let size = CGSize(width: 960, height: 1360)

    private static let messages: [String] = (0..<120).map { i in "Message \(i)" + String(repeating: " and a few more words", count: (i * 7 + 8) % 9) }
    private static let source = """
    state items = []
    state open = false
    if open {
        VStack(spacing: 0) {
            Text("Weekend plans").font(size: 16, weight: "semibold").padding(14).fillWidth().background(.background)
            ScrollView(anchor: .bottom) {
                List(spacing: 0) {
                    for text, i in items key text {
                        HStack(spacing: 0) {
                            if i % 3 == 0 { Spacer() }
                            Text(text).font(size: 14).padding(h: 12, v: 8).frame(maxWidth: 420).background(.card).cornerRadius(18)
                            if i % 3 != 0 { Spacer() }
                        }.padding(h: 12, v: 4).fillWidth().transition("grow@0.9|shrink@0.9")
                    }
                }
            }.grow().id("thread")
        }.fillWidth().fillHeight()
    }
    """

    private static func play(later: Bool, _ steps: [Step], scale: Double = 1) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["items": .list(messages.map { .string($0) })])
        screen.session.hostRules.buildsRowsAheadLater = later
        screen.frame(size, scale: scale, time: 0)
        for (index, step) in steps.enumerated() {
            step(screen)
            screen.frame(size, scale: scale, time: Double(index + 1) / 60)
        }
        return screen
    }

    private func picture(later: Bool, _ steps: [Step]) throws -> (png: Data, screen: Screen) {
        var shown: [Screen] = []
        let png = try paintedData(Self.size) { if let screen = try? Self.play(later: later, steps, scale: $0) { shown.append(screen) } }
        return (png, try XCTUnwrap(shown.last))
    }

    private let open: Step = { screen in screen.change(0) { $0.set("open", .bool(true)) } }
    private let wait: Step = { _ in }
    private let scroll: Step = { _ = $0.scroll(CGPoint(x: 480, y: 600), dx: 0, dy: 160, precise: true) }

    private func thread(_ screen: Screen) throws -> Element { try XCTUnwrap(screen.runtime.lazyForEaches.first) }

    private func scroller(_ screen: Screen) throws -> Element { try XCTUnwrap(thread(screen).layoutParent?.layoutParent) }

    private func difference(_ a: Data, _ b: Data) throws -> String? {
        guard a != b else { return nil }
        let a = try XCTUnwrap(TestPNG.decode(a)), b = try XCTUnwrap(TestPNG.decode(b))
        guard a.width == b.width, a.height == b.height else { return "\(a.width)x\(a.height) and \(b.width)x\(b.height)" }
        var count = 0, most = 0, left = Int.max, right = -1, top = Int.max, bottom = -1
        for pixel in 0..<a.width * a.height {
            let at = pixel * 4, step = (0..<4).reduce(0) { max($0, abs(Int(a.rgba[at + $1]) - Int(b.rgba[at + $1]))) }
            guard step > 0 else { continue }
            let x = pixel % a.width, y = pixel / a.width
            count += 1
            most = max(most, step)
            (left, right, top, bottom) = (min(left, x), max(right, x), min(top, y), max(bottom, y))
        }
        return count == 0 ? nil : "\(count) pixels differ by up to \(most), x \(left)...\(right), y \(top)...\(bottom)"
    }

    private func place(_ screen: Screen) throws -> [String] {
        let rows = try thread(screen), scroll = try scroller(screen)
        return ["rows \(rows.children.compactMap { $0.locals.last?.asInt })", "offset \(scroll.scrollOffset.y)", "height \(scroll.contentSize.height)", "bar \(String(describing: ScrollBar.Track(scroll)?.knob))"]
    }

    func testAChatOpensWithTheSamePictureInEveryFrame() throws {
        XCTAssertTrue(try Self.play(later: true, [open]).session.awaitsRows)
        let films: [(String, [Step])] = [("open", [open]), ("open, wait", [open, wait]), ("open, wait, wait", [open, wait, wait]), ("open, scroll", [open, scroll]), ("open, wait, scroll", [open, wait, scroll]), ("open, scroll x 3", [open, scroll, scroll, scroll])]
        for (name, steps) in films {
            let now = try picture(later: false, steps), later = try picture(later: true, steps)
            XCTAssertNil(try difference(now.png, later.png), name)
            if steps.count == 1 {
                XCTAssertLessThan(try thread(later.screen).children.count, try thread(now.screen).children.count)
            } else {
                XCTAssertEqual(try place(now.screen), try place(later.screen), name)
            }
        }
        XCTAssertNotEqual(try picture(later: true, [open]).png, try picture(later: true, [open, scroll]).png)
    }

    func testTheRestOfTheRowsFollowsInTheNextFrame() throws {
        let screen = try Self.play(later: true, [open]), reference = try Self.play(later: false, [open])
        XCTAssertTrue(screen.session.awaitsRows)
        XCTAssertEqual(screen.painter.wake, 0)
        XCTAssertLessThan(try thread(screen).children.count, try thread(reference).children.count)
        screen.frame(Self.size, scale: 1, time: 0.1)
        XCTAssertFalse(screen.session.awaitsRows)
        XCTAssertEqual(try place(screen), try place(reference))
    }

    func testTheScrollBarStaysAsItWas() throws {
        let rest: Step = { $0.move(CGPoint(x: 955, y: 700), held: false) }
        let back: Step = { _ = $0.scroll(CGPoint(x: 480, y: 600), dx: 0, dy: -400, precise: true) }
        let replace: Step = { screen in screen.change(0) { $0.set("items", .list(Self.messages.map { .string("Reply to " + $0) })) } }
        let films: [(String, [Step], Bool)] = [("rest, open", [rest, open], false), ("rest, open, wait", [rest, open, wait], true), ("scroll, back, replace", [open, wait, scroll, back, replace], true),
                                               ("scroll, back, replace, wait", [open, wait, scroll, back, replace, wait], true), ("rest, open, wait, replace", [rest, open, wait, wait, replace], true)]
        for (name, steps, shows) in films {
            let now = try picture(later: false, steps), later = try picture(later: true, steps)
            XCTAssertNil(try difference(now.png, later.png), name)
            let scroll = try scroller(later.screen)
            XCTAssertTrue(scroll.sticksToBottom, name)
            if shows {
                XCTAssertGreaterThan(later.screen.indicator(scroll), 0, name)
                XCTAssertEqual(try place(now.screen), try place(later.screen), name)
            } else {
                XCTAssertTrue(later.screen.session.awaitsRows, name)
            }
        }
        XCTAssertTrue(try Self.play(later: true, [open, wait, replace]).session.awaitsRows)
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
        for (open, transition) in [(false, ".transition(\"grow@0.9\")"), (true, ".transition(\"grow@0.9\")"), (false, ""), (true, "")] {
            let row = "Rect().frame(height: 40).fillWidth()\(transition)"
            let now = try chat(later: false, opening: "withAnimation(0.4) { open = true }", open: open, row: row), later = try chat(later: true, opening: "withAnimation(0.4) { open = true }", open: open, row: row)
            compare(now, later, frames: 30, "\(open) \(transition)") { frame, screen in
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
