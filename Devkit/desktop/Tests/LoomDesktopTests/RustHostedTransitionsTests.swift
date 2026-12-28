#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class RustHostedTransitionsTests: XCTestCase {
    private let size = CGSize(width: 480, height: 360)
    private let steps = ["on", "0.04", "0.06", "0.1", "0.15", "0.5", "off", "0.04", "0.06", "0.1", "0.15", "0.5", "on", "0.08", "off", "0.06", "on", "0.08", "0.6"]

    private func kinds() -> [(String, String)] {
        let part = "Rect().fill(\"#2060c0\").frame(width: 30, height: 20)"
        let names = ["fade", "opacity", "fade/0.3/easeIn", "fade/0.4/spring", "softGrow", "softGrowHold", "nativeSoftGrow", "grow", "grow@0.5/0.3/linear", "springGrow", "scale", "pop", "bounce", "slideLeading", "slide", "slideRight", "slideLeft@12", "slideTopFade", "slideBottomFade/0.4/spring",
                     "fade+x10+y-6", "fade/0.3/linear+blur4", "grow+blur6/0.2", "none", "unknown"]
        let exits = ["softShrink", "nativeSoftShrink", "shrink", "shrink@0.5/0.3/linear", "springShrink", "fade+x-8+y4", "fade/0.3+blur5", "slideTop", "slideRightFade", "fade/0.4/easeOutCirc"]
        return names.map { ($0, "if on { \(part).transition(\"\($0)\") }") } + exits.map { ("|" + $0, "if on { \(part).transition(\"|\($0)\") }") }
    }

    private func shapes(flipBackground: String = "") -> [(String, String)] {
        let fade = ".transition(\"fade/0.3/linear|fade/0.3/linear\")", grow = ".transition(\"grow/0.3/linear|shrink/0.3/linear\")"
        let a = "Rect().fill(\"#c02020\").frame(width: 30, height: 20)", b = "Rect().fill(\"#20a020\").frame(width: 30, height: 20)"
        return [
            ("no name", "if on { \(a) }"),
            ("either", "if on { \(a)\(fade) } else { \(b)\(fade) }"),
            ("either grow", "if on { \(a)\(grow) } else { \(b)\(grow) }"),
            ("between", "\(a) if on { \(b).offset(x: 8, y: 6)\(fade) } Rect().fill(\"#202020\").frame(width: 10, height: 30)"),
            ("depth", "\(a).zIndex(2) if on { \(b).offset(x: 8, y: 6).zIndex(1)\(fade) } Rect().fill(\"#202020\").frame(width: 10, height: 30)"),
            ("below", "\(a).id(\"row-1\") if on { \(b).offset(x: 8, y: 6).id(\"row-2\").transition(\"fade/0.3/linear|fade/0.3/linear+below\") }"),
            ("rows", "VStack(spacing: 2) { for k in on ? [1, 2, 3] : [1, 3] key k { Rect().fill(\"#20\\(k + 10)80\").frame(width: 30, height: 12)\(fade) } }"),
            ("rows without", "VStack(spacing: 2) { for k in on ? [1, 2, 3] : [3, 1] key k { Rect().fill(\"#20\\(k + 10)80\").frame(width: 30, height: 12) } }"),
            ("inside", "if on { ZStack(alignment: .topLeading) { \(a)\(fade) }.frame(width: 50, height: 40) }"),
            ("both", "if on { ZStack(alignment: .topLeading) { \(b).offset(x: 10, y: 12)\(grow) }.frame(width: 50, height: 40).background(\"#f0d0d0\")\(fade) }"),
            ("lift", "if on { ZStack(alignment: .topLeading) { \(b).offset(x: 10, y: 12)\(grow) }.frame(width: 50, height: 40).background(\"#f0d0d0\").transition(\"fade/0.3/linear|fade/0.3/linear+lift\") }"),
            ("part clear", "if on { \(a).opacity(0.5)\(fade) }"),
            ("turned", "if on { \(a).rotation(30)\(grow) }"),
            ("scaled", "if on { \(a).scale(0.7)\(grow) }"),
            ("shadow", "if on { \(a).shadow(color: \"#000000\", radius: 4, y: 2)\(fade) }"),
            ("shadow grow", "if on { \(a).shadow(color: \"#000000\", radius: 4, y: 2)\(grow) }"),
            ("border", "if on { \(a).border(\"#000000\", 2)\(fade) }"),
            ("round", "if on { \(a).cornerRadius(6)\(grow) }"),
            ("text", "if on { Text(\"Ab\")\(fade) }"),
            ("text grow", "if on { Text(\"Ab\")\(grow) }"),
            ("clip", "ZStack(alignment: .topLeading) { if on { \(a).offset(x: 10, y: 10).transition(\"slideRight/0.3/linear|slideTop/0.3/linear\") } }.frame(width: 34, height: 26).clip()"),
            ("faded host", "ZStack(alignment: .topLeading) { if on { \(a).offset(x: 10, y: 10)\(fade) } }.frame(width: 40, height: 40).opacity(0.5)"),
            ("host goes", "ZStack(alignment: .topLeading) { if on { \(a)\(fade) } }.frame(width: 40, height: 40).offset(x: on ? 0 : 14)"),
            ("host goes timed", "ZStack(alignment: .topLeading) { if on { \(a)\(fade) } }.frame(width: 40, height: 40).offset(x: on ? 0 : 14).animation(duration: 0.3)"),
            ("own curve", "if on { \(a).transition(\"fade\").animation(\"easeOut\", duration: 0.4) }"),
            ("fits", "ViewThatFits { if on { \(a)\(fade) } }"),
            ("group", "if on { Group { \(a) \(b).offset(x: 14, y: 22) }\(fade) }"),
            ("swap fade", "ZStack { if on { \(a) } else { \(b) } }.contentTransition(\"fade\").animation(duration: 0.3)"),
            ("swap push", "ZStack { if on { \(a) } else { \(b) } }.contentTransition(\"pushFromRight\").animation(duration: 0.3)"),
            ("swap flip", "ZStack { if on { \(a) } else { \(b) } }\(flipBackground).contentTransition(\"flip\").animation(duration: 0.3)"),
            ("swap move", "ZStack { if on { \(a) } else { \(b) } }.contentTransition(\"moveInFromTop\").animation(duration: 0.3)"),
            ("text swap", "Text(on ? \"Two\" : \"One\").contentTransition(\"push\").animation(duration: 0.3)"),
            ("text fade", "Text(on ? \"Two\" : \"One\").contentTransition(\"fade\").animation(duration: 0.3)"),
            ("number", "Text(on ? \"25\" : \"17\").contentTransition(\"numericText\").animation(duration: 0.3)"),
        ]
    }

    private func pixels(_ cells: [(String, String)], _ count: Int, timed: Bool, scale: Double, rightToLeft: Bool) throws -> [UInt8] {
        let views = cells.enumerated().map { "ZStack(alignment: .topLeading) { \($1.1) }.frame(width: 60, height: 60).offset(x: \($0 % 8 * 60 + 14), y: \($0 / 8 * 60 + 14))" }
        let source = "state on = false\non plain() { on = !on }\non timed() { withAnimation(0.4) { on = !on } }\nZStack(alignment: .topLeading) {\n\(views.joined(separator: "\n"))\n}.fillWidth().fillHeight().background(\"#ffffff\")"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft)
        screen.clock.uptime = { 0 }
        var time = 1.0
        let picture = try captureData(size, scale, frame: { screen.frame(self.size, scale: $0, time: time) }, step: { at in
            XCTAssertTrue(screen.drawsRustPage, "step \(at)")
            guard at < count else { return false }
            if let wait = Double(self.steps[at]) { time += wait } else { time += 0.001; _ = screen.runtime.handle(timed ? "timed" : "plain") }
            return true
        })
        return try pixels(picture, scale)
    }

    private func pixels(_ picture: Data, _ scale: Double) throws -> [UInt8] {
        try capturedPixels(picture, byteCount: Int(size.width * scale) * Int(size.height * scale) * 4) { read in
            _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
        }
    }

    private func compare(_ cells: [(String, String)], timed: Bool, scale: Double = 1, rightToLeft: Bool = false, test: String = #function) throws {
        let root = (0..<3).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        let data = try Data(contentsOf: root.appendingPathComponent("fixtures/swift-transitions.plist"))
        let reference = try XCTUnwrap(PropertyListDecoder().decode([String: [Data]].self, from: data)[String(test.prefix { $0 != "(" })])
        XCTAssertEqual(reference.count, steps.count + 1)
        let limits = ["both": 25, "lift": 25, "grow+blur6/0.2": 25, "inside": timed ? 55 : 1]
        let still: Set = timed ? ["none"] : ["none", "no name", "rows without"]
        var seen: [Int: Set<[UInt8]>] = [:]
        func cell(_ all: [UInt8], _ at: Int) -> [UInt8] {
            let side = Int(60 * scale), x = (rightToLeft ? 7 - at % 8 : at % 8) * side, y = at / 8 * side, row = Int(size.width * scale) * 4
            return (y ..< y + side).flatMap { all[$0 * row + x * 4 ..< $0 * row + (x + side) * 4] }
        }
        for count in 0 ... steps.count {
            let swift = try pixels(reference[count], scale)
            let rust = try pixels(cells, count, timed: timed, scale: scale, rightToLeft: rightToLeft)
            for (at, view) in cells.enumerated() {
                let a = cell(swift, at), b = cell(rust, at)
                seen[at, default: []].insert(a)
                guard a != b else { continue }
                let apart = zip(a, b).map { abs(Int($0) - Int($1)) }.max() ?? 0
                let interruptedFlip = timed && view.0 == "swap flip" && count == 16
                XCTAssertLessThanOrEqual(apart, interruptedFlip ? 2 : limits[view.0] ?? 1, "\(view.0), step \(count) \(count > 0 ? steps[count - 1] : "start")")
            }
        }
        for (at, view) in cells.enumerated() where !still.contains(view.0) { XCTAssertGreaterThan(seen[at]?.count ?? 0, 2, "\(view.0) does not move in Swift") }
    }

    func testFlipWithoutDrawingOnTheContainer() throws {
        let card = try XCTUnwrap(shapes().first { $0.0 == "swap flip" })
        try compare([card], timed: true)
    }

    func testFlipWithDrawingOnTheContainer() throws {
        let card = try XCTUnwrap(shapes(flipBackground: ##".background("#203040")"##).first { $0.0 == "swap flip" }).1
        try compare([("painted flip", card)], timed: true)
    }

    func testViewsComeAndGoAsInSwift() throws { try compare(kinds(), timed: false) }
    func testViewsComeAndGoInATimedChangeAsInSwift() throws { try compare(kinds(), timed: true) }
    func testViewsComeAndGoInAMirroredPageAsInSwift() throws { try compare(kinds(), timed: true, scale: 2, rightToLeft: true) }
    func testViewsInContainersComeAndGoAsInSwift() throws { try compare(shapes(), timed: false) }
    func testViewsInContainersComeAndGoInATimedChangeAsInSwift() throws { try compare(shapes(), timed: true) }
}
#endif
