#if DEBUG && (os(Linux) || os(Windows))
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

class RustPageTestCase: DesktopTextTestCase {
    let window = TestRenderWindow()
    private var reference = 0
    func recorded<T: Decodable>(_ file: String) throws -> T {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("CheckScreens/\(file).json")
        defer { reference += 1 }
        return try XCTUnwrap(JSONDecoder().decode([String: [T]].self, from: Data(contentsOf: url))[name]?.dropFirst(reference).first)
    }
    func play(_ source: String, inRust: Bool, _ steps: [(Screen) -> Void], step: Double = 1.0 / 60, prepare: (Screen) -> Void = { _ in }, inside: (Screen) throws -> Screen = { $0 }, staysInRust: Bool = true, look: @escaping (Screen) -> Void) throws -> Data {
        let previous = (RustHostedPage.isOn, GlassHost.capturing)
        var clock = 0.0
        (RustHostedPage.isOn, GlassHost.capturing) = (inRust, true)
        defer { (RustHostedPage.isOn, GlassHost.capturing) = previous }
        let screen = try make(source, held: true)
        prepare(screen)
        let whole = try inside(screen)
        return try captureData(size, frame: { [unowned self] scale in
            (clock, window.wake) = (clock + step, nil)
            window.perform { whole.frame(size, scale: scale, time: clock) }
            if staysInRust { XCTAssertEqual(screen.drawsRustPage, inRust) }
        }) { index in
            look(screen)
            guard index < steps.count else { return false }
            steps[index](screen)
            return true
        }
    }
}

final class RustPageCallsTests: RustPageTestCase {
    private struct Playback: Decodable { let calls: [[String]], picture: Data }
    private func told(by source: String, inRust: Bool, inside: (Screen) throws -> Screen = { $0 }, _ steps: [(Screen) -> Void]) throws -> Playback {
        if !inRust && RustHostedPage.rustOnly { return try recorded("RustPageCalls") }
        var calls: [[String]] = []
        let picture = try play(source, inRust: inRust, steps, step: 0.5, inside: inside) { [unowned self] _ in calls.append(take()) }
        return Playback(calls: calls, picture: picture)
    }
    private func compare(_ source: String, _ expected: [[String]], inside: (Screen) throws -> Screen = { $0 }, line: UInt = #line, _ steps: ((Screen) -> Void)...) throws {
        let steps = steps + [{ _ in }, { _ in }], expected = expected + [[], []]
        let swift = try told(by: source, inRust: false, inside: inside, steps), rust = try told(by: source, inRust: true, inside: inside, steps)
        XCTAssertEqual(swift.calls, expected, "Swift", line: line)
        XCTAssertEqual(rust.calls, expected, "Rust", line: line)
        XCTAssertEqual(rust.picture, swift.picture, line: line)
    }

    func testRustAsksTheHostForMoreOncePerListToken() throws {
        try compare("on loadMore(id) { emit(\"more\", id) }\nScrollView { Rect().frame(height: 20).loadMore(id: \"items\", hasMore: true, loading: false, token: 0) }", [["more items"]])
    }

    func testRustKeepsThePhysicsClockOfAPageWithoutBodies() throws {
        let source = """
        state ticks = 0
        on tick(dt) { ticks += 1; if ticks == 1 { emit("clock", "start") } }
        ZStack { Physics(gravity: [0, 0]) { Spacer() }.frame(width: 1, height: 1); Text(str(ticks)) }
        """
        try compare(source, [[], ["clock start"]], { _ in })
    }

    func testRustDrawsUpdatesFromAFrameSource() throws {
        try compare("import time\nstate ms = 0 from time.frame()\nText(str(ms))", [[]])
    }

    func testAPageDrawnByRustTellsOfEveryViewThatComesAndGoes() throws {
        let page = """
        state open = false
        state rows = ["a", "b"]
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40, height: 20).onAppear { emit("in", "top") }
            for row in rows key row { Rect().fill(.blue).frame(width: 60, height: 20).onAppear { emit("in", row) }.onDisappear { emit("out", row) } }
            if open { VStack { Rect().fill(.green).frame(width: 80, height: 20).onAppear { emit("in", "inner") } }.onAppear { emit("in", "panel") }.onDisappear { emit("out", "panel") } }
            Spacer()
        }.fillWidth().fillHeight()
        """
        try compare(page, [["in top", "in a", "in b"], [], ["in panel", "in inner"], ["out a", "in c"], ["out c", "out b", "out panel"]],
                    { _ in },
                    { $0.show(["open": .bool(true)]) },
                    { $0.show(["rows": .list([.string("c"), .string("b")])]) },
                    { $0.show(["rows": .list([]), "open": .bool(false)]) })
    }

    func testAPageDrawnByRustTellsOfEveryChangeOnceAndInOrder() throws {
        let page = """
        state count = 0
        state double = 0
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40 + count * 10, height: 20).onTap { count += 1 }.onChange(of: count) { emit("count", oldValue, newValue); double = newValue * 2 }
            Text("\\(double)").frame(height: 20).onChange(of: double) { emit("double", oldValue, newValue) }
            Rect().fill(.blue).frame(width: 40, height: 20).onTap { count = 0; emit("cleared") }
            Spacer()
        }.fillWidth().fillHeight()
        """
        let add = CGPoint(x: 10, y: 10), clear = CGPoint(x: 10, y: 50)
        try compare(page, [[], ["count 0 1", "double 0 2"], ["count 1 3", "double 2 6"], ["cleared", "count 3 0", "double 6 0"], ["cleared"], ["count 0 7", "double 0 14"]],
                    { $0.click(add) },
                    { $0.click(add); $0.click(add) },
                    { $0.click(clear) },
                    { $0.click(add); $0.click(clear) },
                    { $0.show(["count": .int(7)]) })
    }

    func testAPageInAPartOfAnotherPageTellsTheSame() throws {
        let page = """
        state count = 0
        state box = null
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40 + count * 10, height: 20).onTap { count += 1 }.onChange(of: count) { emit("count", newValue) }.geometry($box).onChange { emit("wide", newValue.width) }
            if count > 0 { Rect().fill(.blue).frame(width: 60, height: 20).onAppear { emit("in") }.onDisappear { emit("out") } }
            Spacer()
        }.fillWidth().fillHeight()
        """
        func around(_ part: Screen) throws -> Screen {
            let whole = try Screen(document: LoomCompiler.compile("VStack { Text(\"Above\"); Media(\"screen:part\").frame(width: 160, height: 120) }"), title: "", size: size, state: [:])
            whole.embedded = { _ in part }
            return whole
        }
        try compare(page, [["wide 40"], ["count 1", "in", "wide 50"], ["count 0", "out", "wide 40"]], inside: around,
                    { $0.click(CGPoint(x: 10, y: 10)) },
                    { $0.show(["count": .int(0)]) })
    }

    func testAPageDrawnByRustWakesTheWindowForAnActionThatWaits() throws {
        let page = "ZStack { Rect().fill(.red).frame(width: 40, height: 20).onAppear { after(0.02) { emit(\"later\") } } }"
        for inRust in RustHostedPage.rustOnly ? [true] : [false, true] {
            var calls: [[String]] = [], wakes: [Double?] = []
            _ = try play(page, inRust: inRust, [{ _ in }, { _ in }, { _ in }]) { [unowned self] _ in
                calls.append(take())
                wakes.append(window.wake.map { ($0 * 1_000).rounded() })
            }
            XCTAssertEqual(calls, [[], [], ["later"], []])
            XCTAssertEqual(wakes, [20, 3, nil, nil])
        }
    }

    func testAPageDrawnByRustTellsWhereAViewLies() throws {
        let page = """
        state wide = 40
        state box = null
        state shown = true
        VStack(alignment: .leading, spacing: 0) {
            if shown { Rect().fill(.blue).frame(width: 20, height: 30) }
            Rect().fill(.red).frame(width: wide, height: 20).onTap { wide += 15 }.geometry($box).onChange { emit("box", newValue.width, newValue.rootY) }
            Text("\\(box?.width ?? 0)")
            Spacer()
        }.fillWidth().fillHeight()
        """
        try compare(page, [["box 40 30"], ["box 55 30"], ["box 55 0"], []],
                    { $0.click(CGPoint(x: 10, y: 40)) },
                    { $0.show(["shown": .bool(false)]) },
                    { $0.show(["shown": .bool(false)]) })
    }

    func testAPressOnAViewThatBecomesBusyEndsOnAPageDrawnByRust() throws {
        let page = """
        state waits = false
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill(.red).frame(width: 40, height: 20).onTap { emit("sent") }.busy(waits)
            Button { Rect().fill(.blue).frame(width: 40, height: 20) }.onTap { emit("pressed") }.busy(waits)
            Spacer()
        }.fillWidth().fillHeight()
        """
        let send = CGPoint(x: 10, y: 10), press = CGPoint(x: 10, y: 30)
        try compare(page, [[], ["sent", "pressed"], [], [], [], ["sent", "pressed"]],
                    { $0.click(send); $0.click(press) },
                    { $0.down(press, button: 0, clicks: 1, modifiers: 0); $0.show(["waits": .bool(true)]) },
                    { XCTAssertNil($0.painter.pressed); $0.up(press, button: 0, clicks: 1, modifiers: 0) },
                    { $0.click(send); $0.click(press); $0.show(["waits": .bool(false)]) },
                    { $0.click(send); $0.click(press) })
    }

    func testAViewThatBecomesBusyUnderThePointerLooksAndActsTheSame() throws {
        let page = """
        state waits = false
        VStack(alignment: .leading, spacing: 0) {
            Text("Send").frame(width: 100, height: 40).background("#dddddd").pressColor(.red).onTap { emit("sent") }.busy(waits)
            Button { Rect().fill(.blue).frame(width: 100, height: 40) }.onTap { emit("pressed") }.busy(waits)
            Spacer()
        }.fillWidth().fillHeight()
        """
        func film(_ p: CGPoint) throws -> [Data] {
            let press: (Screen) -> Void = { $0.down(p, button: 0, clicks: 1, modifiers: 0) }, lift: (Screen) -> Void = { $0.up(p, button: 0, clicks: 1, modifiers: 0) }
            let steps: [(Screen) -> Void] = [
                { $0.move(p, held: false) }, press, { _ in }, { $0.show(["waits": .bool(true)]) }, { _ in }, lift, { _ in },
                press, lift, { $0.show(["waits": .bool(false)]) }, { _ in }, press, lift, { _ in },
            ]
            return try (0...steps.count).map { count in
                let swift = try told(by: page, inRust: false, Array(steps.prefix(count))), rust = try told(by: page, inRust: true, Array(steps.prefix(count)))
                XCTAssertEqual(rust.calls, swift.calls, "after step \(count)")
                XCTAssertEqual(rust.picture, swift.picture, "after step \(count)")
                XCTAssertEqual(swift.calls.joined().count, count < 13 ? 0 : 1, "after step \(count)")
                return swift.picture
            }
        }
        _ = try film(CGPoint(x: 50, y: 20))
        let button = try film(CGPoint(x: 50, y: 60))
        XCTAssertNotEqual(button[3], button[1])
        XCTAssertEqual(button[5], button[1])
    }
}
#endif
