@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
@testable import LoomCore
import XCTest

final class RowReplayTests: ScreenTestCase {

    private let source = """
    state rows = []
    state ink = "text"
    ScrollView {
        VStack(spacing: 6) {
            for row in rows key row.id {
                HStack(spacing: 8) {
                    Circle().fill("accent").frame(width: 28, height: 28)
                    VStack(alignment: "leading", spacing: 3) {
                        Text(row.title).font(size: 13, weight: "bold")
                        Text(row.body).font(size: 12).color("secondary")
                        Text("plain")
                        if row.id % 4 == 0 { Text("slanted").font(size: 11).transform(matrix: [1, 0.2, 0, 1, 4, 0]) }
                        if row.id % 4 == 2 { HStack(spacing: 4) { for n in [1, 2] key n { HStack { Rect().fill("accent").frame(width: 6 + n, height: 8) } } }.replicate(count: 3, x: 30, opacity: -0.2) }
                        if row.id % 4 == 3 { Text("round the edge").font(size: 10).frame(width: 90, height: 40).alongPath(radius: 12, speed: 20) }
                        if row.live > 0 { Text("live").font(size: 11).keyframes(opacity: [1, 0.2, 1], duration: 0.4, repeat: true, restart: row.live) }
                        ZStack { Rect().fill("red").frame(width: 60, height: 20) Text("cut off here") }.frame(width: 40, height: 14).cornerRadius(5).clip()
                    }
                    .padding(8).background("surface").cornerRadius(10).border("separator", width: 1)
                }
                .padding(4).hoverColor("highlight").animation(0.2)
            }
        }
    }
    .color(ink).fillWidth().fillHeight().id("feed")
    """

    private func rows(_ count: Int, edited: Int? = nil) -> Value {
        .list((0..<count).map { i in
            .record(["id": .int(i), "title": .string("Row \(i)"), "body": .string(i == edited ? "edited" : String(repeating: "word \(i) ", count: 1 + i % 5)), "live": .int(i % 4 == 1 ? (i == 25 && edited != nil ? 2 : 1) : 0)])
        })
    }

    private func feed(_ change: String = "", steps: Int, scale: Double, reuses: Bool) throws -> (picture: Data, replayed: Int) {
        let size = CGSize(width: 260, height: 300), source = source.replacingOccurrences(of: ".padding(4)", with: ".padding(4)" + change)
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["rows": rows(30)])
        screen.painter.reusesRows = reuses
        let picture = try film(screen, size, scale, steps: steps) { step in
            screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: step % 9 == 8 ? 11.3 : step % 5 == 4 ? -3.7 : -6, precise: true)
            switch step {
            case 8: screen.change(0) { $0.set("rows", self.rows(30, edited: 2)) }
            case 14: screen.move(CGPoint(x: 120, y: 90), held: false)
            case 20: screen.change(0) { $0.set("ink", "accent") }
            case 26: screen.repaint(dark: true)
            case 32: screen.change(0.2) { $0.set("rows", self.rows(31, edited: 3)) }
            default: break
            }
        }
        return (picture, screen.painter.replayed)
    }

    func testReplayedRowsLookLikePaintedOnes() throws {
        for scale in [1.0, 2] {
            for steps in [3, 7, 9, 13, 15, 18, 21, 25, 27, 31, 33, 37, 48] {
                let painted = try feed(steps: steps, scale: scale, reuses: false), replayed = try feed(steps: steps, scale: scale, reuses: true)
                XCTAssertEqual(painted.replayed, 0)
                XCTAssertGreaterThan(replayed.replayed, 0)
                XCTAssertEqual(replayed.picture, painted.picture, "step \(steps) at \(scale)x")
            }
        }
    }

    private let shelf = """
    state count = 0
    state late = false
    VStack(spacing: 4) {
        Rect().fill("accent").frame(width: 10 + count, height: 12)
        ScrollView {
            VStack(spacing: 6) {
                for i in range(20) key i {
                    HStack(spacing: 6) {
                        PICTURE
                        Rect().fill("red").frame(width: 60, height: 20)
                    }
                    .padding(4).background("surface").cornerRadius(8)
                }
            }
        }
        .fillWidth().grow()
    }
    .fillWidth().fillHeight()
    """

    private func shelf(_ picture: String, steps: Int, scrolls: Bool = false, reuses: Bool = true, each: @escaping (Screen, Int) -> Void = { _, _ in }) throws -> (picture: Data, replayed: Int) {
        let folder = try temporaryFolder()
        let leaf = """
        <svg width="24" height="24" viewBox="0 0 24 24"><linearGradient id="g"><stop stop-color="#00aa44"/><stop offset="1" stop-color="#0044aa"/></linearGradient>\
        <path d="M12 2C18 6 22 10 20 20C10 22 4 16 2 6L7 9Z" fill="url(#g)"/><path d="M3 21L21 3" stroke="currentColor" stroke-width="2" stroke-dasharray="4 3"/></svg>
        """
        try Data(leaf.utf8).write(to: folder.appendingPathComponent("leaf.svg"))
        let devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        try FileManager.default.copyItem(at: devkit.appendingPathComponent("media/fixtures/sample.png"), to: folder.appendingPathComponent("late.png"))
        try Data(#"{"late": {"file": "late.png"}}"#.utf8).write(to: folder.appendingPathComponent("icons.json"))
        let page = folder.appendingPathComponent("page.loom"), size = CGSize(width: 160, height: 240)
        try Data(shelf.replacingOccurrences(of: "PICTURE", with: picture).utf8).write(to: page)
        let screen = try Screen(Options([page.path, "--icons", folder.path, "--size", "160,240"]))
        var earlier = 0
        screen.painter.reusesRows = reuses
        let picture = try film(screen, size, 2, steps: steps) { step in
            if step == 0 { earlier = screen.painter.replayed }
            screen.change(0) { $0.set("count", .int(step)) }
            if scrolls { screen.scroll(CGPoint(x: 80, y: 120), dx: 0, dy: step == 5 ? 4 : -7, precise: true) }
            each(screen, step)
        }
        return (picture, screen.painter.replayed - earlier)
    }

    func testRowsWithAnIconAreCopiedLikeRowsWithoutOne() throws {
        let plain = "Rect().frame(width: 24, height: 24)", still = try shelf(plain, steps: 6).replayed, scrolled = try shelf(plain, steps: 6, scrolls: true).replayed
        XCTAssertGreaterThan(still, 0)
        XCTAssertGreaterThan(scrolled, 0)
        let singlePicturesCopyPaths = loom_glass_supported()
        for (icon, copiesAtRest, copiesWhileScrolling) in [("leaf", singlePicturesCopyPaths, false), ("nothing", true, true), ("avatar:Ann Lee", true, true)] {
            let picture = "Image(\"\(icon)\").color(\"accent\").frame(width: 24, height: 24)"
            for scrolls in [false, true] {
                let painted = try shelf(picture, steps: 6, scrolls: scrolls, reuses: false), copied = try shelf(picture, steps: 6, scrolls: scrolls)
                XCTAssertEqual(painted.replayed, 0)
                XCTAssertEqual(copied.replayed, scrolls ? (copiesWhileScrolling ? scrolled : 0) : (copiesAtRest ? still : 0), "\(icon), scrolls: \(scrolls)")
                XCTAssertEqual(copied.picture, painted.picture, "\(icon), scrolls: \(scrolls)")
            }
        }
    }

    func testARowWithASpinnerIsPaintedAgain() throws {
        let spinner = "Spinner().frame(width: 24, height: 24)"
        for scrolls in [false, true] {
            let painted = try shelf(spinner, steps: 6, scrolls: scrolls, reuses: false), copied = try shelf(spinner, steps: 6, scrolls: scrolls)
            XCTAssertEqual(copied.replayed, 0, "scrolls: \(scrolls)")
            XCTAssertEqual(copied.picture, painted.picture, "scrolls: \(scrolls)")
        }
    }

    private func load(_ screen: Screen) {
        let limit = Date(timeIntervalSinceNow: 10)
        while screen.images.handles.values.contains(where: { loom_image_state($0) == 0 }), limit.timeIntervalSinceNow > 0 { Thread.sleep(forTimeInterval: 0.005) }
    }

    func testRowsWithOnePictureInTwoColorsAreCopied() throws {
        let one = "\"accent\"", two = "i % 2 == 0 ? \"accent\" : \"red\"", swapped = "(i % 2 == 0) == (count < 3) ? \"accent\" : \"red\"", blinks = "i == 1 && count % 2 == 0 ? \"green\" : \(two)"
        for name in ["star.fill", "late", "hosted"] {
            func shown(_ color: String, steps: Int, scrolls: Bool, reuses: Bool = true) throws -> (picture: Data, replayed: Int) {
                try shelf("Image(\"\(name)\").color(\(color)).tint(\(color)).frame(width: 24, height: 24)", steps: steps, scrolls: scrolls, reuses: reuses) { screen, step in
                    if step == 0 { self.load(screen) }
                    if step == 0, name == "hosted" {
                        let id = loom_image_create()
                        XCTAssertTrue(loom_image_show(id, 1, 1, [255, 255, 255, 255], 4))
                        screen.images.host = { asked, _ in asked == name ? HostPicture(id: id) : nil }
                        screen.painter.rows = [:]
                    }
                    guard step == 7, reuses else { return }
                    for picture in screen.painter.rows.values.filter({ $0.number == loom_replay_number() }).flatMap(\.pictures) where picture.id != 0 {
                        XCTAssertNotEqual(picture.tint, 0, name)
                        XCTAssertEqual(loom_image_keep(picture.id, picture.tint), picture.stamp, "\(name) \(color)")
                    }
                }
            }
            for scrolls in [false, true] {
                XCTAssertNotEqual(try shown(two, steps: 8, scrolls: scrolls).picture, try shown(one, steps: 8, scrolls: scrolls).picture)
                for color in [two, swapped, blinks] {
                    for steps in [5, 8] {
                        XCTAssertEqual(try shown(color, steps: steps, scrolls: scrolls).picture, try shown(color, steps: steps, scrolls: scrolls, reuses: false).picture, "\(name) \(color), scrolls: \(scrolls), step \(steps)")
                    }
                }
                guard name != "late" else { continue }
                let still = try shown(one, steps: 8, scrolls: scrolls).replayed
                XCTAssertGreaterThan(still, 0)
                XCTAssertEqual(try shown(two, steps: 8, scrolls: scrolls).replayed, still, name)
                XCTAssertTrue((1..<still).contains(try shown(swapped, steps: 8, scrolls: scrolls).replayed), name)
            }
        }
    }

    func testAnIconGivesWayToAPictureThatArrivesLate() throws {
        func shown(reuses: Bool, arrives: Bool) throws -> Data {
            var isLoading = true
            return try shelf("Image(late ? \"late\" : \"leaf\").frame(width: 24, height: 24).crossfade(0.1)", steps: 20, reuses: reuses) { screen, step in
                switch step {
                case 0:
                    let state = screen.images.probe
                    screen.images.probe = { isLoading ? (0, .zero) : state($0) }
                case 3: screen.change(0) { $0.set("late", .bool(true)) }
                case 8 where arrives:
                    self.load(screen)
                    isLoading = false
                default: break
                }
            }.picture
        }
        let painted = try shown(reuses: false, arrives: true)
        XCTAssertNotEqual(painted, try shown(reuses: false, arrives: false))
        XCTAssertEqual(try shown(reuses: true, arrives: true), painted)
    }

    private let deep = ".rotation3D(30, axis: \"y\", perspective: 300)"

    func testAnIconTurnedWithDepthIsPaintedInEveryFrame() throws {
        let icon = "Image(\"leaf\").color(\"accent\").frame(width: 24, height: 24)"
        for scrolls in [false, true] {
            let painted = try shelf(icon + deep, steps: 6, scrolls: scrolls, reuses: false), shown = try shelf(icon + deep, steps: 6, scrolls: scrolls)
            XCTAssertEqual(shown.replayed, 0)
            XCTAssertEqual(shown.picture, painted.picture, "scrolls: \(scrolls)")
            XCTAssertNotEqual(shown.picture, try shelf(icon, steps: 6, scrolls: scrolls).picture)
        }
    }

    func testTheRowsOfAListTurnedWithDepthStayInPlace() throws {
        let row = "Rect().fill(\"red\").frame(width: 30, height: 12)"
        let painted = try scrolled(row, look: deep, reuses: false), shown = try scrolled(row, look: deep, reuses: true)
        XCTAssertEqual(shown.picture, painted.picture)
        XCTAssertNotEqual(shown.picture, try scrolled(row, reuses: true).picture)
    }

    func testARowIsPaintedInEveryFrameWhileAPathMovesAViewInIt() throws {
        let row = "Rect().fill(\"red\").frame(width: 30, height: 12)", path = ".scrollPath(offset: 0, at: [0, 100], x: [0, 40])"
        let painted = try scrolled(row + path, reuses: false), shown = try scrolled(row + path, reuses: true)
        XCTAssertEqual(shown.picture, painted.picture)
        XCTAssertNotEqual(shown.picture, try scrolled(row, reuses: true).picture)
        XCTAssertGreaterThan(try scrolled(row, reuses: true).replayed, 0)
    }

    func testARowWithAMatrixIsPaintedInEveryFrame() throws {
        for matrix in ["[1.1, 0, 0, 1.1, 8, 0]", "[1, 0.1, 0, 0.9, 0, 0]"] {
            let change = ".transform(matrix: \(matrix))"
            for steps in [9, 33] {
                let painted = try feed(change, steps: steps, scale: 1, reuses: false), shown = try feed(change, steps: steps, scale: 1, reuses: true)
                XCTAssertEqual(shown.replayed, 0)
                XCTAssertEqual(shown.picture, painted.picture, "\(matrix) step \(steps)")
            }
        }
    }

    private let list = """
    state rows = []
    state open = -1
    state marked = -1
    state gone = -1
    ScrollView {
        VStack(spacing: 4) {
            for row in rows key row {
                if row != gone {
                    HStack(spacing: 6) {
                        Rect().fill("accent").frame(width: open == row ? 90 : 20, height: 20).opacity(open == row ? 0.4 : 1)
                        if row == 3 { Circle().fill("red").frame(width: 8, height: 8).keyframes(opacity: [0.2, 1], duration: 0.05) }
                        Text("Row \\(row)").font(size: 13)
                        if marked == row { HStack { Rect().fill(open == row ? "accent" : "red").frame(width: 16, height: 16) }.transition("fade/0.2/linear|fade/0.2/linear") }
                    }
                    .padding(4).fillWidth().background(open == row ? "highlight" : "surface").transition("fade/0.2/linear|fade/0.2/linear")
                }
            }
        }
    }
    .fillWidth().fillHeight()
    """

    private func play(of source: String? = nil, _ steps: Int, scale: Double = 2, reuses: Bool, _ act: @escaping (Int, Screen) -> Void) throws -> (picture: Data, replays: [Int]) {
        let size = CGSize(width: 260, height: 300)
        let screen = try Screen(document: LoomCompiler.compile(source ?? list), title: "", size: size, state: ["rows": numbers(0..<40)])
        var time = 0.0, counts: [Int] = []
        screen.painter.reusesRows = reuses
        screen.clock.uptime = { time }
        let picture = try captureData(size, scale, frame: { screen.frame(size, scale: $0, time: time) }, step: { step in
            counts.append(screen.painter.replayed)
            guard step < steps else { return false }
            time = Double(step + 1) / 60
            act(step, screen)
            return true
        })
        return (picture, zip(counts.dropFirst(), counts).map { $0 - $1 })
    }

    private func numbers(_ values: some Sequence<Int>) -> Value { .list(values.map(Value.int)) }

    private func compare(of source: String? = nil, _ steps: some Sequence<Int>, scale: Double = 2, _ act: @escaping (Int, Screen) -> Void) throws {
        for count in steps {
            let painted = try play(of: source, count, scale: scale, reuses: false, act), replayed = try play(of: source, count, scale: scale, reuses: true, act)
            XCTAssertEqual(replayed.picture, painted.picture, "step \(count) at \(scale)x")
        }
    }

    func testRowsReplayWhileAnotherRowMoves() throws {
        func act(_ step: Int, _ screen: Screen) {
            if step == 3 { screen.change(0.3) { $0.set("open", .int(3)) } }
            if step == 10 { screen.change(0.3) { $0.set("open", .int(5)) } }
        }
        try compare([4, 5, 8, 11, 12, 17, 21, 22, 23, 28, 29, 30, 34], act)
        let replays = try play(40, reuses: true, act).replays
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(replays[6..<30].min()), 6)
        XCTAssertGreaterThan(try XCTUnwrap(replays.last), try XCTUnwrap(replays[6..<30].max()))
    }

    func testRowsAreDrawnAfreshOnlyWhileOneOfThemPulses() throws {
        let source = """
        state rows = []
        ScrollView {
            VStack(spacing: 4) { for row in rows key row { HStack { Rect().fill("accent").frame(width: 60, height: 20).id("row-" + row) }.padding(4).fillWidth() } }
        }
        .fillWidth().fillHeight()
        """
        func find(_ id: String, in e: Element) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap { find(id, in: $0) }.first }
        func act(_ step: Int, _ screen: Screen) {
            if step == 10, let row = find("row-3", in: screen.runtime.root) { screen.painter.pulses.begin(row, from: 1, at: screen.clock.now) }
        }
        try compare(of: source, [12, 40, 68, 75], act)
        let replays = try play(of: source, 90, reuses: true, act).replays
        XCTAssertGreaterThan(try XCTUnwrap(replays[5..<10].min()), 0)
        XCTAssertEqual(replays[12..<68].max(), 0)
        XCTAssertGreaterThan(try XCTUnwrap(replays[80...].min()), 0)
    }

    func testARowLightsUpInItsCardWhileTheOtherRowsReplay() throws {
        let source = """
        state rows = []
        ScrollView {
            VStack(spacing: 4) {
                for row in rows key row {
                    VStack(spacing: 0) { Rect().fill("red").frame(width: 60, height: 14) Rect().fill("accent").frame(width: 40, height: 14) }.padding(4).fillWidth().background("surface").cornerRadius(9).clip().id("card-" + row)
                }
            }
        }
        .fillWidth().fillHeight()
        """
        func find(_ id: String, in e: Element) -> Element? { e.style.id == id ? e : e.children.lazy.compactMap { find(id, in: $0) }.first }
        func act(_ step: Int, _ screen: Screen) {
            guard step == 10, let card = find("card-3", in: screen.runtime.root) else { return }
            let start = screen.clock.now
            screen.painter.lights.add(RevealLights.Light(ink: Ink(1, 0, 0, 1), start: start, opacity: { LoomRevealMotion.pulse(from: 0, at: $0 - start) }, place: { (card, CGRect(x: 0, y: 18, width: 260, height: 14)) }))
        }
        try compare(of: source, [12, 40, 68, 75], act)
        XCTAssertNotEqual(try play(of: source, 40, reuses: true, act).picture, try play(of: source, 5, reuses: true, act).picture)
        XCTAssertEqual(try play(of: source, 75, reuses: true, act).picture, try play(of: source, 5, reuses: true, act).picture)
        XCTAssertGreaterThan(try XCTUnwrap(try play(of: source, 90, reuses: true, act).replays[5...].min()), 0)
    }

    func testRowsThatLeaveTheWindowDuringAnAnimatedChange() throws {
        try compare([4, 5, 7, 9, 10, 12, 15, 16, 19, 24, 27, 33, 36]) { step, screen in
            if step == 3 { screen.change(0.3) { $0.set("rows", self.numbers(Array(1..<40) + [0])) } }
            if step == 8 { screen.change(0.3) { $0.set("rows", self.numbers([1, 2, 100, 3] + Array(5..<40) + [0])) } }
            if step == 14 { screen.change(0.3) { $0.set("rows", self.numbers([35, 1, 2, 100, 3] + Array(5..<35) + Array(36..<40) + [0])) } }
        }
    }

    func testALeavingRowDoesNotKeepTheViewThatMovedOut() throws {
        for order in ["\(leavingList)\n\(arrivingCard)", "\(arrivingCard)\n\(leavingList)"] {
            let source = "state rows = []\nstate open = -1\nZStack(alignment: .topLeading) { \(order) }.fillWidth().fillHeight()"
            try compare(of: source, [2, 4, 5, 6, 9, 14, 18, 24, 30, 40]) { step, screen in
                if step == 3 { screen.change(0) { $0.set("open", .int(3)) } }
                if step == 20 { screen.change(0) { $0.set("open", .int(-1)) } }
            }
        }
    }

    private let leavingList = """
    if open < 0 {
        VStack(spacing: 4) {
            for row in rows key row {
                HStack(spacing: 6) {
                    Rect().fill("red").frame(width: 20, height: 20).matchedGeometry("card\\(row)").animation("linear", duration: 0.2)
                    Text("Row \\(row)").font(size: 13)
                }
                .padding(4).fillWidth().background("surface")
            }
        }.transition("fade/0.2/linear|fade/0.2/linear")
    }
    """
    private let arrivingCard = """
    if open >= 0 { Rect().fill("accent").frame(width: 120, height: 90).matchedGeometry("card\\(open)").animation("linear", duration: 0.2).margin(leading: 100, top: 150) }
    """

    func testAViewThatMovesOutOfARowPastTheWindow() throws {
        let source = """
        state rows = []
        state open = false
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 4) {
                    for row in rows key row {
                        HStack(spacing: 6) {
                            Rect().fill("accent").frame(width: 20, height: 20)
                            if row == 20 && !open { Rect().fill("red").frame(width: 30, height: 20).matchedGeometry("card") }
                        }.padding(4).fillWidth().background("surface")
                    }
                }
            }.fillWidth().fillHeight()
            if open { Rect().fill("red").frame(width: 60, height: 40).margin(leading: 100, top: 60).matchedGeometry("card").animation("linear", duration: 0.3) }
        }.fillWidth().fillHeight()
        """
        for duration in [0, 0.3] {
            func act(_ step: Int, _ screen: Screen) { if step == 3 { screen.change(duration) { $0.set("open", .bool(true)) } } }
            try compare(of: source, [3, 4, 5, 8, 12, 16, 24], act)
            XCTAssertNotEqual(try play(of: source, 12, reuses: true, act).picture, try play(of: source, 24, reuses: true, act).picture)
        }
    }

    func testRowsReplayWhileAnotherFades() throws {
        func act(_ step: Int, _ screen: Screen) {
            switch step {
            case 3: screen.change(0) { $0.set("marked", .int(2)) }
            case 8: screen.change(0) { $0.set("marked", .int(4)) }
            case 9: screen.change(0.3) { $0.set("open", .int(4)) }
            case 14: screen.change(0) { $0.set("gone", .int(1)) }
            case 22: screen.change(0) { $0.set("gone", .int(5)) }
            default: break
            }
        }
        try compare([4, 5, 9, 10, 12, 15, 16, 20, 23, 25, 27, 30, 36], act)
        let replays = try play(40, reuses: true, act).replays
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(replays[5..<14].min()), 5)
    }

    func testRowsThatEnterWithKeyframesKeepTheirClock() throws {
        let source = """
        state rows = []
        state open = false
        VStack(spacing: 2) {
            for row in rows key row {
                if open { ZStack { Rect().fill("red").frame(width: 12, height: 12) }.keyframes(opacity: [1, 0.2, 1], duration: 0.3, repeat: true).transition("grow/0.2/linear|") }
            }
        }
        """
        try compare(of: source, [3, 4, 5, 6, 9, 14, 20]) { step, screen in if step == 2 { screen.change(0) { $0.set("open", .bool(true)) } } }
    }

    func testRowsThatMoveToAnEdgeBetweenPixels() throws {
        let source = """
        state rows = []
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 3) {
                    for row in rows key row { ZStack(alignment: .topLeading) { Rect().fill("red").frame(width: 60, height: 12).offset(y: 1) }.frame(width: 80, height: 16) }
                }
            }.fillWidth().frame(height: 110)
        }.padding(0.13).fillWidth().fillHeight()
        """
        func act(_ step: Int, _ screen: Screen) {
            if step == 3 || step == 8 { screen.scroll(CGPoint(x: 100, y: 60), dx: 0, dy: step == 3 ? -24 : 19, precise: true) }
        }
        try compare(of: source, [4, 7, 9, 10, 12], scale: 1, act)
        try compare(of: source, [4, 7, 9, 10, 12], act)
    }

    func testViewsInsideAClippedRowReplayWhileItMoves() throws {
        let source = """
        state rows = []
        ScrollView {
            VStack(spacing: 4) {
                for row in rows key row {
                    HStack(spacing: 6) {
                        Rect().fill("red").frame(width: 10, height: 10).keyframes(opacity: [0.2, 1], duration: 5)
                        ZStack { Rect().fill("accent").frame(width: 60, height: 30) }.frame(width: 40, height: 20)
                    }.padding(4).background("surface").clip()
                }
            }
        }.fillWidth().fillHeight()
        """
        func act(_ step: Int, _ screen: Screen) { screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -6, precise: true) }
        try compare(of: source, [3, 6, 9], act)
        let replays = try play(of: source, 9, reuses: true, act).replays
        XCTAssertGreaterThan(try XCTUnwrap(replays[4...].min()), 5)
    }

    func testRowsCutByTheEdgeReplayInTheirPlace() throws {
        let source = """
        state rows = []
        state tall = 205
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 4) {
                    for row in rows key row {
                        HStack(spacing: 6) {
                            Rect().fill(row % 2 == 0 ? "accent" : "red").frame(width: 20, height: 40)
                            if row == 1 { Image("icon.unknown").frame(width: 16, height: 16) }
                            if row % 3 == 0 { ZStack { Rect().fill("green").frame(width: 64, height: 32) }.frame(width: 40, height: 40).cornerRadius(9).clip() }
                            if row == 2 { Circle().fill("green").frame(width: 16, height: 16).offset(x: 100, y: 100) }
                            VStack(alignment: "leading", spacing: 2) { for line in [1, 2, 3] key line { Text("Line \\(line)").font(size: 10) } }
                        }.padding(4).background("surface").cornerRadius(7).shadow(color: "text", radius: 6, opacity: 0.5)
                    }
                }
            }.fillWidth().frame(height: tall)
        }.fillWidth().fillHeight()
        """
        func act(_ step: Int, _ screen: Screen) {
            switch step {
            case 4, 5: screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -7, precise: true)
            case 9: screen.change(0) { $0.set("tall", .double(231)) }
            case 13: screen.change(0) { $0.set("tall", .double(190)) }
            case 17: screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -80.4, precise: true)
            default: break
            }
        }
        for scale in [1.0, 1.25, 1.5, 2] { try compare(of: source, [3, 5, 6, 7, 10, 11, 14, 15] + (scale == scale.rounded() ? [18, 19, 22] : []), scale: scale, act) }
        let replays = try play(of: source, 22, reuses: true, act).replays
        XCTAssertEqual(replays[2], 6)
        XCTAssertLessThan(replays[5], 6)
        XCTAssertEqual(replays[9], 0)
        XCTAssertEqual(replays[12], 6)
        XCTAssertEqual(replays[21], 7)
    }

    func testAViewThatTheHostHidesInsideARow() throws {
        func act(_ step: Int, _ screen: Screen) {
            guard step == 4 || step == 10 else { return }
            var views: [Element] = []
            screen.runtime.root.forEachDescendant { if $0.kind == .rect { views.append($0) } }
            for view in views { screen.painter.conceal(view, step == 4) }
        }
        try compare([5, 6, 9, 11, 12, 15], act)
        let replays = try play(16, reuses: true, act).replays
        XCTAssertGreaterThan(replays[8], 5)
        XCTAssertGreaterThan(replays[14], 5)
    }

    private func messages(_ part: String, steps: Int, scale: Double = 1, resizes: Range<Int> = 0..<0, reuses: Bool) throws -> (picture: Data, replayed: Int, kept: Int, resting: Int) {
        let size = CGSize(width: 200, height: 220)
        let document = try LoomCompiler.compile("""
        ScrollView { for n in \(Array(0..<20)) key n {
            ZStack(alignment: .topLeading) { \(part) Text("Row \\(n)").font(size: 12) }.fillWidth().frame(height: 36).hoverColor("highlight")
        } }.fillWidth().fillHeight()
        """)
        let folder = try temporaryFolder(), media = folder.appendingPathComponent("media.json"), devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        for name in ["sample.png", "sample.gif"] { try FileManager.default.copyItem(at: devkit.appendingPathComponent("media/fixtures/" + name), to: folder.appendingPathComponent(name)) }
        try #"{"still": "sample.png", "moving": "sample.gif"}"#.write(to: media, atomically: true, encoding: .utf8)
        let screen = try Screen(document: document, title: "", size: size, state: [:], images: Images(icons: nil, media: media))
        var time = 0.0, now = size
        screen.painter.reusesRows = reuses
        screen.clock.uptime = { time }
        let picture = try captureData(size, scale, frame: { screen.frame(now, scale: $0, time: time) }, step: { step in
            guard step < steps else { return false }
            time = Double(step + 1) / 60
            if resizes.contains(step) {
                now.width = size.width - CGFloat(step * 7 % 60)
            } else if step % 3 != 2 {
                screen.scroll(CGPoint(x: 60, y: 60), dx: 0, dy: step % 7 == 6 ? 5.5 : -4, precise: true)
            }
            if step == 9 { screen.move(CGPoint(x: 80, y: 90), held: false) }
            return true
        })
        let rows = screen.painter.rows.values
        if reuses, part.contains("still") { XCTAssertEqual(Set(rows.flatMap(\.pictures).map(\.tint)).subtracting([0]).count, 2, "each color of the mask is kept") }
        return (picture, screen.painter.replayed, rows.filter { $0.setting != nil && $0.record.end > $0.record.start }.count, rows.filter { $0.rests > 0 }.count)
    }

    private let raised = #"Rect().fill("red").frame(width: 50, height: 20).zIndex(1) Rect().fill("accent").frame(width: 30, height: 30)"#

    func testRowsWithMasksAndRaisedChildrenAreCopiedLikePlainOnes() throws {
        let whole = [raised, #"Rect().fill("red").frame(width: 40, height: 20).mask("")"#]
        let cut = [#"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask("circle")"#,
                   #"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 6).mask("capsule")"#,
                   #"HStack { Rect().fill("red").frame(width: 20, height: 20).mask(image: "still") Rect().fill("red").border("accent", width: 3).frame(width: 20, height: 20).mask(image: "still") }"#,
                   #"HStack { Text("12").font(size: 10) }.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: false, shadow: false, look: "baked")"#]
        for scale in [1.0, 2] {
            for steps in [2, 8, 13, 24] {
                let plain = try messages(#"Rect().fill("red").frame(width: 40, height: 20)"#, steps: steps, scale: scale, reuses: true)
                for part in whole + cut {
                    let painted = try messages(part, steps: steps, scale: scale, reuses: false), copied = try messages(part, steps: steps, scale: scale, reuses: true)
                    if whole.contains(part) { XCTAssertEqual(copied.replayed, plain.replayed, "\(part) step \(steps)") }
                    XCTAssertGreaterThan(copied.replayed, 0, "\(part) step \(steps)")
                    XCTAssertEqual(copied.picture, painted.picture, "\(part) step \(steps) at \(scale)x")
                }
            }
        }
    }

    func testRowsWithOtherMasksLookLikePaintedOnes() throws {
        for part in [#"ZStack { Rect().fill("red").frame(width: 40, height: 20) Text("cut").font(size: 14) }.frame(width: 40, height: 20).mask("capsule")"#,
                     #"HStack { Text("12").font(size: 10) }.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: true, shadow: true, look: "baked")"#,
                     #"Rect().fill("red").frame(width: 40, height: 20).mask(image: "missing")"#,
                     #"Text("loading").font(size: 14).mask("shimmer")"#,
                     #"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask(path: "M0 0H40V10H20V20H0Z")"#,
                     #"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask(path: "M6 10 H34", outline: [12, 6], fillRule: "evenOdd")"#,
                     #"Rect().fill("red").frame(width: 40, height: 20).mask { Circle().fill("text").frame(width: 14, height: 14) }"#] {
            for steps in [2, 8, 13, 24] {
                let painted = try messages(part, steps: steps, reuses: false), copied = try messages(part, steps: steps, reuses: true)
                XCTAssertEqual(copied.picture, painted.picture, "\(part) step \(steps)")
            }
        }
    }

    func testARowWithAMovingOrMissingMaskPictureIsPaintedInEveryFrame() throws {
        for name in ["moving", "missing"] {
            XCTAssertEqual(try messages("Rect().fill(\"red\").frame(width: 40, height: 20).mask(image: \"\(name)\")", steps: 13, reuses: true).kept, 0, name)
        }
    }

    func testAChildRaisedInsideAComponentIsPaintedOnTop() throws {
        func page(_ body: String) throws -> Data {
            let document = try LoomCompiler.compile("component Card() { ZStack { for part in [1] key part { content } Rect().fill(\"accent\").frame(width: 30, height: 30) } } for n in [1, 2] key n { \(body) }"), size = CGSize(width: 80, height: 120)
            let screen = try Screen(document: document, title: "", size: size, state: [:])
            return try captureData(size, 1, frame: { screen.frame(size, scale: $0, time: 0) }, step: { $0 < 3 })
        }
        let red = #"Rect().fill("red").frame(width: 50, height: 20)"#
        XCTAssertEqual(try page("Card { \(red).zIndex(1) }"), try page("ZStack { \(raised) }"))
        XCTAssertNotEqual(try page("Card { \(red).zIndex(1) }"), try page("Card { \(red) }"))
    }

    func testRowsRestWhileTheirListIsResizedAndAreCopiedAfterwards() throws {
        for steps in [6, 12, 21, 40] {
            let painted = try messages(raised, steps: steps, resizes: 3..<20, reuses: false), copied = try messages(raised, steps: steps, resizes: 3..<20, reuses: true)
            XCTAssertEqual(copied.picture, painted.picture, "step \(steps)")
        }
        let resized = try messages(raised, steps: 20, resizes: 3..<20, reuses: true), settled = try messages(raised, steps: 40, resizes: 3..<20, reuses: true)
        XCTAssertGreaterThan(resized.resting, 3)
        XCTAssertEqual(settled.resting, 0)
        XCTAssertGreaterThan(settled.replayed, resized.replayed + 40)
    }

    private func lively(_ order: String = "") -> String {
        """
        state rows = []
        state open = -1
        state tall = 205
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 4) {
                    \(order)
                    for row in rows key row {
                        ZStack(alignment: .topLeading) {
                            \(raised)
                            Rect().fill("green").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 60, y: 26).mask("circle")
                            Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 110).mask("capsule")
                            HStack { Text("12").font(size: 10) }.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: false, shadow: false, look: "baked").offset(x: 160)
                            Rect().fill("accent").frame(width: open == row ? 90 : 20, height: 8).offset(y: 24).opacity(open == row ? 0.4 : 1)
                            Text("Row \\(row)").font(size: 12)
                        }.frame(width: 220, height: 36)
                    }
                }
            }.fillWidth().frame(height: tall)
        }.fillWidth().fillHeight()
        """
    }

    func testMasksAndRaisedChildrenAtTheEdgeAreCopiedInTheirPlace() throws {
        func act(_ step: Int, _ screen: Screen) {
            switch step {
            case 4, 5: screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -7, precise: true)
            case 9: screen.change(0) { $0.set("tall", .double(231)) }
            case 13: screen.change(0) { $0.set("tall", .double(190)) }
            case 17: screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -81, precise: true)
            default: break
            }
        }
        for scale in [1.0, 1.5, 2] { try compare(of: lively(), [3, 5, 6, 7, 10, 11, 14, 15] + (scale == 1.5 ? [] : [18, 19, 22]), scale: scale, act) }
        let replays = try play(of: lively(), 22, reuses: true, act).replays
        XCTAssertEqual([replays[2], replays[8], replays[12], replays[21]], [40, 40, 40, 40])
    }

    func testMasksAndRaisedChildrenAreCopiedBesideAnAnimation() throws {
        func act(_ step: Int, _ screen: Screen) {
            if step == 3 { screen.change(0.3) { $0.set("open", .int(1)) } }
            if step == 10 { screen.change(0.3) { $0.set("open", .int(3)) } }
            if step == 13 || step == 16 { screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -9, precise: true) }
        }
        for scale in [1.0, 2] { try compare(of: lively(), [4, 5, 8, 11, 12, 14, 17, 18, 22, 29, 34], scale: scale, act) }
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(play(of: lively(), 40, reuses: true, act).replays[6..<10].min()), 39)
    }

    func testRowsBesideARaisedNeighbourAreCopied() throws {
        let neighbour = #"Rect().fill("red").frame(width: 200, height: 20).offset(y: 12).zIndex(1)"#
        func act(_ step: Int, _ screen: Screen) {
            if step == 6 { screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -9, precise: true) }
        }
        try compare(of: lively(neighbour), [3, 5, 7, 8, 12], act)
        XCTAssertGreaterThanOrEqual(try play(of: lively(neighbour), 12, reuses: true, act).replays[4], 40)
    }

    private let nest = """
    state rows = []
    state wide = false
    state shown = true
    state ink = "text"
    VStack(spacing: 4) {
        if count(rows) > 9 { Rect().fill("accent").frame(width: 60, height: 14) }
        if shown {
            for row in rows key row.id {
                if row.live > 0 {
                    for part in [1, 2] key part { HStack { Text("part \\(part) of \\(row.title)").font(size: 11) if wide { Rect().fill("accent").frame(width: 9, height: 9) } }.zIndex(part == 1 ? row.live : 0) }
                } else if row.id % 3 != 0 {
                    Text(row.title).font(size: 12).hidden(row.id == 2 && wide).hoverColor("highlight").animation(0.2)
                }
                if row.id % 5 == 4 { ViewThatFits { if wide { Text("too wide for this window, so it is left out") } Text("fits") } }
            }
        } else {
            Text("nothing")
        }
        ZStack { if wide { Rect().fill("red").zIndex(2) } for n in [1, 2] key n { Text("under \\(n)").margin(left: 40 * n) } }.frame(width: 120, height: 20)
    }
    .color(ink).fillWidth().fillHeight()
    """

    private func listing(_ screen: Screen, _ size: CGSize, _ steps: Int, _ listed: Bool, rate: Double = 60, _ act: @escaping (Screen, Int) -> Void) throws -> (picture: Data, listed: Int) {
        screen.painter.reusesChildren = listed
        func count() -> Int? { var reply = screen.hostedPage?.observe([.string("listedChildren")]); return reply?.count() }
        var counts: [Int?] = []
        let picture = try film(screen, size, 1, steps: steps, rate: rate) { counts.append(count()); act(screen, $0) }
        return (picture, try (counts + [count()]).reduce(0) { $0 + (try XCTUnwrap($1)) })
    }

    private func nest(steps: Int, motion: Double, listed: Bool) throws -> (picture: Data, listed: Int) {
        let size = CGSize(width: 220, height: 320)
        let screen = try Screen(document: LoomCompiler.compile("meta structuralAnimation = \(motion)\n" + nest), title: "", size: size, state: ["rows": rows(9)])
        return try listing(screen, size, steps, listed, rate: 20) { screen, step in
            switch step {
            case 1 where motion == 0: screen.move(CGPoint(x: 30, y: 40), held: false)
            case 3: screen.change(0) { $0.set("wide", true) }
            case 5: screen.change(0) { $0.set("rows", self.rows(12, edited: 2)) }
            case 7: screen.change(0) { $0.set("wide", false) }
            case 9: screen.change(0.1) { $0.set("rows", self.rows(6)) }
            case 13: screen.change(0) { $0.set("ink", "accent") }
            case 15: screen.change(0) { $0.set("shown", false) }
            case 17: screen.change(0) { $0.set("shown", true) }
            default: break
            }
        }
    }

    func testListedChildrenLookLikeWalkedOnes() throws {
        var pictures: Set<Data> = []
        for motion in [0, 0.2] {
            for steps in [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 16, 17, 18, 20] {
                let listed = try nest(steps: steps, motion: motion, listed: true), walked = try nest(steps: steps, motion: motion, listed: false)
                XCTAssertEqual(listed.picture, walked.picture, "motion \(motion) step \(steps)")
                XCTAssertGreaterThan(listed.listed, 0)
                XCTAssertEqual(walked.listed, 0)
                pictures.insert(listed.picture)
            }
        }
        XCTAssertGreaterThan(pictures.count, 10)
    }

    private static func dice(_ seed: UInt64) -> (Int) -> Int {
        var state = seed
        return { limit in
            state ^= state << 13
            state ^= state >> 7
            state ^= state << 17
            return Int(state % UInt64(limit))
        }
    }

    func testListedChildrenOfRandomViewsLookLikeWalkedOnes() throws {
        let random = Self.dice(0xC0FFEE)
        func views(_ depth: Int) -> String {
            (0..<1 + random(3)).map { _ in
                let flag = "f\(random(3))", change = [".zIndex(\(flag) ? 2 : 0)", ".hidden(\(flag))", ".opacity(\(flag) ? 0.4 : 1)", ".scale(\(flag) ? 0.7 : 1)", ".hidden(\(flag)).opacity(f0 ? 0.4 : 1)", "", "", ""][random(8)]
                switch depth == 0 ? 6 : random(7) {
                case 0: return "if \(flag) { \(views(depth - 1)) } else { \(views(depth - 1)) }"
                case 1: return "for n in items key n { \(views(depth - 1)) }"
                case 2: return "if \(flag) { \(views(depth - 1)) }"
                case 3: return "\(["VStack", "HStack", "ZStack", "ViewThatFits"][random(4)]) { \(views(depth - 1)) }" + change
                case 4: return "ScrollView { VStack { \(views(depth - 1)) } }.frame(width: 150, height: 60)"
                default: return ["Text(\"t\(random(90))\").font(size: 11)", "Rect().fill(\"accent\").frame(width: \(5 + random(30)), height: 9)"][random(2)] + change
                }
            }.joined(separator: "\n")
        }
        let size = CGSize(width: 240, height: 260)
        for index in 0..<60 {
            let source = (index % 2 == 0 ? "meta structuralAnimation = 0.15\n" : "") + "state f0 = false\nstate f1 = true\nstate f2 = false\nstate items = [1, 2]\nVStack(spacing: 2) {\n\(views(4))\n}.fillWidth().fillHeight()"
            let changes = (0..<5).map { _ in (what: random(6), animation: [0, 0.15][random(2)]) }
            let pictures = try [true, false].map { listed -> Data in
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
                screen.painter.reusesChildren = listed
                return try film(screen, size, 1, steps: changes.count, rate: 20) { step in
                    let (what, animation) = changes[step]
                    screen.change(animation) { runtime in
                        if what < 3 { runtime.set("f\(what)", .bool(step % 2 == 0)) } else if what == 3 { runtime.set("items", .list((0...step).map(Value.int))) }
                    }
                }
            }
            XCTAssertEqual(pictures[0], pictures[1], source)
        }
    }

    private func sections(_ source: String, _ rows: Value, steps: Int, listed: Bool, _ act: @escaping (Screen, Int) -> Void) throws -> (picture: Data, listed: Int) {
        let size = CGSize(width: 200, height: 220)
        return try listing(Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["rows": rows]), size, steps, listed, act)
    }

    private func sectionRows(_ count: Int, _ isHead: (Int) -> Bool) -> Value {
        .list((0..<count).map { .record(["id": .int($0), "head": .bool(isHead($0))]) })
    }

    func testAListWithAPinnedHeaderGoesThroughItsRowsOnce() throws {
        let row = "if row.head { Rect().fill(\"red\").frame(width: 150, height: 24).sticky() } else { Rect().fill(\"accent\").frame(width: 190, height: 30) }"
        let source = "state rows = []\nScrollView { List(spacing: 2) { for row in rows key row.id { \(row) } } }.fillWidth().fillHeight()"
        func scroll(_ screen: Screen, _ step: Int) { screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: -17, precise: true) }
        for steps in [1, 6, 9] {
            let earlier = try sections(source, sectionRows(60) { $0 % 6 == 0 }, steps: steps, listed: true, scroll)
            let listed = try sections(source, sectionRows(60) { $0 % 6 == 0 }, steps: steps + 1, listed: true, scroll)
            let walked = try sections(source, sectionRows(60) { $0 % 6 == 0 }, steps: steps + 1, listed: false, scroll)
            XCTAssertEqual(listed.listed - earlier.listed, 2)
            XCTAssertEqual(walked.listed, 0)
            XCTAssertEqual(listed.picture, walked.picture)
            XCTAssertNotEqual(listed.picture, earlier.picture)
        }
    }

    func testListedRowsWithPinnedHeadersLookLikeWalkedOnes() throws {
        let random = Self.dice(0xFACADE)
        let head = "HStack { Text(\"head \\(row.id)\").font(size: 11) }.frame(width: 90, height: 26).background(row.id % 2 == 0 ? \"red\" : \"accent\").opacity(0.7).margin(bottom: -8)"
        let body = "HStack { Text(\"row \\(row.id)\").font(size: 11) }.frame(width: 80, height: 34).background(row.id % 2 == 0 ? \"surface\" : \"highlight\").margin(top: -5)"
        let kinds = [
            "if row.head { \(head).sticky() } else { \(body) }",
            "if row.head { \(head).sticky() }\n\(body)",
            "\(body)\nif row.head { if wide { \(head).sticky() } else { \(head).sticky(\"fixed\") } }",
            "if row.head { \(head).sticky()\n\(head).sticky(wide)\n\(body) } else { \(body).zIndex(wide ? row.id % 3 : 0) }",
            "if row.head { \(head).sticky() }\n\(body).zIndex(row.id % 4 == 1 ? 1 : 0)",
            "if row.head { \(head).sticky().hidden(wide) } else { for part in [1, 2] key part { \(body) } }",
            "let shown = row.head && !wide\nif shown { \(head).sticky() } else { \(body).hidden(wide && row.id % 4 == 1) }",
        ]
        var pictures: Set<Data> = []
        for index in 0..<98 {
            let list = ["List(spacing: 0)", "LazyGrid(columns: 2, spacing: 0)"][index / kinds.count % 2], every = 3 + random(6)
            let tail = ["", "Rect().fill(\"accent\").frame(width: 60, height: 500)", "for row in rows key row.id { \(kinds[random(kinds.count)]) }"][index / 14 % 3]
            let source = "state rows = []\nstate wide = false\nScrollView { \(list) { if wide { Text(\"above\") }\nfor row in rows key row.id { \(kinds[index % kinds.count]) }\n\(tail) } }.fillWidth().fillHeight()"
            let changes = (0..<4 + random(8)).map { _ in (what: random(8), much: random(160)) }
            func act(_ screen: Screen, _ step: Int) {
                let (what, much) = changes[step]
                switch what {
                case 0: screen.change(0) { $0.set("wide", .bool(much % 2 == 0)) }
                case 1: screen.change(0) { $0.set("rows", self.sectionRows(30 + much % 9) { $0 % every == much % 3 }) }
                case 2: screen.move(CGPoint(x: 40, y: Double(much)), held: false)
                default: screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: Double(what == 3 ? much : -much), precise: true)
                }
            }
            let shown = try [true, false].map { try sections(source, sectionRows(40) { $0 % every == 0 }, steps: changes.count, listed: $0, act) }
            XCTAssertEqual(shown[0].picture, shown[1].picture, "\(source) \(changes)")
            XCTAssertGreaterThan(shown[0].listed, 0)
            pictures.insert(shown[0].picture)
        }
        XCTAssertGreaterThan(pictures.count, 80)
    }

    func testOverlappingRowsOfALazyListKeepTheirOrder() throws {
        let source = """
        state rows = []
        ScrollView {
            HStack(alignment: .firstBaseline) {
                Text("a")
                List { for row in rows key row.id { Text(row.title).frame(width: 150, height: 40).background(row.id % 2 == 0 ? "red" : "accent").margin(top: -12) } }.frame(maxHeight: .infinity)
            }
        }.fillWidth().fillHeight()
        """
        let size = CGSize(width: 240, height: 220), rows = rows(400)
        for steps in [1, 6, 7, 8, 9, 11, 14, 20] {
            let shown = try [true, false].map { listed -> (picture: Data, covers: [Bool]) in
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["rows": rows])
                let (picture, count) = try listing(screen, size, steps, listed) { screen, step in
                    screen.scroll(CGPoint(x: 100, y: 100), dx: 0, dy: step < 6 ? -1_300 : 110, precise: true)
                }
                XCTAssertEqual(count > 0, listed)
                let loop = try XCTUnwrap(screen.runtime.lazyForEaches.first), places = loop.layoutParent?.layoutChildren.compactMap { $0.locals.last?.asInt } ?? []
                XCTAssertGreaterThan(places.count, 5)
                XCTAssertLessThan(places.count, 400)
                XCTAssertEqual(places, places.sorted(), "step \(steps)")
                var covers: [Bool] = []
                for y in stride(from: 10.0, to: 200, by: 7) {
                    let point = CGPoint(x: 100, y: y)
                    var under: [Element] = []
                    _ = screen.hit(point) { if $0.kind == .text { under.append($0) }; return false }
                    guard under.count > 1 else { continue }
                    let places = under.compactMap { $0.locals.last?.asInt }
                    covers.append(places == places.sorted(by: >))
                }
                return (picture, covers)
            }
            XCTAssertEqual(shown[0].picture, shown[1].picture, "step \(steps)")
            XCTAssertFalse(shown[0].covers.isEmpty)
            XCTAssertFalse(shown[0].covers.contains(false), "step \(steps)")
        }
    }

    private func scrolled(_ row: String, height: Int = 30, by dy: Double = -2, scale: Double = 1, look: String = "", reuses: Bool) throws -> (picture: Data, replayed: Int) {
        let size = CGSize(width: 120, height: 200)
        let screen = try make("ScrollView { for n in \(Array(0..<20)) key n { VStack(alignment: \"leading\") { \(row) }.frame(width: 80, height: \(height)) } }.fillWidth().fillHeight()\(look)", size: size)
        screen.painter.reusesRows = reuses
        let picture = try captureData(size, scale, frame: { screen.frame(size, scale: $0, time: 1) }, step: { step in
            screen.scroll(CGPoint(x: 60, y: 60), dx: 0, dy: dy, precise: true)
            return step < 16
        })
        return (picture, screen.painter.replayed)
    }

    private func slide(_ places: [CGPoint], width: Double = 200, scale: Double, reuses: Bool) throws -> (picture: Data, replays: [Int]) {
        let size = CGSize(width: 200, height: 180)
        func place(_ p: CGPoint) -> [String: Value] { ["x": .double(Double(p.x)), "y": .double(Double(p.y))] }
        let window = try Screen(document: LoomCompiler.compile("""
        state x = 0
        state y = 0
        ZStack(alignment: .topLeading) { Media("child").frame(width: \(width), height: 180).offset(x: x, y: y) }.fillWidth().fillHeight()
        """), title: "", size: size, state: place(places[0]))
        let child = try Screen(document: LoomCompiler.compile("""
        ScrollView {
            List(spacing: 2) {
                for i in range(0, 9) key i {
                    HStack(spacing: 6) { Rect().fill("accent").frame(width: 30, height: 14); Text("Song"); Spacer(); Text("no. " + i); Rect().fill("red").frame(width: 12, height: 14) }.padding(3).fillWidth()
                }
            }
        }
        """), title: "", size: CGSize(width: width, height: 180), state: [:])
        window.embedded = { _ in child }
        var time = 0.0, counts: [Int] = []
        for screen in [window, child] {
            screen.painter.reusesRows = reuses
            screen.clock.uptime = { time }
        }
        let picture = try captureData(size, scale, frame: { window.frame(size, scale: $0, time: time) }, step: { step in
            counts.append(child.painter.replayed)
            guard step + 1 < places.count else { return false }
            time = Double(step + 1) / 60
            window.show(place(places[step + 1]))
            return true
        })
        return (picture, zip(counts.dropFirst(), counts).map { $0 - $1 })
    }

    func testRowsOfADocumentThatSlidesPastTheEdgeOfTheWindow() throws {
        let ways: [[CGPoint]] = [
            [190, 190, 150, 90, 30, 0, 0].map { CGPoint(x: $0, y: 0) },
            [-190, -190, -110, -40, 0, 0].map { CGPoint(x: $0, y: 0) },
            [0, 0, -60, -170, -170, -60, 0].map { CGPoint(x: $0, y: 0) },
            [170, 170, 95, 20, 0, 0].map { CGPoint(x: 0, y: $0) },
            [-171, -171, -88, -9, 0, 0].map { CGPoint(x: 0, y: $0) }
        ]
        for way in ways {
            for count in 2...way.count {
                for scale in [1.0, 2] {
                    let places = Array(way.prefix(count)), painted = try slide(places, scale: scale, reuses: false), replayed = try slide(places, scale: scale, reuses: true)
                    XCTAssertEqual(replayed.picture, painted.picture, "\(places) at \(scale)x")
                }
            }
        }
    }

    func testRowsOfADocumentThatMovesInsideTheWindowAreCopied() throws {
        let places = [0, 0, 10, 30, 60, 80].map { CGPoint(x: $0, y: 0) }
        let painted = try slide(places, width: 120, scale: 2, reuses: false), replayed = try slide(places, width: 120, scale: 2, reuses: true)
        XCTAssertEqual(replayed.picture, painted.picture)
        XCTAssertGreaterThan(try XCTUnwrap(replayed.replays[1...].min()), 5)
    }

    func testAChildPastTheWindowComesBackWithItsRow() throws {
        let spacer = "Spacer().frame(width: 10, height: 34)"
        for child in ["Rect().fill(\"red\").frame(width: 30, height: 12)", "Rect().fill(\"linear 0 #ff0000 #0000ff\").frame(width: 30, height: 12)", "Circle().fill(\"accent\").frame(width: 12, height: 12)", "Text(\"below\")", "Rect().fill(\"red\").border(\"accent\", width: 2).frame(width: 30, height: 12).mask(\"circle\")"] {
            let row = spacer + " " + child, painted = try scrolled(row, reuses: false), replayed = try scrolled(row, reuses: true)
            XCTAssertGreaterThan(replayed.replayed, 0, child)
            XCTAssertEqual(replayed.picture, painted.picture, child)
        }
        let shimmer = spacer + " Rect().fill(\"red\").frame(width: 30, height: 12).mask(\"shimmer\")"
        XCTAssertEqual(try scrolled(shimmer, reuses: true).picture, try scrolled(shimmer, reuses: false).picture)
    }

    func testARowThatScrolledAwayLetsGoOfASecret() throws {
        let size = CGSize(width: 120, height: 200), screen = try make("ScrollView { for n in \(Array(0..<20)) key n { VStack { Text(\"\").secretText(\"code\").frame(width: 80, height: 30) } } }.fillWidth().fillHeight()", size: size)
        screen.setSecretText("a1234", for: "code")
        var texts: [UInt32] = [], kept: [UInt32]?
        _ = try captureData(size, 1, frame: { screen.frame(size, scale: $0, time: 1) }, step: { step in
            switch step {
            case 0:
                var rows = screen.runtime.pageSession?.handle?.observe([.string("mountedRowCount")])
                XCTAssertEqual(rows?.count(), 20)
                screen.runtime.root.forEachDescendant { if $0.kind == .text { texts.append(screen.painter.look($0).text($0, screen.type, width: $0.frame.width).block.id) } }
                screen.scroll(CGPoint(x: 60, y: 60), dx: 0, dy: -200, precise: true)
            case 2: screen.setSecretText(nil, for: "code")
            case 5: kept = texts.filter { loom_text_ascent($0) > 0 }
            default: break
            }
            return step < 5
        })
        XCTAssertEqual(texts.count, 20)
        XCTAssertEqual(kept, [])
    }

    func testRowsOnHalfPixelsStayInPlaceWhenTheyScroll() throws {
        for scale in [1.25, 1.5, 1.75] {
            for row in ["Rect().fill(\"red\").frame(width: 30, height: 12)", "Text(\"boxed\").background(\"accent\")", "Divider()", "Text(\"line\").underline()"] {
                for dy in [-2.0, -7, -11.3] {
                    let painted = try scrolled(row, height: 21, by: dy, scale: scale, reuses: false), replayed = try scrolled(row, height: 21, by: dy, scale: scale, reuses: true)
                    XCTAssertGreaterThan(replayed.replayed, 0, row)
                    XCTAssertEqual(replayed.picture, painted.picture, "\(row) by \(dy) at \(scale)x")
                }
            }
        }
    }

    func testReplacingAnAtlasImageWithTheSameIDUpdatesTheRow() throws {
        let document = try LoomCompiler.compile("""
        VStack(spacing: 0) {
            for item in [1, 2] key item {
                HStack {
                    MetalView("atlas", instances: [["x": 8, "y": 8, "width": 16, "height": 16]],
                              textures: [["asset": "icon"]]).frame(width: 16, height: 16)
                }
            }
        }
        """)
        let size = CGSize(width: 16, height: 32)
        func icon(reusing: Bool, replacing: Bool) throws -> Data {
            let screen = try Screen(document: document, title: "", size: size, state: [:])
            screen.runtime.trust = .app
            screen.painter.reusesRows = reusing
            let id = loom_image_create()
            defer { loom_image_close(id) }
            XCTAssertTrue(loom_image_show(id, 1, 1, [255, 0, 0, 255], 4))
            screen.images.host = { name, _ in name == "icon" ? HostPicture(id: id) : nil }
            var time = 0.0
            return try captureData(size, 1, frame: { screen.frame(size, scale: $0, time: time) }, step: { step in
                guard step == 0, replacing else { return false }
                XCTAssertTrue(loom_image_show(id, 1, 1, [0, 0, 255, 255], 4))
                time = 1.0 / 60
                return true
            })
        }
        let updated = try icon(reusing: false, replacing: true)
        XCTAssertNotEqual(try icon(reusing: false, replacing: false), updated)
        XCTAssertEqual(try icon(reusing: true, replacing: true), updated)
    }

    func testAGrowingTextShowsItsNewestLettersBetweenReplayedRows() throws {
        let words = ["The answer ", "begins", " with a plain sentence", ", goes on in a caf", "e", "\u{301}", " and ", "ends", " \u{1F469}", "\u{200D}", "\u{1F469}", "."]
        func feed(steps: Int, reuses: Bool, from first: Int = 1) throws -> (picture: Data, replayed: Int) {
            func rows(_ count: Int) -> Value {
                .list((0..<8).map { i in
                    .record(["id": .int(i), "spans": .list(words.prefix(i == 1 ? count : 2).enumerated().map { index, word in
                        .record(index % 2 == 1 ? ["text": .string(word), "weight": .string("bold")] : ["text": .string(word)])
                    })])
                })
            }
            let size = CGSize(width: 260, height: 300)
            let screen = try Screen(document: LoomCompiler.compile("""
            state rows = []
            ScrollView {
                VStack(spacing: 6) {
                    for row in rows key row.id { HStack(spacing: 8) { Circle().fill("accent").frame(width: 28, height: 28) Text(spans: row.spans).font(size: 13) }.padding(4) }
                }
            }
            .fillWidth().fillHeight()
            """), title: "", size: size, state: ["rows": rows(first)])
            screen.painter.reusesRows = reuses
            let picture = try film(screen, size, 2, steps: steps) { step in
                if step % 3 == 0 { screen.change(0) { $0.set("rows", rows(max(first, 2 + step / 3))) } }
            }
            return (picture, screen.painter.replayed)
        }
        var pictures: Set<Data> = []
        for steps in stride(from: 4, through: 32, by: 4) {
            let painted = try feed(steps: steps, reuses: false), replayed = try feed(steps: steps, reuses: true)
            XCTAssertEqual(painted.replayed, 0)
            XCTAssertGreaterThan(replayed.replayed, 0)
            XCTAssertEqual(replayed.picture, painted.picture, "step \(steps)")
            XCTAssertEqual(replayed.picture, try feed(steps: steps, reuses: true, from: 2 + (steps - 1) / 3).picture, "step \(steps)")
            pictures.insert(replayed.picture)
        }
        XCTAssertEqual(pictures.count, 8)
    }
}
