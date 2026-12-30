@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class InactivePauseTests: OpenStageTestCase {
    private final class Frames: TestRenderWindow {
        var active = false
        var asked: Double?
        override var isActive: Bool { active }
        override func wake(after seconds: Double, reason: UInt32) { asked = min(asked ?? seconds, seconds) }
        override func pace(_ seconds: Double) { wake(after: seconds) }
    }

    private let size = CGSize(width: 200, height: 160), frame = 1.0 / 60
    private let dot = "Rect().fill(\"#ff0000\").frame(width: 10, height: 10).keyframes(x: [0, 100], duration: 2, curve: \"linear\", repeat: true)"
    private let frames = Frames()
    private var start = 0.0, time = 0.0, asks = 0

    override func setUp() {
        super.setUp()
        HeldClock.catchUp()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        hold(GlassHost.capturing, false) { GlassHost.capturing = $0 }
        hold(RenderWindows.current, frames) { RenderWindows.current = $0 }
        hold(LoomHostMotion.onNeedsWindowFrame, { [unowned self] target, _ in if target === window { asks += 1 } }) { LoomHostMotion.onNeedsWindowFrame = $0 }
    }

    override func tearDown() {
        super.tearDown()
        HeldClock.letGo()
    }

    private func show(_ source: String, inactive: Bool = false, layers: LoomHostedLayerFactory? = nil) throws -> LoomView {
        window = LoomViewWindow(size: size)
        window.isKeyWindow = !inactive
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        view.hostedLayers = layers
        view.pausesWhenInactive = true
        window.root.addSubview(view)
        view.updateNow()
        stage = try DesktopStage(window, title: "Marks")
        start = HeldClock.start
        for _ in 0 ..< 3 { draw(at: 0, idle: inactive) }
        return view
    }

    private func draw(at time: Double, idle: Bool = false) {
        self.time = time
        frames.asked = nil
        let now = start + time
        LoomHostMotion.now = { now }
        stage.draw(in: size, at: time)
        if idle { XCTAssertNil(frames.asked, "at \(time)") }
    }

    private func run(until end: Double) -> Int {
        var count = 0
        while let next = frames.asked, time + next < end + 0.001 {
            draw(at: time + max(next, 0.001))
            count += 1
        }
        return count
    }

    private func requests(_ change: () -> Void) -> Int {
        asks = 0
        change()
        return asks
    }

    private func lane(_ id: String, _ mark: String) -> String {
        "ZStack(alignment: .topLeading) { \(mark) }.frame(width: 120, height: 10, alignment: .topLeading).id(\"\(id)\")"
    }

    private func column(_ views: String...) -> String { "VStack(alignment: .leading, spacing: 10) {\n\(views.joined(separator: "\n"))\n}" }

    private func picture(_ id: String, of view: LoomView) throws -> TestPNG.Picture {
        let screen = try XCTUnwrap(view.surface as? Screen), image = try film([])
        let rect = screen.placement.bounds(view.rect(of: try XCTUnwrap(view.element(id: id)))).integral
        let width = Int(rect.width), height = Int(rect.height)
        _ = try XCTUnwrap(!rect.isEmpty && CGRect(origin: .zero, size: size).contains(rect) ? rect : nil)
        return TestPNG.Picture(width: width, height: height, rgba: (0..<height).flatMap { y in
            let at = ((Int(rect.minY) + y) * image.width + Int(rect.minX)) * 4
            return image.rgba[at..<at + width * 4]
        })
    }

    private func left(_ id: String, of view: LoomView) throws -> Double {
        let image = try picture(id, of: view)
        return Double(try XCTUnwrap((0 ..< image.width).first { image.rgb($0, image.height / 2).r > 128 && image.rgb($0, image.height / 2).g < 128 }))
    }

    func testAMarkStandsInAWindowThatIsNotInFrontAndGoesOnFromThere() throws {
        let view = try show(column(lane("typing", dot)))
        XCTAssertEqual(try XCTUnwrap(frames.asked), frame, accuracy: 0.0001)
        XCTAssertEqual(Double(run(until: 0.4)), 24, accuracy: 1)
        XCTAssertEqual(try left("typing", of: view), 20, accuracy: 1)
        XCTAssertEqual(requests { window.isKeyWindow = false }, 1)
        draw(at: 0.4)
        XCTAssertEqual(run(until: 5), 0)
        XCTAssertEqual(try left("typing", of: view), 20, accuracy: 1)
        draw(at: 5)
        XCTAssertNil(frames.asked)
        XCTAssertEqual(try left("typing", of: view), 20, accuracy: 1)
        XCTAssertEqual(requests { window.isKeyWindow = true }, 1)
        draw(at: 5)
        XCTAssertEqual(try left("typing", of: view), 20, accuracy: 1)
        XCTAssertEqual(Double(run(until: 5.4)), 24, accuracy: 1)
        XCTAssertEqual(try left("typing", of: view), 40, accuracy: 1)
    }

    func testAMarkThatStartsMeanwhileWaitsAtItsFirstFrame() throws {
        let view = try show("state typing = false\n" + column(lane("typing", "if typing { \(dot) }")))
        window.isKeyWindow = false
        draw(at: 0.5)
        view.runtime.set("typing", .bool(true))
        view.updateNow()
        for time in [1, 1.4, 1.9] {
            draw(at: time)
            XCTAssertNil(frames.asked, "\(time)")
            XCTAssertEqual(try left("typing", of: view), 0, accuracy: 1, "\(time)")
        }
        window.isKeyWindow = true
        draw(at: 1.9)
        XCTAssertEqual(Double(run(until: 2.3)), 24, accuracy: 1)
        XCTAssertEqual(try left("typing", of: view), 20, accuracy: 1)
    }

    func testOnlyMarksBelowThePauseRootStand() throws {
        let view = try show(column(lane("inside", dot), lane("outside", dot)))
        view.inactivePauseRootId = "inside"
        XCTAssertEqual(Double(run(until: 0.4)), 24, accuracy: 1)
        window.isKeyWindow = false
        draw(at: 0.4)
        XCTAssertEqual(Double(run(until: 0.8)), 24, accuracy: 1)
        XCTAssertEqual(try left("inside", of: view), 20, accuracy: 1)
        XCTAssertEqual(try left("outside", of: view), 40, accuracy: 1)
        XCTAssertEqual(requests { view.inactivePauseRootId = nil }, 1)
        for time in [0.8, 1.6] {
            draw(at: time)
            XCTAssertNil(frames.asked, "\(time)")
            XCTAssertEqual(try left("inside", of: view), 20, accuracy: 1, "\(time)")
            XCTAssertEqual(try left("outside", of: view), 40, accuracy: 1, "\(time)")
        }
    }

    func testAMoveEndsWhileMarksStand() throws {
        let box = "Rect().fill(\"#ff0000\").frame(width: 10, height: 10).offset(x: moved ? 40 : 0)"
        let view = try show("state moved = false\n" + column(lane("mark", "\(box).animation(1).keyframes(opacity: [1, 0.6], duration: 2, curve: \"linear\", repeat: true)"), lane("card", "\(box).animation(0.4)")))
        draw(at: 0.1)
        window.isKeyWindow = false
        draw(at: 0.1)
        view.runtime.set("moved", .bool(true))
        view.updateNow()
        draw(at: 0.2)
        XCTAssertEqual(try left("mark", of: view), 40, accuracy: 1)
        XCTAssertLessThan(try left("card", of: view), 10)
        XCTAssertNotNil(frames.asked)
        XCTAssertLessThan(run(until: 3), 40)
        XCTAssertNil(frames.asked)
        XCTAssertEqual(try left("card", of: view), 40, accuracy: 1)
    }

    func testEveryKindOfMarkStandsAndGoesOn() throws {
        let ring = "InfiniteProgress(nil, lineWidth: 4).color(\"#ff0000\")"
        let marks = [
            "Spinner().color(\"#ff0000\")",
            ring,
            "RadialProgress(\"fetching\", progress: 0.3)",
            "Rect().gradient(type: \"shimmer\", colors: [\"#dddddd\", \"#ff0000\"])",
        ]
        for (mark, inactive) in marks.map({ ($0, false) }) + [(ring, true)] {
            let view = try show(column("ZStack { \(mark).frame(width: 40, height: 40) }.frame(width: 40, height: 40).background(\"#202020\").id(\"mark\")"), inactive: inactive)
            func shown(_ time: Double) throws -> [UInt8] {
                self.time = time
                let image = try picture("mark", of: view).rgba
                if !window.isKeyWindow { XCTAssertNil(frames.asked, "at \(time)") }
                return image
            }
            let earlier = try shown(1.6)
            XCTAssertEqual(try shown(1.7) == earlier, inactive, mark)
            if inactive { XCTAssertGreaterThan(stride(from: 0, to: earlier.count, by: 4).filter { earlier[$0] == 255 }.count, 50) }
            else if mark.hasPrefix("RadialProgress") { XCTAssertNotNil(frames.asked, mark) }
            window.isKeyWindow = false
            let held = try shown(1.7)
            for time in [1.8, 2.05, 3.1] { XCTAssertTrue(try shown(time) == held, "\(mark) at \(time)") }
            window.isKeyWindow = true
            let resumed = try shown(3.1)
            if inactive { XCTAssertTrue(resumed == held, mark) }
            XCTAssertFalse(try shown(3.2) == held, mark)
        }
    }

    func testASpinnerThatIsPartOfAPictureAsksForNoFramesWhileItStands() throws {
        _ = try show("Spinner().frame(width: 20, height: 20).blur(3)")
        draw(at: 0.025)
        XCTAssertEqual(try XCTUnwrap(frames.asked), 0.015, accuracy: 0.0001)
        window.isKeyWindow = false
        for time in [0.025, 0.5, 3] {
            draw(at: time)
            XCTAssertNil(frames.asked, "\(time)")
        }
        window.isKeyWindow = true
        draw(at: 3)
        XCTAssertEqual(try XCTUnwrap(frames.asked), 0.015, accuracy: 0.0001)
    }

    func testARingThatStandsShowsANewFractionAtOnce() throws {
        let view = try show("state progress = 0.25\n" + column("InfiniteProgress(progress, lineWidth: 4).frame(width: 40, height: 40).id(\"ring\")"))
        func length(at time: Double) throws -> Double {
            draw(at: time)
            return try XCTUnwrap((view.surface as? Screen)?.hostedPage?.ringFraction("ring"))
        }
        XCTAssertEqual(try length(at: 2), 0.25, accuracy: 0.001)
        window.isKeyWindow = false
        XCTAssertEqual(try length(at: 2), 0.25, accuracy: 0.001)
        view.runtime.set("progress", .double(0.75))
        view.updateNow()
        XCTAssertEqual(try length(at: 2.1), 0.75, accuracy: 0.001)
        XCTAssertNil(frames.asked)
    }

    func testAFieldHidesItsCaretAndGreysItsSelectionInAWindowThatIsNotInFront() throws {
        let fields = ["TextField(\"\", text: $text)", "SearchField(\"\", text: $text, chrome: false)"]
        for (source, theme, grey) in fields.flatMap({ [($0, LoomTheme.light, 0xdc), ($0, LoomTheme.dark, 0x46)] }) {
            let view = try show("state text = \"HHHH\"\n" + column("\(source).frame(width: 120, height: 30).id(\"field\")"))
            view.theme = theme
            XCTAssertTrue(view.focusField(id: "field"))
            let screen = try XCTUnwrap(view.surface as? Screen), session = try XCTUnwrap(screen.editorSession)
            func shown(at time: Double, inFront: Bool, selecting range: Range<Int> = 4 ..< 4) throws -> [UInt8] {
                frames.active = inFront
                screen.edit(3, session: session, range: range, text: "", selected: nil)
                let image = try XCTUnwrap(TestPNG.decode(paintedData(size) { _ in self.draw(at: time) }))
                XCTAssertEqual(frames.asked != nil, inFront && range.isEmpty, "\(source) at \(time)")
                return image.rgba
            }
            func isGrey(_ pixels: [UInt8]) -> Bool {
                stride(from: 0, to: pixels.count, by: 4).contains { at in pixels[at + 3] == 255 && pixels[at ..< at + 3].allSatisfy { abs(Int($0) - grey) < 3 } }
            }
            let bare = try shown(at: 0.1, inFront: false), caret = try shown(at: 3, inFront: true)
            XCTAssertFalse(caret == bare, source)
            XCTAssertTrue(try shown(at: 3.7, inFront: true) == bare, source)
            XCTAssertTrue(try shown(at: 3.8, inFront: false) == bare, source)
            XCTAssertTrue(try shown(at: 4.7, inFront: true) == caret, source)
            XCTAssertFalse(try isGrey(shown(at: 5, inFront: true, selecting: 0 ..< 4)), source)
            XCTAssertTrue(try isGrey(shown(at: 5.1, inFront: false, selecting: 0 ..< 4)), source)
        }
    }

    func testMarksOfADocumentInALayerFollowTheViewThatShowsIt() throws {
        let host = LoomLayerHost(document: try LoomCompiler.compile(lane("inner", dot)), size: CGSize(width: 120, height: 10), trust: .app), layer = LoomDocumentLayer()
        layer.host = host
        let view = try show(column("Media(\"marks\").frame(width: 120, height: 10).id(\"holder\")")) { element in
            guard element.style.image == "marks" else { return nil }
            return LoomHostedArtwork(layer)
        }
        XCTAssertEqual(Double(run(until: 0.4)), 24, accuracy: 1)
        let shown = try left("inner", of: host.view)
        XCTAssertGreaterThan(shown, 5)
        window.isKeyWindow = false
        draw(at: 0.4)
        XCTAssertEqual(run(until: 5), 0)
        draw(at: 5)
        XCTAssertNil(frames.asked)
        XCTAssertEqual(try left("inner", of: host.view), shown, accuracy: 1)
        view.inactivePauseRootId = "holder"
        draw(at: 5.1)
        XCTAssertNil(frames.asked)
        view.inactivePauseRootId = "elsewhere"
        draw(at: 5.1)
        XCTAssertEqual(Double(run(until: 5.5)), 24, accuracy: 1)
        XCTAssertEqual(try left("inner", of: host.view), shown + 20, accuracy: 1)
    }

    private func film(_ steps: [() -> Void]) throws -> TestPNG.Picture {
        try XCTUnwrap(TestPNG.decode(captureData(size, frame: { [unowned self] _ in draw(at: time) }, step: { index in
            guard index < steps.count else { return false }
            steps[index]()
            return true
        })))
    }

    func testMarksInRowsStandAndGoOnBesideReplayedRows() throws {
        let source = """
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                for row in range(6) key row {
                    HStack(spacing: 0) {
                        if row % 2 == 0 { \(lane("row-\\(row)", dot)) }
                        Rect().fill("#0000ff").frame(width: 20, height: 10)
                    }
                }
            }
        }.fillWidth().fillHeight()
        """
        func shown(_ steps: [(Double, Bool)]) throws -> (lefts: [Int], replayed: Int) {
            let screen = try XCTUnwrap(try show(source).surface as? Screen)
            let page = try XCTUnwrap(screen.hostedPage)
            var heldTurns: [UInt64] = []
            let picture = try film(steps.map { moment, isKey in { [unowned self] in
                if !window.isKeyWindow, let turn = page.sceneUsage(redraw: false)?.0 { heldTurns.append(turn) }
                (time, window.isKeyWindow) = (moment, isKey)
            } })
            func isRed(_ x: Int, _ y: Int) -> Bool { picture.rgb(x, y).r > 150 && picture.rgb(x, y).g < 110 && picture.rgb(x, y).b < 110 }
            let lefts = [5, 45, 85].compactMap { y in (0 ..< picture.width).first { isRed($0, y) } }
            return (lefts, zip(heldTurns, heldTurns.dropFirst()).filter(==).count)
        }
        let inFront = [(0.2, true), (0.4, true)], behind = inFront + [(0.4, false), (0.9, false), (1.3, false)]
        let before = try shown(inFront).lefts, held = try shown(behind)
        XCTAssertEqual(before.count, 3)
        XCTAssertEqual(held.lefts, before)
        XCTAssertNil(frames.asked)
        XCTAssertGreaterThan(held.replayed, 0)
        XCTAssertEqual(try shown(behind + [(1.3, true), (1.7, true)]).lefts, before.map { $0 + 20 })
        XCTAssertNotNil(frames.asked)
    }
}
