@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class RevealGlideStageTests: DesktopStageTestCase {
    private let size = CGSize(width: 60, height: 120), start = 1_048_576.0
    private var stage: DesktopStage!, view: LoomView!
    private var screen: Screen? { view.surface as? Screen }

    private static let list = """
    ScrollView {
        VStack(spacing: 0) {
            for row in range(40) key row {
                HStack(spacing: 0) { Rect().fill("#000000").frame(width: 20, height: 40) Spacer() }.frame(height: 40).fillWidth().background("#ffffff").id("row-\\(row)")
            }
        }
    }.fillWidth().fillHeight()
    """

    private func leave() {
        Desktop.leaveStage()
        Desktop.ahead += 2
        (view, stage) = (nil, nil)
    }

    override func tearDown() {
        leave()
        LoomStandardLibrary.reduceMotionOverride = nil
        LoomPortableInput.shared.reducesMotion = false
        super.tearDown()
    }

    private func show(_ source: String = RevealGlideStageTests.list) throws -> Element {
        let window = LoomViewWindow(size: size), theme = LoomTheme(colors: ["background": LoomTheme.rgb(0xffffff), "accent": LoomTheme.rgb(0x0000ff), "focus": LoomTheme.rgb(0xff0000)], isDark: false)
        view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: theme, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        stage = try DesktopStage(window, title: "Reveal")
        stage.show()
        for _ in 0..<2 {
            _ = RunLoop.main.run(mode: .default, before: .distantPast)
            Desktop.ahead += 0.5
            LoomDesktop.frame(Float(size.width), Float(size.height), 1, LoomHostClock.now)
        }
        for clock in [try XCTUnwrap(screen).clock, stage.screen.clock] { clock.uptime = { 0 } }
        frame(at: 0)
        return try XCTUnwrap(view.firstScroll())
    }

    private func frame(at time: Double) {
        LoomHostMotion.now = { [hostTime = start + time] in hostTime }
        stage.draw(in: size, at: start + time)
    }

    private func middle(_ id: String, in scroll: Element) -> Double {
        view.element(id: id).map { Double(view.rect(of: $0).midY - view.rect(of: scroll).midY) } ?? .infinity
    }

    private func check(_ points: [(Int, Int)], _ wanted: [[Double]], _ name: String, line: UInt = #line) throws {
        let now = try XCTUnwrap(screen).clock.now
        let picture = try captureData(size, frame: { _ in self.stage.draw(in: self.size, at: now) })
        let image = try XCTUnwrap(TestPNG.decode(picture), line: line)
        XCTAssertEqual(points.count, wanted.count, line: line)
        for ((x, y), rgb) in zip(points, wanted) {
            let pixel = try XCTUnwrap((0..<image.width).contains(x) && (0..<image.height).contains(y) ? (y * image.width + x) * 4 : nil, "\(x) \(y)", line: line)
            let found = image.rgba[pixel..<pixel + 3]
            for (part, share) in zip(found, rgb) { XCTAssertEqual(Double(part), 255 * share, accuracy: 2, "\(name): \(found)", line: line) }
        }
    }

    func testARowNearbyGlidesToTheMiddleAndLightsUpOnTheWay() throws {
        let scroll = try show()
        XCTAssertTrue(view.reveal(id: "row-3"))
        for (passed, way, light) in [(0, 0, 0), (0.035, 0.23223, 0.06745), (0.07, 0.54478, 0.18268), (0.175, 0.94203, 0.41408), (0.4, 1, 0.4972), (0.5, 1, 0.49945), (0.95, 1, 0.11612), (1.01, 1, 0)] {
            frame(at: passed)
            XCTAssertEqual(scroll.scrollOffset.y, 80 * way, accuracy: 0.01, "\(passed)")
            let row = Int((120 - scroll.scrollOffset.y).rounded())
            guard row + 30 < 120 else { continue }
            try check([(40, row + 20), (10, row + 20), (40, row - 20), (10, row - 20)], [[1, 1 - light, 1 - light], [light, 0, 0], [1, 1, 1], [0, 0, 0]], "\(passed)")
        }
        XCTAssertNil(try XCTUnwrap(screen?.hostedPage).nextWake)
    }

    func testARowFarAwayGlidesInFromOneWindowAwayAndLightsUpWhenItIsThere() throws {
        let scroll = try show(), page = try XCTUnwrap(screen?.hostedPage)
        XCTAssertTrue(view.reveal(id: "row-30"))
        XCTAssertEqual(scroll.scrollOffset.y, 1040)
        frame(at: 0.175)
        XCTAssertEqual(scroll.scrollOffset.y, 1040 + 120 * 0.78112, accuracy: 0.01)
        frame(at: 0.34)
        try check([(40, 60), (10, 60)], [[1, 1, 1], [0, 0, 0]], "waits")
        for (passed, light) in [(0.36, 0.00739), (0.45, 0.27239), (0.85, 0.49945), (1.3, 0.11612)] {
            frame(at: passed)
            XCTAssertEqual(scroll.scrollOffset.y, 1160)
            try check([(40, 60), (10, 60), (40, 20)], [[1, 1 - light, 1 - light], [light, 0, 0], [1, 1, 1]], "\(passed)")
            XCTAssertNotNil(page.nextWake, "\(passed)")
        }
        frame(at: 1.36)
        try check([(40, 60), (10, 60)], [[1, 1, 1], [0, 0, 0]], "over")
        XCTAssertNil(page.nextWake)
    }

    func testARowOfAListThatIsBuiltOnTheWayGlidesInAndLightsUp() throws {
        let scroll = try show("""
        ScrollView {
            List(spacing: 0) {
                for row in range(400) key row {
                    HStack(spacing: 0) { Rect().fill("#000000").frame(width: 20, height: 20) Spacer() }.frame(height: 24 + (row * 37) % 31).fillWidth().background("#ffffff").id("row-\\(row)")
                }
            }
        }.fillWidth().fillHeight()
        """)
        var began = 0.0
        for (id, near, side) in [("row-200", false, 1), ("row-90", false, -1), ("row-91", true, 1)] as [(String, Bool, Double)] {
            XCTAssertEqual(view.element(id: id) != nil, near, id)
            XCTAssertTrue(view.reveal(id: id))
            let way = near ? middle(id, in: scroll) : side * 120, curve = LoomRevealMotion.curve(near: near)
            for step in 0..<21 {
                let passed = Double(step) / 60
                frame(at: began + passed)
                XCTAssertEqual(middle(id, in: scroll), way * (1 - curve.progress(at: passed)), accuracy: 0.6, "\(id) \(passed)")
            }
            frame(at: began + 0.4)
            XCTAssertEqual(middle(id, in: scroll), 0, accuracy: 0.5, id)
            XCTAssertNil(view.scrollFlight(of: scroll), id)
            frame(at: began + 0.85)
            let light = try XCTUnwrap(LoomRevealMotion.pulse(from: 0, at: near ? 0.85 : 0.5))
            try check([(40, 60)], [[1, 1 - light, 1 - light]], id)
            began += 2
            frame(at: began)
        }
    }

    func testTheLightStaysInTheRoundCornersOfItsCard() throws {
        let scroll = try show("""
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(height: 100).fillWidth()
                VStack(spacing: 0) {
                    HStack(spacing: 0) { Rect().fill("#000000").frame(width: 10, height: 40) }.fillWidth().id("first")
                    Rect().frame(height: 40).fillWidth()
                }.fillWidth().cornerRadius(20).clip()
                Rect().frame(height: 400).fillWidth()
            }
        }.fillWidth().fillHeight().background("#ffffff")
        """)
        XCTAssertTrue(view.reveal(id: "first"))
        frame(at: 0.5)
        XCTAssertEqual(scroll.scrollOffset.y, 60)
        try check([(50, 60), (58, 41), (50, 90), (50, 30)], [[1, 0.50055, 0.50055], [1, 1, 1], [1, 1, 1], [1, 1, 1]], "card")
    }

    func testReducedMotionSetsTheListAtOnceAndLightsTheRow() throws {
        let scroll = try show()
        LoomStandardLibrary.reduceMotionOverride = true
        frame(at: 0.1)
        XCTAssertTrue(view.reveal(id: "row-30"))
        XCTAssertEqual(scroll.scrollOffset.y, 1160)
        frame(at: 0.6)
        XCTAssertEqual(scroll.scrollOffset.y, 1160)
        try check([(40, 60), (40, 20)], [[1, 0.50055, 0.50055], [1, 1, 1]], "lit")
    }

    func testAWheelEndsTheGlideAndItsLight() throws {
        let scroll = try show()
        XCTAssertTrue(view.reveal(id: "row-30"))
        frame(at: 0.1)
        let shown = scroll.scrollOffset.y
        try XCTUnwrap(screen).scroll(CGPoint(x: 30, y: 60), dx: 0, dy: -30, precise: true)
        XCTAssertEqual(try XCTUnwrap(screen?.hostedPage?.scrollOffset).y, shown + 30, accuracy: 0.01)
        for passed in [0.2, 0.85] {
            frame(at: passed)
            XCTAssertEqual(scroll.scrollOffset.y, shown + 30, accuracy: 0.01)
        }
        let row = Int((1220 - scroll.scrollOffset.y).rounded())
        try check([(40, row)], [[1, 1, 1]], "dark")
        frame(at: 4)
        XCTAssertNil(try XCTUnwrap(screen?.hostedPage).nextWake)
    }

    func testAJumpOfTheHostAndARevealStartWhereRustLeftTheListAsInSwift() throws {
        let kept = (Screen.rustWheel, Screen.rollsWheel)
        defer { (Screen.rustWheel, Screen.rollsWheel) = kept }
        (Screen.rustWheel, Screen.rollsWheel) = (true, false)
        typealias Act = (LoomView, Screen, Element) -> Void
        let p = CGPoint(x: 30, y: 60), rest: Act = { _, _, _ in }, lift: Act = { _, screen, _ in _ = screen.lift() }
        func wheel(_ dy: Double) -> Act { { _, screen, _ in _ = screen.scroll(p, dx: 0, dy: dy, precise: true) } }
        func glide(_ dy: Double) -> Act { { _, screen, _ in _ = screen.glide(p, dx: 0, dy: dy) } }
        func by(_ dy: CGFloat) -> Act { { view, _, list in view.scroll(list, by: dy) } }
        func to(_ y: CGFloat, _ animated: Bool) -> Act { { view, _, list in view.scroll(list, toOffset: y, animated: animated) } }
        func reveal(_ row: Int, flash: Bool = false) -> Act { { view, _, _ in XCTAssertTrue(view.reveal(id: "row-\(row)", flash: flash)) } }
        let rests = Array(repeating: rest, count: 30), glides = [wheel(-60), wheel(-50), lift, glide(-40)]
        let runs: [(String, [[Act]])] = [
            ("by", [[wheel(-100), wheel(-37), by(50), rest, wheel(-20), rest]]),
            ("by, gliding", [glides, [by(-30), glide(-20), rest, rest]]),
            ("back to the start", [[wheel(-200), to(0, false), rest, wheel(-10), rest]]),
            ("far", [[wheel(-200), to(900, false), rest, wheel(-10), rest]]),
            ("animated", [[wheel(-200), to(260, true)], rests, [wheel(-10), rest]]),
            ("animated, gliding", [glides, [to(500, true)], rests, [wheel(-10), rest]]),
            ("near row", [[wheel(-200), reveal(8)], rests, [wheel(-10), rest]]),
            ("near row, lit", [[wheel(-200), reveal(8, flash: true)], rests, rests, rests, rests, rests, [wheel(-10), rest]]),
            ("near row, gliding", [glides, [reveal(7)], rests, [wheel(-10), rest]]),
            ("far row, gliding", [glides, [reveal(30)], rests, [wheel(-10), rest]]),
            ("wheel in the flight", [[wheel(-200), reveal(8), rest, rest, wheel(-15), rest, rest, rest]]),
        ]
        struct Sample: Decodable { let offset: Double, picture: Data }
        let root = (0..<3).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        let name = LoomSystem.current == .mac ? "swift-reveals-mac" : "swift-reveals"
        let files = try PropertyListDecoder().decode([String: Sample].self, from: Data(contentsOf: root.appendingPathComponent("fixtures/\(name).plist")))
        func besideTheBar(_ picture: Data) throws -> [UInt8] {
            let shown = try XCTUnwrap(TestPNG.decode(picture))
            return (0 ..< shown.rgba.count).lazy.filter { $0 / 4 % shown.width < shown.width * 3 / 4 }.map { shown.rgba[$0] }
        }
        for (name, parts) in runs {
            DesktopStage.install()
            defer { leave() }
            let scroll = try show(), screen = try XCTUnwrap(screen)
            _ = try captureData(size, frame: { _ in self.frame(at: 0) })
            for (at, act) in parts.flatMap({ $0 }).enumerated() {
                act(view, screen, scroll)
                let picture = try captureData(size, frame: { _ in self.frame(at: Double(at + 1) / 60) })
                XCTAssertTrue(screen.drawsRustPage, "\(name) \(at)")
                let swift = try XCTUnwrap(files["\(name)-\(at)"])
                XCTAssertEqual(screen.hostedPage?.scrollOffset?.y ?? -1, swift.offset, accuracy: 0.01, "\(name) \(at)")
                XCTAssertTrue(try picture == swift.picture || name.hasSuffix("lit") && besideTheBar(picture) == besideTheBar(swift.picture), "\(name) \(at)")
            }
        }
    }
}
