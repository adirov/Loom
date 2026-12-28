#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class RustHostedPinsTests: XCTestCase {
    private let size = CGSize(width: 200, height: 300)
    private let list = """
    state rows = []
    ScrollView { VStack(spacing: 0) {
        Rect().frame(height: 30).fillWidth()
        List(spacing: 0) { for row in rows key row { Rect().frame(height: 40 + row % 3 * 13.3).fillWidth() }.rowHeight(40 + row % 3 * 13.3) }
    } }.fillWidth().fillHeight()
    """
    private let pins = """
    state held = 0
    on rowPinHeld(id, isHeld) { held += 1 }
    ZStack(alignment: .topLeading) {
        for topic in [0, 3, 14, 26] key topic {
            ZStack { }.frame(width: 90, height: 24).background("#a0\\(topic + 10)20").rowPin(id: "t\\(topic)", from: topic, until: topic == 0 ? 3 : topic == 3 ? 14 : topic == 14 ? 26 : nil, line: 8, level: 1)
        }
        for day in range(4) key day { ZStack { }.frame(width: 60, height: 20).background("#10\\(day + 10)a0").rowPin(id: "d\\(day)", from: day * 10, until: day < 3 ? day * 10 + 10 : nil, line: 8) }
        for run in range(4) key run { HStack { ZStack { }.frame(width: 20, height: 20).background("#50\\(run + 10)40") }.frame(width: 36, height: 36).rowPin(id: "p\\(run)", from: run * 5, to: run * 5 + 3, line: 10, edge: .bottom, top: 3, bottom: 7) }
        VStack(alignment: .leading, spacing: 0) {
            for twin in range(2) key twin { HStack(spacing: 0) { ZStack { }.frame(width: 95 + 45 * twin, height: 20); ZStack { }.frame(width: 40, height: 20).background("#20\\(twin + 10)c0").rowPin(id: "twin", from: 4) } }
        }
        ZStack { }.frame(width: 4 * held, height: 6).background("#ff0000")
    }.fillWidth().fillHeight()
    """

    private func pictures(_ list: String, _ pins: String, rust: Bool, scale: Double, rightToLeft: Bool) throws -> [(String, Data)] {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        RustHostedPage.isOn = rust
        func open(_ source: String, _ state: [String: Value] = [:]) throws -> Screen {
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: state, rightToLeft: rightToLeft)
            screen.clock.uptime = { 0 }
            return screen
        }
        let page = try open("ZStack(alignment: .topLeading) { Media(\"list\").fillWidth().fillHeight(); Media(\"pins\").fillWidth().fillHeight() }.fillWidth().fillHeight()")
        let rows = try open(list, ["rows": .list((0..<40).map { .int($0) })]), over = try open(pins)
        page.embedded = { $0 == "list" ? rows : over }
        over.pinRows(to: rows)
        var time = 1.0, found: [(String, Data)] = []
        func frame() throws -> Data {
            try captureData(size, scale, frame: { page.frame(self.size, scale: $0, time: time) })
        }
        _ = try frame()
        let scroll = try XCTUnwrap(rows.runtime.lazyForEaches[0].verticalListPlace?.scroll)
        for step in ["to 0", "to 37", "to 444", "to 481", "to 505", "to 518", "wait 0.1", "wait 0.4", "to 640.3", "to 999", "to 1210", "wait 0.05", "wait 0.4", "to 1500", "hold", "rows -4", "to 1300", "release", "wait 0.1", "wait 0.1", "wait 0.3", "to 20"] {
            let words = step.split(separator: " ")
            time += words[0] == "wait" ? Double(words[1])! : 0.001
            switch words[0] {
            case "to": scroll.scrollOffset.y = CGFloat(Double(words[1])!)
            case "hold": over.holdRowPins()
            case "rows": rows.runtime.set("rows", .list((Int(words[1])!..<40).map { .int($0) }))
            case "release": over.releaseRowPins(duration: 0.3)
            default: break
            }
            found.append((step, try frame()))
            XCTAssertEqual(over.drawsRustPage, rust, step)
        }
        return found
    }

    func testPinnedViewsStandBesideTheirRowsAsInSwift() throws { try compare(list, pins) }

    func testPinnedGlassStandsBesideItsRowsAsInSwift() throws {
        let rows = list.replacingOccurrences(of: "Rect().frame(height: 40 + row % 3 * 13.3).fillWidth()", with: "HStack(spacing: 0) { for part in range(8) key part { Rect().fill((row + part) % 3 == 0 ? \"#c03020\" : (row + part) % 3 == 1 ? \"#20a040\" : \"#3050d0\") } }.frame(height: 40 + row % 3 * 13.3).fillWidth()")
        XCTAssertNotEqual(rows, list)
        for look in [".glass(radius: 14)", ".glass(radius: 14, interactive: true)", ".backdrop(blur: 6).cornerRadius(8)"] {
            try compare(rows, atLeast: 9, """
            ZStack(alignment: .topLeading) {
                for day in range(4) key day { Text("Day \\(day)").padding(6)\(look).rowPin(id: "d\\(day)", from: day * 10, until: day < 3 ? day * 10 + 10 : nil, line: 8) }
            }.fillWidth().fillHeight()
            """)
        }
    }

    private func compare(_ list: String, atLeast different: Int = 13, _ pins: String) throws {
        for (rightToLeft, scale) in [(false, 1.0), (true, 2.0)] {
            let swift = try pictures(list, pins, rust: false, scale: scale, rightToLeft: rightToLeft)
            let rust = try pictures(list, pins, rust: true, scale: scale, rightToLeft: rightToLeft)
            for (a, b) in zip(swift, rust) where a.1 != b.1 { XCTFail("\(a.0), scale \(scale)") }
            XCTAssertGreaterThanOrEqual(Set(swift.map(\.1)).count, different)
        }
    }

    func testAPinnedViewIsTappedWhereItIsDrawn() throws {
        let source = """
        state hit = ""
        ZStack(alignment: .topLeading) {
            for topic in [0, 3, 14, 26] key topic {
                Text("Topic").frame(width: 90, height: 24).cursor("pointingHand").rowPin(id: "t\\(topic)", from: topic, until: topic == 0 ? 3 : topic == 3 ? 14 : topic == 14 ? 26 : nil, line: 8).onTap { hit = "\\(topic)" }
            }
            VStack(alignment: .leading, spacing: 0) {
                for twin in range(2) key twin { HStack(spacing: 0) { ZStack { }.frame(width: 95 + 45 * twin, height: 20); ZStack { }.frame(width: 40, height: 20).background("#20\\(twin + 10)c0").cursor("pointingHand").rowPin(id: "twin", from: 4).onTap { hit = "twin \\(twin)" } } }
            }
        }.fillWidth().fillHeight()
        """
        func answers(rust: Bool) throws -> [String] {
            let was = RustHostedPage.isOn
            defer { RustHostedPage.isOn = was }
            RustHostedPage.isOn = rust
            func open(_ source: String, _ state: [String: Value] = [:]) throws -> Screen {
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: state)
                screen.clock.uptime = { 0 }
                return screen
            }
            let rows = try open(list, ["rows": .list((0..<40).map { .int($0) })]), over = try open(source)
            _ = try captureData(size, 1, frame: { rows.frame(self.size, scale: $0, time: 1) })
            let scroll = try XCTUnwrap(rows.runtime.lazyForEaches[0].verticalListPlace?.scroll)
            over.pinRows(to: rows)
            var found: [String] = []
            for (at, top) in [0.0, 130, 505, 640.3].enumerated() {
                scroll.scrollOffset.y = CGFloat(top)
                _ = try pictureData(over, steps: [.wait(1)])
                XCTAssertEqual(over.drawsRustPage, rust)
                for y in stride(from: 6.0, to: 300, by: 16) {
                    for x in [30.0, 110, 160] {
                        over.runtime.set("hit", .string(""))
                        _ = try pictureData(over, steps: [.hover(x, y), .click(x, y), .wait(0.1)])
                        found.append("\(at) \(x) \(y),\(over.runtime.value(of: "hit")),\(String(describing: over.shownCursor))")
                    }
                }
            }
            return found
        }
        let swift = try answers(rust: false)
        XCTAssertGreaterThan(Set(swift.map { $0.split(separator: ",")[1] }).count, 5)
        XCTAssertEqual(try answers(rust: true), swift)
    }

    func testPinnedViewsFollowAListThatRustScrolls() throws {
        let was = (RustHostedPage.isOn, Screen.rustWheel, Screen.rollsWheel)
        defer { (RustHostedPage.isOn, Screen.rustWheel, Screen.rollsWheel) = was }
        (Screen.rustWheel, Screen.rollsWheel) = (true, false)
        func film(rust: Bool, scale: Double, pinsInRust: Bool = false) throws -> [Data] {
            RustHostedPage.isOn = rust
            func open(_ source: String, _ state: [String: Value] = [:]) throws -> Screen {
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: state, rightToLeft: scale == 2)
                screen.clock.uptime = { 0 }
                return screen
            }
            let page = try open("ZStack(alignment: .topLeading) { Media(\"list\").fillWidth().fillHeight(); Media(\"pins\").fillWidth().fillHeight() }.fillWidth().fillHeight()")
            let rows = try open(list, ["rows": .list((0..<40).map { .int($0) })]), over = try open(pins)
            page.embedded = { $0 == "list" ? rows : over }
            over.pinRows(to: rows)
            if !pinsInRust { over.hostedRefusal = (ObjectIdentifier(over.runtime), "Swift draws the pins") }
            let p = CGPoint(x: 150, y: 150)
            func wheel(_ dy: Double) -> () -> Void { { _ = rows.scroll(p, dx: 0, dy: dy, precise: true) } }
            func glide(_ dy: Double) -> () -> Void { { _ = rows.glide(p, dx: 0, dy: dy) } }
            let rest = {}, lift = { _ = rows.lift() }
            let steps = [rest, rest, wheel(-37), wheel(-407), wheel(-37), wheel(-24), wheel(-13), rest, rest, wheel(-60), wheel(-70), lift, glide(-65), glide(-50), glide(-31.5), glide(-12), rest,
                         wheel(-358.7), rest, wheel(200), rest, wheel(900), rest]
            var time = 1.0
            return try steps.enumerated().map { at, step in
                time += 0.1
                step()
                let picture = try captureData(size, scale, frame: { page.frame(self.size, scale: $0, time: time) })
                XCTAssertEqual(rows.drawsRustPage, rust, "\(at)")
                XCTAssertEqual(over.drawsRustPage, pinsInRust, "\(at)")
                return picture
            }
        }
        for scale in [1.0, 2] {
            let swift = try film(rust: false, scale: scale)
            XCTAssertGreaterThan(Set(swift).count, 12)
            for pinsInRust in [false, true] {
                for (at, (a, b)) in zip(swift, try film(rust: true, scale: scale, pinsInRust: pinsInRust)).enumerated() where a != b { XCTFail("step \(at), scale \(scale), pins in Rust \(pinsInRust)") }
            }
        }
    }
}
#endif
