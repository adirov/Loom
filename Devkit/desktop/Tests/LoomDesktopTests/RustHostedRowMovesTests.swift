#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class RustHostedRowMovesTests: XCTestCase {
    private let size = CGSize(width: 200, height: 240)
    private let source = """
    state rows = [1, 2, 3, 4]
    state head = 0
    state round = 0
    ZStack(alignment: .topLeading) {
        VStack(alignment: .leading, spacing: 4) {
            Rect().frame(width: 10, height: head)
            for row in rows key row {
                HStack(spacing: 6) {
                    ZStack { }.frame(width: 30, height: 20).background("#c0\\(row + 10)20").id("part-\\(row)")
                    ZStack { }.frame(width: 60, height: 12).background("#10\\(row + 10)a0").cornerRadius(row == 3 ? round : 6)
                }.padding(5).background(row % 2 == 0 ? "#50\\(row + 10)40" : "#00000000").opacity(row == 2 ? 0.6 : 1).id("row-\\(row)")
            }
        }
    }.fillWidth().fillHeight().background("#ffffff")
    """

    private let steps = ["slide", "wait 0.1", "wait 0.1", "again", "wait 0.1", "part", "wait 0.2", "wait 0.4", "cut", "wait 0.1", "wait 0.2", "wait 0.2", "leave", "wait 0.1", "wait 0.1", "back", "wait 0.1", "wait 0.5"]

    private func picture(after count: Int, rust: Bool, scale: Double, rightToLeft: Bool, round: Int = 0) throws -> Data {
        let was = RustHostedPage.isOn
        defer { RustHostedPage.isOn = was }
        RustHostedPage.isOn = rust
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["round": .int(round)], rightToLeft: rightToLeft)
        screen.clock.uptime = { 0 }
        var time = 1.0, ghost: AnyObject?, frame = CGRect.zero
        func element(_ id: String) throws -> Element {
            var match: Element?
            screen.runtime.root.forEachDescendant { if $0.style.id == id { match = $0 } }
            return try XCTUnwrap(match, id)
        }
        func move(_ id: String, by offset: CGPoint?, fades: Bool = false, from height: CGFloat? = nil, _ curve: String) throws {
            screen.moveRow(try element(id), by: offset, fades: fades, from: height, duration: 0.4, curve: curve)
        }
        func act(_ step: String) throws {
            time += step.hasPrefix("wait") ? Double(step.dropFirst(5))! : 0.001
            switch step {
            case "slide":
                try move("row-1", by: CGPoint(x: 0, y: 60), "easeInOut")
                try move("row-3", by: CGPoint(x: 12, y: -40), fades: true, "linear")
            case "again": try move("row-1", by: CGPoint(x: 0, y: -30.5), fades: true, "easeOut")
            case "part": try move("part-1", by: CGPoint(x: -5, y: 0), "linear")
            case "cut": try move("row-2", by: CGPoint(x: 0, y: 20), from: 8, "easeInOut")
            case "leave":
                let row = try element("row-3")
                (ghost, frame) = (screen.ghost(of: row), screen.shownFrame(of: row).frame)
                screen.runtime.set("rows", .list([.int(1), .int(2), .int(4)]))
                screen.layOut()
                screen.removeGhosts([1, 2, 4])
                try move("row-4", by: CGPoint(x: 0, y: 34), "easeInOut")
                screen.fade(try XCTUnwrap(ghost), as: 3, in: frame, duration: 0.4)
            case "back":
                screen.runtime.set("rows", .list([.int(1), .int(2), .int(3), .int(4)]))
                screen.layOut()
                screen.removeGhosts([1, 2, 3, 4])
                try move("row-4", by: CGPoint(x: 0, y: -34), "easeInOut")
            default: break
            }
        }
        return try captureData(size, scale, frame: { screen.frame(self.size, scale: $0, time: time) }, step: { at in
            XCTAssertEqual(screen.drawsRustPage, rust, "\(at)")
            guard at < count else { return false }
            do { try act(self.steps[at]) } catch { XCTFail("\(at) \(error)") }
            return true
        })
    }

    func testOverlappingPartsOfAFadingRowDifferFromSwift() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { ZStack { }.frame(width: 40, height: 20).background("#c00d20").offset(x: 10, y: 5) }.frame(width: 100, height: 30).background("#500d40").id("row")
        }.fillWidth().fillHeight().background("#ffffff")
        """
        func colors(rust: Bool) throws -> (pictures: [Data], row: [UInt8], part: [UInt8]) {
            let was = RustHostedPage.isOn
            defer { RustHostedPage.isOn = was }
            RustHostedPage.isOn = rust
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
            screen.clock.uptime = { 0 }
            func draw(_ time: Double) throws -> Data {
                let picture = try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: time) })
                XCTAssertEqual(screen.drawsRustPage, rust)
                return picture
            }
            _ = try draw(1)
            var row: Element?
            screen.runtime.root.forEachDescendant { if $0.style.id == "row" { row = $0 } }
            screen.moveRow(try XCTUnwrap(row), by: nil, fades: true, from: nil, duration: 0.4, curve: "linear")
            let start = try draw(1), middle = try draw(1.12), end = try draw(1.5)
            return ([start, end], try pixel(of: middle, 80, 15), try pixel(of: middle, 30, 15))
        }
        let swift = try colors(rust: false), rust = try colors(rust: true)
        XCTAssertEqual(rust.pictures, swift.pictures)
        XCTAssertNotEqual(swift.pictures[0], swift.pictures[1])
        XCTAssertEqual(rust.row, swift.row)
        let opacity = (255 - Double(rust.row[1])) / (255 - 13)
        XCTAssertEqual(opacity, 0.45, accuracy: 0.05)
        for (at, part) in [192.0, 13, 32].enumerated() {
            let alone = part * opacity + 255 * (1 - opacity), over = part * opacity + Double(swift.row[at]) * (1 - opacity)
            XCTAssertEqual(Double(rust.part[at]), alone, accuracy: 1.5, "\(at)")
            XCTAssertEqual(Double(swift.part[at]), over, accuracy: 1.5, "\(at)")
        }
    }

    private func pixels(of picture: Data) throws -> [UInt8] {
        try capturedPixels(picture, byteCount: Int(size.width) * Int(size.height) * 4) { read in
            _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() }
        }
    }

    private func pixel(of picture: Data, _ x: Int, _ y: Int) throws -> [UInt8] {
        let bgra = try pixels(of: picture)
        return [2, 1, 0].map { bgra[(y * Int(size.width) + x) * 4 + $0] }
    }

    func testARoundCornerOfAFadingRowKeepsThePixelsOfTheRowAtRest() throws {
        let leave = try XCTUnwrap(steps.firstIndex(of: "leave"))
        func bytes(_ step: Int, _ rust: Bool) throws -> [UInt8] { try pixels(of: picture(after: step + 1, rust: rust, scale: 1, rightToLeft: false, round: 6)) }
        XCTAssertEqual(try bytes(leave - 1, true), try bytes(leave - 1, false))
        for step in [leave, leave + 1] {
            let swift = try bytes(step, false), rust = try bytes(step, true)
            let apart = zip(swift, rust).map { abs(Int($0) - Int($1)) }
            XCTAssertLessThan(swift[(86 * Int(size.width) + 20) * 4 + 1], 200)
            XCTAssertLessThanOrEqual(apart.max() ?? 0, 25)
            XCTAssertLessThanOrEqual(apart.filter { $0 > 0 }.count, 120)
        }
    }

    func testMovedRowsAreDrawnAsInSwift() throws {
        for (rightToLeft, scale, calm) in [(false, 1.0, false), (true, 2.0, false), (false, 1.0, true)] {
            LoomStandardLibrary.reduceMotionOverride = calm
            defer { LoomStandardLibrary.reduceMotionOverride = nil }
            var shown: Set<Data> = []
            for (at, step) in steps.enumerated() {
                let swift = try picture(after: at + 1, rust: false, scale: scale, rightToLeft: rightToLeft)
                let rust = try picture(after: at + 1, rust: true, scale: scale, rightToLeft: rightToLeft)
                if swift != rust { XCTFail("\(at) \(step), scale \(scale), calm \(calm)") }
                shown.insert(swift)
                if step == "leave" || at > 0 && steps[at - 1] == "leave", scale == 1 { XCTAssertLessThan(try pixel(of: swift, 20, 86)[1], 200, "the row that leaves is seen") }
            }
            XCTAssertGreaterThan(shown.count, 14)
        }
    }

    private let scrolled = ["wheel", "wait 1", "wait 1", "wait 1", "slide", "wait 0.1", "wait 0.5", "leave", "wait 0.1", "wait 0.1", "wait 0.5", "gone", "wait 0.1", "wait 0.5", "twice", "wait 0.1", "wait 0.5", "leave and point", "wait 0.1", "wait 0.5"]

    private func scrolledPicture(_ list: String, keyed: Bool, _ steps: [String], after count: Int, rust: Bool) throws -> (picture: Data, held: Bool) {
        hold(RustHostedPage.isOn, rust) { RustHostedPage.isOn = $0 }
        hold(Screen.rustWheel, true) { Screen.rustWheel = $0 }
        let source = """
        state rows = []
        ScrollView { \(list)(spacing: 3) { for i in rows\(keyed ? " key i" : "") { ZStack { }.frame(width: 160, height: 30).background("#\\(i % 80 + 10)\\(i % 7 + 20)a0").id("row-\\(i)") } } }.frame(width: 200, height: 240).background("#ffffff")
        """
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["rows": .list((0..<200).map(Value.int))])
        screen.clock.uptime = { 0 }
        var time = 1.0, rows = Array(0..<200)
        func element(_ row: Int) throws -> Element {
            screen.wakeHostedPage()
            var match: Element?
            screen.runtime.root.forEachDescendant { if $0.style.id == "row-\(row)" { match = $0 } }
            return try XCTUnwrap(match, "\(row)")
        }
        func move(_ row: Int, by y: CGFloat) throws { screen.moveRow(try element(row), by: CGPoint(x: 0, y: y), fades: false, from: nil, duration: 0.4, curve: "linear") }
        func set(without row: Int) {
            rows.removeAll { $0 == row }
            screen.runtime.set("rows", .list(rows.map(Value.int)))
            screen.layOut()
        }
        func leave(_ row: Int) throws {
            let view = try element(row), ghost = try XCTUnwrap(screen.ghost(of: view)), frame = screen.shownFrame(of: view).frame
            set(without: row)
            screen.fade(ghost, as: row, in: frame, duration: 0.4)
        }
        let picture = try captureData(size, 1, frame: { screen.frame(self.size, scale: $0, time: time) }, step: { at in
            guard at < count else { return false }
            let step = steps[at]
            time += step.hasPrefix("wait") ? Double(step.dropFirst(5))! : 0.001
            do {
                switch step {
                case "wheel": _ = screen.scroll(CGPoint(x: 100, y: 120), dx: 0, dy: -2000, precise: true)
                case "slide":
                    try move(63, by: 50)
                    try move(65, by: -20)
                case "leave":
                    try leave(64)
                    try move(65, by: 33)
                case "gone":
                    try move(63, by: 40)
                    try move(65, by: 40)
                    set(without: 65)
                case "twice":
                    set(without: 62)
                    try move(66, by: 33)
                    try leave(63)
                    try move(67, by: 66)
                case "leave and point":
                    try leave(68)
                    screen.move(CGPoint(x: 100, y: 100), held: false)
                default: break
                }
            } catch { XCTFail("\(at) \(step) \(error)") }
            return true
        })
        return (picture, screen.drawsRustPage)
    }

    func testMovesInAScrolledListStayWithTheirRows() throws {
        for (list, keyed) in [("LazyVStack", true), ("VStack", true), ("LazyVStack", false), ("VStack", false)] {
            var shown: Set<Data> = []
            let steps = keyed ? scrolled : scrolled.filter { $0 != "twice" }
            for count in 4 ... steps.count {
                let swift = try scrolledPicture(list, keyed: keyed, steps, after: count, rust: false), rust = try scrolledPicture(list, keyed: keyed, steps, after: count, rust: true)
                XCTAssertTrue(rust.held, "\(list) \(keyed) \(count) \(steps[count - 1])")
                XCTAssertLessThanOrEqual(try zip(pixels(of: swift.picture), pixels(of: rust.picture)).map { abs(Int($0) - Int($1)) }.max() ?? 0, 1, "\(list) \(keyed) \(count) \(steps[count - 1])")
                shown.insert(swift.picture)
            }
            XCTAssertGreaterThan(shown.count, 10, list)
        }
    }
}
#endif
